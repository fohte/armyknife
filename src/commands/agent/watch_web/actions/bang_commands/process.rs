use std::io;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tempfile::TempPath;

use super::super::CommandResult;
use super::OUTPUT_TAIL_BYTES;
use super::control::{CommandControl, Shell, Wake};
use crate::commands::agent::process_stop::Stop;
use crate::infra::process::wait_for_process_exit_event;
use crate::shared::command;
use crate::shared::output_tail::read_tail;

// How long a cancelled shell has to disappear after SIGKILL.
const KILLED_SHELL_WAIT: Duration = Duration::from_secs(1);

pub(in crate::commands::agent::watch_web::actions) fn execute_command(
    cwd: &std::path::Path,
    command_text: &str,
    timeout: Option<Duration>,
    control: &Arc<CommandControl>,
) -> Result<CommandResult> {
    let shell = std::env::var_os("SHELL").context("SHELL is not set")?;
    let mut process = command::new(shell);
    process.arg("-lc").arg(command_text).current_dir(cwd);
    run_command(process, timeout, control)
}

pub(in crate::commands::agent::watch_web::actions) fn run_command(
    process: Command,
    timeout: Option<Duration>,
    control: &Arc<CommandControl>,
) -> Result<CommandResult> {
    run_to_completion(process, timeout, control, Stop::default())
}

/// Goes on with a command whose shell the replaced process started.
pub(super) fn wait_for_adopted_shell(
    shell: Shell,
    control: &Arc<CommandControl>,
) -> Result<CommandResult> {
    // Removed when dropped, like the file of a command started here.
    let output = TempPath::try_from_path(shell.output_path)
        .context("failed to take over the command output file")?;
    // Signalling or reaping any other process would hit one that is not this command.
    if !is_own_child(shell.pid) {
        control.end();
        bail!("the command is no longer a child of watch-web");
    }
    wait_for_shell(shell.pid, output, None, control, Stop::default())
}

fn run_to_completion(
    mut process: Command,
    timeout: Option<Duration>,
    control: &Arc<CommandControl>,
    stop: Stop,
) -> Result<CommandResult> {
    // A command cancelled before it started must not run at all.
    if control.is_cancelled() {
        return Ok(CommandResult {
            exit_code: 1,
            output: String::new(),
            timed_out: false,
        });
    }
    // Removed when dropped, and readable only by the owner.
    // shortcut: the file grows with all the output until the command ends, or without limit if
    // watch-web stops first; cap it if commands that print gigabytes fill the disk.
    let output_file = tempfile::Builder::new()
        .prefix("armyknife-watch-web-command-")
        // A command that reopens its output (`> /dev/stderr`) gets a separate offset; appending
        // keeps later writes from overwriting that. On Linux such a `>` also empties the file.
        .append(true)
        .tempfile()
        .context("failed to create command output file")?;
    let duplicate_output = || {
        output_file
            .as_file()
            .try_clone()
            .context("failed to open command output file")
    };
    process
        .stdin(Stdio::null())
        .stdout(duplicate_output()?)
        .stderr(duplicate_output()?)
        .process_group(0);
    let pid = process.spawn().context("failed to start login shell")?.id();
    let output = output_file.into_temp_path();
    control.started(Shell {
        pid,
        output_path: output.to_path_buf(),
    });
    wait_for_shell(pid, output, timeout, control, stop)
}

fn wait_for_shell(
    pid: u32,
    output: TempPath,
    timeout: Option<Duration>,
    control: &Arc<CommandControl>,
    stop: Stop,
) -> Result<CommandResult> {
    let wakes = control.wakes();
    let watched = Arc::clone(control);
    thread::spawn(move || {
        let exited = wait_for_process_exit_event(pid, None, None);
        // Here, so that a cancel is refused as soon as the exit is known.
        watched.end();
        let _ = wakes.send(Wake::ShellExited(exited));
    });
    let exited = match control.wait(timeout) {
        Ok(Wake::ShellExited(exited)) => exited,
        Ok(Wake::Cancel) => {
            stop.stop_tree(pid);
            Ok(true)
        }
        // `control` holds a sender, so the channel cannot disconnect.
        Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => Ok(false),
    };
    let cancelled = control.end();
    // The shell can exit as the wait runs out, or while a restart holds the command.
    let exited = match exited {
        Ok(false) => wait_for_process_exit_event(pid, None, Some(Duration::ZERO)),
        exited => exited,
    };
    // Before reaping, so that the process group ID cannot have been reused.
    terminate_process_group(pid);
    // A shell that became another user's process (`exec sudo`) survives SIGKILL.
    let unkillable = cancelled
        && !wait_for_process_exit_event(pid, None, Some(KILLED_SHELL_WAIT)).unwrap_or(true);
    let exit_code = if unkillable {
        thread::spawn(move || reap(pid));
        None
    } else {
        reap(pid).context("failed to stop login shell")?
    };
    let timed_out = !exited.context("failed to wait for login shell")?;

    let tail = read_tail(&output, OUTPUT_TAIL_BYTES).context("failed to read command output")?;
    Ok(CommandResult {
        exit_code: if timed_out {
            124
        } else {
            exit_code.unwrap_or(1)
        },
        output: if tail.truncated {
            format!("[earlier output omitted]\n{}", tail.text)
        } else {
            tail.text
        },
        timed_out,
    })
}

