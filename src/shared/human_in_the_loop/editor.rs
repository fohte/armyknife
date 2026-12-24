use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus};

use indoc::formatdoc;

use crate::infra::process::{FdWake, wait_for_exit_or_readable_fd};
use crate::shared::config::Terminal;

use super::editor_unsaved::record_editor_address_command;

/// Options for launching a terminal window.
pub struct LaunchOptions {
    pub window_title: String,
    pub window_cols: u32,
    pub window_rows: u32,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            window_title: "Editor".to_string(),
            window_cols: 120,
            window_rows: 40,
        }
    }
}

/// Outcome of a `launch_terminal` call.
///
/// `signals_started` indicates whether the launched terminal strategy writes to
/// `started_fifo` when the inner command begins executing. Callers that request
/// a `started_fifo` should only wait on it when `signals_started` is true;
/// otherwise they may hang forever.
pub struct LaunchOutcome {
    pub status: ExitStatus,
    pub signals_started: bool,
}

/// Launch an editor to edit a file.
///
/// The editor command is taken from config (default: "nvim").
/// If the editor is nvim and `window_title` is provided, sets the titlestring option.
/// Blocks until the user closes the editor.
pub fn run_editor(
    editor_command: &str,
    file_path: &Path,
    window_title: Option<&str>,
) -> std::io::Result<ExitStatus> {
    editor_command_with_args(editor_command, file_path, window_title).status()
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ReviewEditorOutcome {
    Exited(ExitStatus),
    FinishRequested(u8),
}

pub(super) trait ReviewEditorChild {
    fn id(&self) -> u32;
    /// Blocks until the editor exits, then reaps it.
    fn wait(&mut self) -> std::io::Result<ExitStatus>;
    fn terminate_and_wait(&mut self) -> std::io::Result<()>;
}

impl ReviewEditorChild for Child {
    fn id(&self) -> u32 {
        Child::id(self)
    }

    fn wait(&mut self) -> std::io::Result<ExitStatus> {
        Child::wait(self)
    }

    fn terminate_and_wait(&mut self) -> std::io::Result<()> {
        match self.kill() {
            Ok(()) => {
                self.wait()?;
                Ok(())
            }
            Err(_) if self.try_wait()?.is_some() => Ok(()),
            Err(error) => Err(error),
        }
    }
}

pub(super) fn run_editor_for_review(
    editor_command: &str,
    file_path: &Path,
    window_title: Option<&str>,
    finish_fifo_path: &Path,
) -> super::Result<ReviewEditorOutcome> {
    let mut finish_fifo_reader = super::open_fifo_reader(finish_fifo_path)?;
    let mut child = crate::infra::process::spawn(review_editor_command(
        editor_command,
        file_path,
        window_title,
    ))?;
    wait_for_editor_or_finish_request(&mut child, &mut finish_fifo_reader, file_path)
}

pub(super) fn wait_for_editor_or_finish_request(
    child: &mut impl ReviewEditorChild,
    finish_fifo_reader: &mut std::fs::File,
    document_path: &Path,
) -> super::Result<ReviewEditorOutcome> {
    wait_for_editor_or_finish_request_with(child, finish_fifo_reader, document_path, |path| {
        super::editor_unsaved_input(path) != super::UnsavedInput::None
    })
}

pub(super) fn wait_for_editor_or_finish_request_with(
    child: &mut impl ReviewEditorChild,
    finish_fifo_reader: &mut std::fs::File,
    document_path: &Path,
    mut has_unsaved_input: impl FnMut(&Path) -> bool,
) -> super::Result<ReviewEditorOutcome> {
    loop {
        let wake =
            wait_for_exit_or_readable_fd(&[child.id()], finish_fifo_reader.as_raw_fd(), None);
        // Read even after an exit, which hides a finish request that arrived with it.
        if let Some(signal) = super::try_read_fifo_byte(finish_fifo_reader)? {
            if has_unsaved_input(document_path) {
                if let Err(error) = super::try_signal_fifo_with_byte(
                    &super::finish_ack_fifo_path(document_path),
                    super::ReviewFinishAcknowledgement::UnsavedEditorInput.signal_byte(),
                ) {
                    tracing::warn!(%error, "failed to acknowledge rejected review finish request");
                }
                continue;
            }
            child.terminate_and_wait()?;
            return Ok(ReviewEditorOutcome::FinishRequested(signal));
        }
        if wake == FdWake::Exited {
            // `try_wait` can still report a running child right after its exit event.
            return Ok(ReviewEditorOutcome::Exited(child.wait()?));
        }
    }
}

fn editor_command_with_args(
    editor_command: &str,
    file_path: &Path,
    window_title: Option<&str>,
) -> Command {
    let mut cmd = crate::infra::process::new_command(editor_command);

    // Apply nvim-specific titlestring option
    if is_nvim(editor_command)
        && let Some(title) = window_title
    {
        let escaped_title = title.replace('\'', "''");
        cmd.args(["-c", &format!("let &titlestring = '{escaped_title}'")]);
    }

    cmd.arg(file_path);
    cmd
}

fn review_editor_command(
    editor_command: &str,
    file_path: &Path,
    window_title: Option<&str>,
) -> Command {
    let mut cmd = editor_command_with_args(editor_command, file_path, window_title);
    // Lets whoever ends the review ask the editor for unsaved input first.
    if is_nvim(editor_command) {
        cmd.args(["-c", &record_editor_address_command(file_path)]);
    }
    cmd
}

fn is_nvim(editor_command: &str) -> bool {
    editor_command == "nvim" || editor_command.ends_with("/nvim")
}

/// Launch a terminal emulator to run the specified command.
///
/// Dispatches to WezTerm or Ghostty based on the `Terminal` enum,
/// using terminal-specific options for window size and title.
///
/// `started_fifo` is an optional path the launched shell writes to just before
/// exec'ing the command, so the caller can detect that terminal initialization
/// succeeded. Only the Ghostty macOS path currently honors it; other paths
/// report `signals_started = false` in the returned outcome.
pub fn launch_terminal(
    terminal: &Terminal,
    options: &LaunchOptions,
    command: impl AsRef<OsStr>,
    args: &[OsString],
    started_fifo: Option<&Path>,
) -> std::io::Result<LaunchOutcome> {
    match terminal {
        Terminal::Wezterm => launch_wezterm(options, command, args).map(|status| LaunchOutcome {
            status,
            signals_started: false,
        }),
        Terminal::Ghostty => launch_ghostty(options, command, args, started_fifo),
    }
}

/// Launch WezTerm with WezTerm-specific options.
fn launch_wezterm(
    options: &LaunchOptions,
    command: impl AsRef<OsStr>,
    args: &[OsString],
) -> std::io::Result<ExitStatus> {
    let cols_config = format!("initial_cols={}", options.window_cols);
    let rows_config = format!("initial_rows={}", options.window_rows);

    // On macOS, `open -n -a WezTerm` spawns a new app instance even if WezTerm
    // is already running; invoking the `wezterm` CLI on macOS does not, so the
    // review window would attach to an existing session.
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = crate::infra::process::new_command("open");
        c.args(["-n", "-a", "WezTerm", "--args"]);
        c
    } else {
        crate::infra::external_tool::ExternalTool::Wezterm.command()
    };

    cmd.args([
        "--config",
        "window_decorations=\"TITLE | RESIZE\"",
        "--config",
        &cols_config,
        "--config",
        &rows_config,
        "start",
        "--class",
        &options.window_title,
        "--",
    ]);
    cmd.arg(command);
    cmd.args(args);
    cmd.status()
}

/// Launch Ghostty with Ghostty-specific options.
///
/// On macOS, uses a wrapper script to avoid `open` mishandling multiple `-e`
/// arguments (which causes permission dialogs, window size issues, and tmux
/// interference). On Linux, invokes `ghostty` directly.
fn launch_ghostty(
    options: &LaunchOptions,
    command: impl AsRef<OsStr>,
    args: &[OsString],
    started_fifo: Option<&Path>,
) -> std::io::Result<LaunchOutcome> {
    if cfg!(target_os = "macos") {
        let signals_started = started_fifo.is_some();
        launch_ghostty_macos(options, command, args, started_fifo).map(|status| LaunchOutcome {
            status,
            signals_started,
        })
    } else {
        launch_ghostty_linux(options, command, args).map(|status| LaunchOutcome {
            status,
            signals_started: false,
        })
    }
}

/// Launch Ghostty on Linux by invoking the binary directly.
fn launch_ghostty_linux(
    options: &LaunchOptions,
    command: impl AsRef<OsStr>,
    args: &[OsString],
) -> std::io::Result<ExitStatus> {
    let width_flag = format!("--window-width={}", options.window_cols);
    let height_flag = format!("--window-height={}", options.window_rows);
    let title_flag = format!("--title={}", options.window_title);

    let mut cmd = crate::infra::external_tool::ExternalTool::Ghostty.command();
    cmd.args([&width_flag, &height_flag, &title_flag, "-e"]);
    cmd.arg(command);
    cmd.args(args);
    cmd.status()
}