fn terminate_process_group(pid: u32) {
    let Ok(process_id) = libc::pid_t::try_from(pid) else {
        return;
    };
    // The shell may have started child processes that are still running.
    // SAFETY: the command was started in the process group matching its PID.
    let _ = unsafe { libc::kill(-process_id, libc::SIGKILL) };
}

/// Whether `pid` is a child that has not been reaped. Leaves it as it is.
fn is_own_child(pid: u32) -> bool {
    // As a process group, 0 and 1 name watch-web's own group and every process.
    if pid <= 1 {
        return false;
    }
    // SAFETY: all zeroes is a valid `siginfo_t`.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let options = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
    // SAFETY: `info` outlives the call, and `WNOWAIT` does not reap.
    unsafe { libc::waitid(libc::P_PID, pid, &mut info, options) == 0 }
}

/// Returns `None` for a shell ended by a signal.
fn reap(pid: u32) -> io::Result<Option<i32>> {
    let pid = libc::pid_t::try_from(pid).map_err(io::Error::other)?;
    let mut status = 0;
    // SAFETY: `status` outlives the call.
    while unsafe { libc::waitpid(pid, &mut status, 0) } == -1 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    Ok(ExitStatus::from_raw(status).code())
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::io;
    use std::os::unix::ffi::OsStrExt;
    use std::process::Command;
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use indoc::indoc;
    use rstest::rstest;

    use super::{CommandControl, CommandResult, Stop, run_to_completion};
    use crate::infra::process::{
        process_start_time, send_signal_to_process, wait_for_process_exit,
    };

    // These tests spawn a real `sh`: the behavior under test is what the OS does with the
    // process, its group, and its output file. No login shell, so that no profile adds output.
    fn run(script: &str, timeout: Option<Duration>) -> (i32, String, bool) {
        let mut process = Command::new("sh");
        process.args(["-c", script]);
        let CommandResult {
            exit_code,
            output,
            timed_out,
        } = run_to_completion(process, timeout, &Arc::default(), Stop::default())
            .expect("command should run");
        (exit_code, output, timed_out)
    }

    #[rstest]
    #[case::interleaved_streams(
        "echo one; echo two >&2; echo three; echo four >&2; exit 3",
        Some(Duration::from_secs(10)),
        (3, indoc! {"
            one
            two
            three
            four
        "}, false),
    )]
    #[case::no_output("true", Some(Duration::from_secs(10)), (0, "", false))]
    #[case::without_limit("echo done", None, (0, "done\n", false))]
    #[case::timed_out("echo started; sleep 30", Some(Duration::from_secs(2)), (124, "started\n", true))]
    fn returns_exit_code_and_output_in_written_order(
        #[case] script: &str,
        #[case] timeout: Option<Duration>,
        #[case] expected: (i32, &str, bool),
    ) {
        let (exit_code, output, timed_out) = run(script, timeout);

        assert_eq!((exit_code, output.as_str(), timed_out), expected);
    }

    #[tokio::test]
    async fn publishes_the_output_while_the_command_runs() {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let ready = directory.path().join("ready");
        let c_ready = CString::new(ready.as_os_str().as_bytes()).expect("path without NUL");
        // SAFETY: `c_ready` is a NUL-terminated string that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(c_ready.as_ptr(), 0o600) }, 0);
        let mut process = Command::new("sh");
        process
            .args([
                "-c",
                r#"echo one; echo two >&2; echo three; echo > "$ready"; sleep 30"#,
            ])
            .env("ready", &ready);
        let control = Arc::<CommandControl>::default();
        let mut output_path = control.output_path();
        let command = thread::spawn({
            let control = Arc::clone(&control);
            move || run_to_completion(process, None, &control, Stop::default())
        });

        // The script can signal before the path is published.
        let path = tokio::time::timeout(
            Duration::from_secs(5),
            output_path.wait_for(Option::is_some),
        )
        .await
        .expect("the path should be published")
        .expect("the control should be alive")
        .clone()
        .expect("a published path");
        // Blocks until the script has written and closed the FIFO.
        std::fs::read_to_string(ready).expect("ready should be read");
        let while_running = std::fs::read_to_string(path).expect("output");
        control.cancel();
        command
            .join()
            .expect("command thread should finish")
            .expect("command should run");

        assert_eq!(
            while_running,
            indoc! {"
                one
                two
                three
            "},
        );
    }

    #[test]
    fn keeps_only_the_end_of_long_output() {
        let result = run("printf x; printf '%016384d' 0", None);

        assert_eq!(
            result,
            (
                0,
                format!("[earlier output omitted]\n{}", "0".repeat(16 * 1024)),
                false,
            ),
        );
    }

    #[test]
    fn stops_processes_left_in_the_group_when_the_command_exits() {
        let (_, output, _) = run("sleep 30 & printf %s \"$!\"", None);
        let background_pid = output.parse().expect("the shell should print the PID");

        assert!(wait_for_process_exit(
            background_pid,
            Duration::from_secs(5)
        ));
    }

    struct Cancelled {
        output: String,
        cancelled: bool,
        /// The PID the script wrote to `$ready`.
        pid: u32,
        elapsed: Duration,
    }

    /// Runs `script` and cancels it once it writes a PID to `$ready`.
    fn cancel_once_ready(script: &str, stop: Stop) -> Cancelled {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let ready = directory.path().join("ready");
        let c_ready = CString::new(ready.as_os_str().as_bytes()).expect("path without NUL");
        // SAFETY: `c_ready` is a NUL-terminated string that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(c_ready.as_ptr(), 0o600) }, 0);
        let mut process = Command::new("sh");
        process.args(["-c", script]).env("ready", &ready);
        let control = Arc::<CommandControl>::default();
        let canceller = thread::spawn({
            let control = Arc::clone(&control);
            move || {
                // Blocks until the script has written and closed the FIFO.
                let pid = std::fs::read_to_string(ready).expect("ready should be read");
                let started = Instant::now();
                control.cancel();
                (pid.trim().parse().expect("a PID"), started)
            }
        });

        let result = run_to_completion(process, None, &control, stop).expect("command should run");
        let (pid, started) = canceller.join().expect("canceller should finish");

        Cancelled {
            output: result.output,
            cancelled: control.end(),
            pid,
            elapsed: started.elapsed(),
        }
    }

    // `perl` moves to another process group and handles signals the same way on macOS and Linux.
    #[rstest]
    #[case::stops_on_sigterm(r#"sleep 30 & echo "$!" > "$ready"; wait"#, Duration::from_secs(30))]
    #[case::ignores_sigterm(
        r#"trap '' TERM; sleep 30 & echo "$!" > "$ready"; wait"#,
        Duration::from_millis(500)
    )]
    #[case::in_another_group(
        r#"perl -e 'setpgrp(0, 0); open F, ">", $ENV{ready}; print F $$; close F; sleep 30' & wait"#,
        Duration::from_secs(30)
    )]
    #[case::in_another_group_and_ignores_sigterm(
        r#"perl -e '$SIG{TERM} = "IGNORE"; setpgrp(0, 0); open F, ">", $ENV{ready}; print F $$; close F; sleep 30' & wait"#,
        Duration::from_millis(500)
    )]
    fn cancel_stops_every_process(#[case] script: &str, #[case] grace: Duration) {
        let run = cancel_once_ready(
            script,
            Stop {
                grace,
                ..Stop::default()
            },
        );

        assert_eq!(
            (
                run.cancelled,
                wait_for_process_exit(run.pid, Duration::from_secs(5)),
                run.elapsed < Duration::from_secs(10),
            ),
            (true, true, true),
        );
    }

    #[test]
    fn cancel_keeps_the_output_of_a_child_that_cleans_up_after_the_shell_exits() {
        let run = cancel_once_ready(
            r#"perl -e '$SIG{TERM} = sub { select undef, undef, undef, 0.2; print "cleaned\n"; exit }; open F, ">", $ENV{ready}; print F $$; close F; sleep 30' & wait"#,
            Stop::default(),
        );

        assert_eq!((run.cancelled, run.output.as_str()), (true, "cleaned\n"));
    }

    #[test]
    fn cancel_returns_while_a_process_that_cannot_be_signalled_is_left() {
        let run = cancel_once_ready(
            r#"perl -e 'setpgrp(0, 0); open F, ">", $ENV{ready}; print F $$; close F; sleep 30' & wait"#,
            Stop {
                grace: Duration::from_millis(200),
                send_signal: |_, _, _| Err(io::Error::from_raw_os_error(libc::EPERM)),
            },
        );
        let left_running = !wait_for_process_exit(run.pid, Duration::ZERO);
        let start_time = process_start_time(run.pid).expect("start time of the child");
        send_signal_to_process(run.pid, &start_time, libc::SIGKILL).expect("cleanup");

        assert_eq!((run.cancelled, left_running), (true, true));
    }

    #[test]
    fn a_command_cancelled_before_it_starts_does_not_run() {
        let mut process = Command::new("sh");
        process.args(["-c", "echo started"]);
        let control = Arc::<CommandControl>::default();
        control.cancel();

        let result = run_to_completion(process, None, &control, Stop::default())
            .expect("cancelled command should return");

        assert_eq!(
            (result.exit_code, result.output.as_str(), result.timed_out),
            (1, "", false),
        );
    }
}