/// Launch Ghostty on macOS via AppleScript.
///
/// Uses `osascript` to tell the running Ghostty instance to open a new window
/// with a surface configuration, instead of `open -na` which suffers from a
/// race condition with `--quit-after-last-window-closed`: the window may fail
/// to appear while the process lingers (ghostty-org/ghostty#8643).
///
/// AppleScript adds a window to the existing Ghostty instance, avoiding both
/// the race condition and zombie process accumulation. Uses `--command` (not
/// `-e`) in the surface config to bypass the security permission dialog
/// introduced in Ghostty v1.2.0 (GHSA-q9fg-cpmh-c78x).
///
/// Window size/position options are not available via surface configuration,
/// so they are omitted in favor of reliability.
fn launch_ghostty_macos(
    _options: &LaunchOptions,
    command: impl AsRef<OsStr>,
    args: &[OsString],
    started_fifo: Option<&Path>,
) -> std::io::Result<ExitStatus> {
    // Signal file: the wrapper script touches this when the command exits.
    // A background watcher polls for it to close the window and restore focus.
    // Use a unique path in the temp directory (not pre-created) so the watcher
    // detects the file appearing.
    let signal_path_buf = std::env::temp_dir().join(format!(
        "armyknife-ghostty-done-{}-{}.signal",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));

    let wrapper_path =
        create_ghostty_wrapper_script(command, args, &signal_path_buf, started_fifo)?;

    let wrapper_str = wrapper_path.display().to_string();
    let escaped_wrapper = wrapper_str.replace('\\', "\\\\").replace('"', "\\\"");

    // Ghostty's `command` surface config runs with a minimal PATH.
    // Pass the current PATH so tools installed via mise (e.g. nvim) are found.
    let current_path = std::env::var("PATH").unwrap_or_default();
    let escaped_path = current_path.replace('\\', "\\\\").replace('"', "\\\"");

    // Open a new Ghostty window via AppleScript. Record the previous front
    // window and new window IDs so the background watcher can close the new
    // window and re-activate the previous one.
    let script = formatdoc! {r#"
        tell application "Ghostty"
            set prevWin to ""
            try
                set prevWin to id of front window
            end try
            set cfg to new surface configuration
            set command of cfg to "{escaped_wrapper}"
            set environment variables of cfg to {{"PATH={escaped_path}"}}
            set newWin to new window with configuration cfg
            set newWinId to id of newWin
            return prevWin & "," & newWinId
        end tell"#};

    let output = crate::infra::process::new_command("osascript")
        .args(["-e", &script])
        .output()?;

    if !output.status.success() {
        return Err(std::io::Error::other(
            String::from_utf8_lossy(&output.stderr).to_string(),
        ));
    }

    let ids = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let Some((prev_win_id, new_win_id)) = ids.split_once(',') else {
        return Err(std::io::Error::other(format!(
            "unexpected AppleScript output: {ids}"
        )));
    };

    // Spawn a background watcher that polls for the signal file (created by
    // the wrapper script's EXIT trap) then closes the Ghostty window and
    // re-activates the previous one. This runs outside Ghostty so AppleScript
    // focus commands work reliably.
    let signal_str = signal_path_buf.display().to_string();
    let escaped_signal = signal_str.replace('\'', "'\\''");
    let escaped_new_win = new_win_id.replace('\'', "'\\''");
    let escaped_prev_win = prev_win_id.replace('\'', "'\\''");

    let watcher_sh = formatdoc! {"
        while [ ! -f '{escaped_signal}' ]; do sleep 0.3; done
        rm -f '{escaped_signal}'
        osascript -e 'tell application \"Ghostty\"
            try
                close window (first window whose id is \"{escaped_new_win}\")
            end try
            try
                activate window (first window whose id is \"{escaped_prev_win}\")
                activate
            end try
        end tell'"};

    let mut watcher = crate::infra::process::new_command("bash");
    watcher
        .args(["-c", &watcher_sh])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());

    // SAFETY: `setsid` is async-signal-safe, so it is safe to call in `pre_exec`.
    // Leaves our process group so the watcher survives runners that kill the
    // whole group when the command returns.
    unsafe {
        watcher.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    watcher.spawn()?;

    Ok(output.status)
}

/// Create a temporary shell script that executes the given command with arguments.
///
/// The script is persisted to disk (not auto-deleted) because the caller returns
/// immediately before Ghostty reads it. The script removes itself after execution
/// and touches `signal_path` so the background watcher can detect completion.
fn create_ghostty_wrapper_script(
    command: impl AsRef<OsStr>,
    args: &[OsString],
    signal_path: &Path,
    started_fifo: Option<&Path>,
) -> std::io::Result<std::path::PathBuf> {
    let wrapper = tempfile::Builder::new()
        .prefix("armyknife-ghostty-")
        .suffix(".sh")
        .tempfile()?;

    // Persist so the file survives after this function returns
    let (mut file, path) = wrapper.keep().map_err(|e| e.error)?;

    let command_str = command.as_ref().to_string_lossy();

    let quoted_cmd = shlex::try_quote(&command_str)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;

    // Self-cleanup: the script removes itself via a trap after the command exits,
    // and touches the signal file so the background watcher can detect completion.
    // `exec` is not used because it replaces the shell process and would discard
    // the trap handler. Paths are stored in variables to avoid quoting issues
    // inside the trap string.
    let self_path = path.display().to_string();
    let quoted_self = shlex::try_quote(&self_path)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    let signal_str = signal_path.display().to_string();
    let quoted_signal = shlex::try_quote(&signal_str)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;

    // Write the started-fifo signal before running the command so the parent
    // can detect that the terminal (and therefore this wrapper shell) actually
    // started executing. The write is done in a detached background subshell
    // so we never block on it — if the parent has already bailed out, the
    // orphaned subshell exits harmlessly when the FIFO is unlinked.
    let started_line = match started_fifo {
        Some(fifo) => {
            let fifo_str = fifo.display().to_string();
            let quoted_fifo = shlex::try_quote(&fifo_str)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?
                .into_owned();
            formatdoc! {"
                ( printf 0 > {quoted_fifo} ) </dev/null >/dev/null 2>&1 &
                disown
            "}
        }
        None => String::new(),
    };

    let mut script = formatdoc! {"
        #!/bin/bash
        _SELF={quoted_self}
        _SIGNAL={quoted_signal}
        trap 'rm -f \"$_SELF\"; touch \"$_SIGNAL\"' EXIT
        {started_line}{quoted_cmd}"};
    for arg in args {
        let arg_str = arg.to_string_lossy();
        let quoted_arg = shlex::try_quote(&arg_str)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
        script.push(' ');
        script.push_str(&quoted_arg);
    }
    script.push('\n');

    file.write_all(script.as_bytes())?;
    file.flush()?;

    // Make the wrapper script executable
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let metadata = file.metadata()?;
        let mut perms = metadata.permissions();
        perms.set_mode(0o755);
        file.set_permissions(perms)?;
    }

    Ok(path)
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::process::{ChildStdin, ExitStatus, Stdio};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::*;
    use crate::shared::testing::wait_until_zombie;

    struct WaitingChild {
        terminations: Arc<AtomicUsize>,
    }

    impl ReviewEditorChild for WaitingChild {
        fn id(&self) -> u32 {
            // A process that outlives the wait.
            std::process::id()
        }

        fn wait(&mut self) -> std::io::Result<ExitStatus> {
            Err(std::io::Error::other("the editor never exits"))
        }

        fn terminate_and_wait(&mut self) -> std::io::Result<()> {
            self.terminations.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    #[rstest]
    #[case::nvim(
        "/opt/nvim/bin/nvim",
        &[
            "/tmp/draft.md",
            "-c",
            "call writefile([v:servername, v:progpath, getpid()], '/tmp/draft.md.nvim-server')",
        ]
    )]
    #[case::other_editor("/usr/bin/vi", &["/tmp/draft.md"])]
    fn review_editor_records_its_address_only_for_nvim(
        #[case] editor_command: &str,
        #[case] expected_args: &[&str],
    ) {
        let command = review_editor_command(editor_command, Path::new("/tmp/draft.md"), None);

        assert_eq!(command.get_args().collect::<Vec<_>>(), expected_args);
    }

    #[rstest]
    #[case::watch_web_finish(b'0')]
    #[case::watch_web_action(b'1')]
    #[case::replies_pushed(b'p')]
    #[case::threads_resolved(b't')]
    #[case::pull_request_closed(b'c')]
    #[case::pull_request_merged(b'm')]
    fn keeps_the_editor_open_until_unsaved_input_is_cleared(#[case] signal: u8) {
        let directory = tempfile::tempdir().expect("review directory should be created");
        let document_path = directory.path().join("review.md");
        let finish_fifo_path = super::super::finish_request_fifo_path(&document_path);
        let finish_ack_fifo_path = super::super::finish_ack_fifo_path(&document_path);
        super::super::create_fifo_at_path(&finish_fifo_path)
            .expect("finish FIFO should be created");
        super::super::create_fifo_at_path(&finish_ack_fifo_path)
            .expect("acknowledgement FIFO should be created");
        let mut finish_reader = super::super::open_fifo_reader(&finish_fifo_path)
            .expect("finish FIFO should be opened");
        let mut ack_reader = super::super::open_fifo_reader(&finish_ack_fifo_path)
            .expect("acknowledgement FIFO should be opened");
        let unsaved_input = Arc::new(AtomicBool::new(true));
        let terminations = Arc::new(AtomicUsize::new(0));
        let request_actor = {
            let document_path = document_path.clone();
            let unsaved_input = unsaved_input.clone();
            let terminations = terminations.clone();
            std::thread::spawn(move || {
                let mut child = WaitingChild { terminations };
                wait_for_editor_or_finish_request_with(
                    &mut child,
                    &mut finish_reader,
                    &document_path,
                    |_| unsaved_input.load(Ordering::SeqCst),
                )
            })
        };

        super::super::signal_fifo_with_byte(&finish_fifo_path, signal);
        let rejected_ack = super::super::review_finish::wait_for_finish_ack(
            &mut ack_reader,
            Duration::from_secs(2),
        )
        .expect("unsaved request should be acknowledged");
        let finish_fifo_remains = finish_fifo_path.exists();
        unsaved_input.store(false, Ordering::SeqCst);
        super::super::signal_fifo_with_byte(&finish_fifo_path, signal);
        let accepted = request_actor
            .join()
            .expect("review editor waiter should exit")
            .expect("clean request should finish the review");

        assert_eq!(
            (
                rejected_ack,
                finish_fifo_remains,
                accepted,
                terminations.load(Ordering::SeqCst),
            ),
            (b'2', true, ReviewEditorOutcome::FinishRequested(signal), 1,),
        );
    }

    #[test]
    #[ignore = "spawned as a review editor by the tests below"]
    fn editor_worker() {
        // A test that never sends the exit code then fails instead of hanging.
        let _deadline = super::super::TestWorkerDeadline::new(Duration::from_secs(30));
        let mut code = [0_u8];
        std::io::stdin()
            .read_exact(&mut code)
            .expect("exit code should be sent");
        std::process::exit(i32::from(code[0]));
    }

    /// A review whose editor is a real child process that runs until it is sent its exit code.
    struct Review {
        editor: Child,
        stdin: Option<ChildStdin>,
        _directory: TempDir,
        document_path: std::path::PathBuf,
        finish_reader: std::fs::File,
        ack_reader: std::fs::File,
    }

    fn exit_editor(stdin: &mut Option<ChildStdin>, code: u8) {
        stdin
            .take()
            .expect("editor should still be running")
            .write_all(&[code])
            .expect("exit code should be sent");
    }

    #[fixture]
    fn review() -> Review {
        let directory = tempfile::tempdir().expect("review directory should be created");
        let document_path = directory.path().join("review.md");
        let open = |path: std::path::PathBuf| {
            super::super::create_fifo_at_path(&path).expect("FIFO should be created");
            super::super::open_fifo_reader(&path).expect("FIFO should be opened")
        };
        let finish_reader = open(super::super::finish_request_fifo_path(&document_path));
        let ack_reader = open(super::super::finish_ack_fifo_path(&document_path));
        let mut command = crate::infra::process::new_command(
            std::env::current_exe().expect("test executable path"),
        );
        command
            .args([
                "--exact",
                "shared::human_in_the_loop::editor::tests::editor_worker",
                "--ignored",
                "--nocapture",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut editor = crate::infra::process::spawn(command).expect("editor should spawn");
        let stdin = editor.stdin.take();
        Review {
            editor,
            stdin,
            _directory: directory,
            document_path,
            finish_reader,
            ack_reader,
        }
    }

    fn exited(code: u8) -> ReviewEditorOutcome {
        use std::os::unix::process::ExitStatusExt;
        ReviewEditorOutcome::Exited(ExitStatus::from_raw(i32::from(code) << 8))
    }

    #[rstest]
    #[case::success(0)]
    #[case::failure(3)]
    fn returns_the_exit_status_of_an_editor_that_exits_by_itself(
        mut review: Review,
        #[case] code: u8,
    ) {
        exit_editor(&mut review.stdin, code);

        let outcome = wait_for_editor_or_finish_request_with(
            &mut review.editor,
            &mut review.finish_reader,
            &review.document_path,
            |_| false,
        )
        .expect("editor exit should be reported");

        assert_eq!(outcome, exited(code));
    }

    #[rstest]
    fn waits_for_the_editor_to_exit_after_rejecting_a_finish_request(mut review: Review) {
        super::super::signal_fifo_with_byte(
            &super::super::finish_request_fifo_path(&review.document_path),
            b'0',
        );

        let outcome = wait_for_editor_or_finish_request_with(
            &mut review.editor,
            &mut review.finish_reader,
            &review.document_path,
            |_| {
                exit_editor(&mut review.stdin, 3);
                true
            },
        )
        .expect("editor exit should be reported");
        let ack = super::super::review_finish::wait_for_finish_ack(
            &mut review.ack_reader,
            Duration::ZERO,
        )
        .expect("unsaved request should be acknowledged");

        assert_eq!((outcome, ack), (exited(3), b'2'));
    }

    #[rstest]
    fn prefers_a_finish_request_that_arrives_with_the_editor_exit(mut review: Review) {
        exit_editor(&mut review.stdin, 0);
        wait_until_zombie(review.editor.id());
        super::super::signal_fifo_with_byte(
            &super::super::finish_request_fifo_path(&review.document_path),
            b'0',
        );

        let outcome = wait_for_editor_or_finish_request_with(
            &mut review.editor,
            &mut review.finish_reader,
            &review.document_path,
            |_| false,
        )
        .expect("finish request should be accepted");

        assert_eq!(outcome, ReviewEditorOutcome::FinishRequested(b'0'));
    }
}
