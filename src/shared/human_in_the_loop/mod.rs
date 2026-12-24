//! Human-in-the-loop review module
//!
//! Provides a reusable framework for interactive editing workflows where:
//! 1. A document is prepared for user review
//! 2. An editor (WezTerm + Neovim) is launched
//! 3. User edits the document and saves
//! 4. The result is parsed and processed

mod action_result;
mod approval;
mod document;
mod editor;
mod editor_discard;
mod editor_unsaved;
mod error;
pub mod exit_code;
mod launch;
mod lock;
mod notification;
mod pending_review;
mod queue_entry;
mod review_completion;
mod review_finish;
mod review_wait;
mod tmux;
pub(crate) use action_result::{
    ReviewDocumentAction, ReviewDocumentActionOutcome, ReviewDocumentActionResult,
    action_result_after_review_completion, clear_action_result, document_hash,
    document_hash_for_content, save_action_document_snapshot, save_action_result,
    successful_action_result, successful_action_results_in_directory,
    take_action_document_snapshot,
};
pub(crate) use pending_review::{
    ReviewDocumentMarker, is_active_pr_draft_review_marker, is_displayable_review_marker,
    is_live_review_marker, review_document_marker, review_document_path, review_marker_holders,
};
pub(crate) use review_completion::complete_review;
pub use review_finish::ReviewFinishReason;
pub(crate) use review_finish::{
    ReviewDocumentOperationLock, ReviewFinishAcknowledgement, finish_ack_fifo_path,
    finish_request_fifo_path, open_fifo_reader, request_review_finish,
    signal_review_finish_and_wait,
};
use review_finish::{
    create_fifo_at_path, open_fifo_writer, path_with_suffix, remove_fifo_if_present,
    try_read_fifo_byte,
};

pub(crate) use approval::canonical_document_path;
pub use approval::{ApprovalManager, TEST_APPROVAL_DIR_OVERRIDE};
pub use document::{Document, DocumentSchema};
pub use editor::{LaunchOptions, launch_terminal, run_editor};
pub(crate) use editor_discard::DiscardedEditor;
use editor_unsaved::editor_address_path;
pub(crate) use editor_unsaved::{UnsavedInput, editor_unsaved_input};
pub use error::{HumanInTheLoopError, Result};
pub use lock::{CleanupGuard, LockGuard};
pub use tmux::get_tmux_target;

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::shared::config::EditorConfig;
use crate::shared::diff::write_unified_diff;

const DIFF_CONTEXT_LINES: usize = 3;

/// Distinguishes PR draft reviews from other Human-in-the-Loop reviews.
pub(crate) const PR_DRAFT_REVIEW_MARKER: &str = "pr-draft-review:";

/// How long to wait for the terminal to signal it has started running the
/// review-complete command before giving up. Covers cases like macOS being
/// asleep when Claude Code invokes the command, where Ghostty's AppleScript
/// call succeeds but the terminal window never initializes.
const TERMINAL_STARTUP_TIMEOUT: Duration = Duration::from_secs(10);

#[cfg(test)]
struct TestWorkerDeadline {
    cancel: Option<std::sync::mpsc::Sender<()>>,
    watchdog: Option<std::thread::JoinHandle<()>>,
}

#[cfg(test)]
impl TestWorkerDeadline {
    fn new(timeout: Duration) -> Self {
        let (cancel, receiver) = std::sync::mpsc::channel();
        let pid = std::process::id();
        let watchdog = std::thread::spawn(move || {
            if receiver.recv_timeout(timeout).is_err() {
                // SAFETY: the watchdog targets only this test worker process.
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
            }
        });
        Self {
            cancel: Some(cancel),
            watchdog: Some(watchdog),
        }
    }
}

#[cfg(test)]
impl Drop for TestWorkerDeadline {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
        if let Some(watchdog) = self.watchdog.take() {
            let _ = watchdog.join();
        }
    }
}

/// Trait for types that handle the review completion callback.
///
/// Each use case (PR draft, issue comment, PR review reply, or simple file editing)
/// implements this trait to define how to handle the document after the user finishes editing.
pub trait ReviewHandler<S: DocumentSchema> {
    /// Command label shown in review notification titles.
    const NOTIFICATION_COMMAND_NAME: &'static str = "review";
    /// Marker recorded on the parent agent session while this review is open.
    const PENDING_REVIEW_MARKER: Option<&'static str> = None;

    /// Build the command-line arguments for the review-complete subcommand.
    ///
    /// This is called when launching WezTerm to specify what command should run
    /// after the user closes Neovim.
    fn build_complete_args(
        &self,
        document_path: &Path,
        tmux_target: Option<&str>,
        window_title: &str,
    ) -> Vec<OsString>;

    /// Called after the user finishes editing and closes Neovim.
    ///
    /// This is where you check the document's approval status and take appropriate action.
    /// Default implementation does nothing, suitable for simple editing workflows.
    fn on_review_complete(&self, _document: &Document<S>) -> Result<()> {
        Ok(())
    }

    /// Applies review completion after an external finish request.
    fn on_review_finished(
        &self,
        document: &Document<S>,
        _reason: ReviewFinishReason,
    ) -> Result<()> {
        self.on_review_complete(document)
    }

    /// Applies review completion after a watch-web finish request.
    fn on_watch_web_review_complete(&self, document: &Document<S>) -> Result<()> {
        self.on_review_complete(document)
    }
}

/// Start a review session in a tmux floating pane or configured terminal window.
///
/// This function:
/// 1. Checks for an existing lock (another editor already open)
/// 2. Creates a FIFO for completion signaling
/// 3. Launches the review-complete command in a tmux floating pane or terminal
/// 4. Blocks until the review-complete process signals completion via the FIFO
///
/// The parent and child both record their process IDs. The lock remains active
/// while either process is alive and is reclaimed when all recorded processes exit.
///
/// Returns the final document state after the user finishes editing, or `None`
/// if the editor was already open. Returns `TerminalLaunchFailed` if the
/// terminal emulator doesn't start within the startup timeout (e.g., macOS
/// asleep).
pub fn start_review<S, H>(
    document_path: &Path,
    window_title: &str,
    handler: &H,
    editor_config: &EditorConfig,
    notifications_enabled: bool,
) -> Result<Option<Document<S>>>
where
    S: DocumentSchema,
    H: ReviewHandler<S>,
{
    start_review_with_completion(
        document_path,
        window_title,
        handler,
        editor_config,
        notifications_enabled,
    )
    .map(|review| review.map(|review| review.document))
}

pub(crate) fn start_review_with_completion<S, H>(
    document_path: &Path,
    window_title: &str,
    handler: &H,
    editor_config: &EditorConfig,
    notifications_enabled: bool,
) -> Result<Option<ReviewResult<S>>>
where
    S: DocumentSchema,
    H: ReviewHandler<S>,
{
    if !document_path.exists() {
        return Err(HumanInTheLoopError::FileNotFound(
            document_path.to_path_buf(),
        ));
    }

    let tmux_pane_id = crate::shared::caller_pane::resolve_caller_pane_id();
    let document_path = if tmux_pane_id.is_some() {
        std::fs::canonicalize(document_path)?
    } else {
        document_path.to_path_buf()
    };

    // Held until the review ends, then shows the next queued review.
    let mut queue_entry = None;
    start_review_with_marker::<S, _, _>(
        &document_path,
        <H as ReviewHandler<S>>::PENDING_REVIEW_MARKER,
        |document_path, done_fifo_path, finish_fifo_path, lock_id| {
            let context = launch::ReviewContext {
                lock_id,
                done_fifo_path,
                finish_fifo_path,
                window_title,
                command_name: <H as ReviewHandler<S>>::NOTIFICATION_COMMAND_NAME,
            };
            let (session, entry) = launch::launch_review::<S, H>(
                tmux_pane_id.as_deref(),
                document_path,
                &context,
                handler,
                editor_config,
                notifications_enabled,
            )?;
            queue_entry = entry;
            Ok(ReviewLaunch {
                session,
                queue_key: queue_entry.as_ref().map(|entry| entry.key().to_string()),
            })
        },
        |session| {
            crate::infra::shpool::session_shell_pid(session)
                .map_err(|error| HumanInTheLoopError::CommandFailed(format!("{error:#}")))
        },
    )
}

pub(crate) struct ReviewResult<S> {
    pub(crate) document: Document<S>,
    pub(crate) finish_reason: Option<ReviewFinishReason>,
    pub(crate) action_result: Option<ReviewDocumentActionResult>,
}

#[cfg(test)]
fn start_review_with_launcher<S, L, P>(
    document_path: &Path,
    launch_review: L,
    resolve_shell_pid: P,
) -> Result<Option<Document<S>>>
where
    S: DocumentSchema,
    L: FnOnce(&Path, &Path, &str) -> Result<Option<String>>,
    P: FnMut(&str) -> Result<Option<u32>>,
{
    start_review_with_marker(
        document_path,
        None,
        |document_path, done_fifo_path, _finish_fifo_path, lock_id| {
            launch_review(document_path, done_fifo_path, lock_id).map(ReviewLaunch::without_queue)
        },
        resolve_shell_pid,
    )
    .map(|review| review.map(|review| review.document))
}

struct ReviewLaunch {
    session: Option<String>,
    queue_key: Option<String>,
}

impl ReviewLaunch {
    #[cfg(test)]
    fn without_queue(session: Option<String>) -> Self {
        Self {
            session,
            queue_key: None,
        }
    }
}

fn start_review_with_marker<S, L, P>(
    document_path: &Path,
    pending_review_marker: Option<&str>,
    launch_review: L,
    mut resolve_shell_pid: P,
) -> Result<Option<ReviewResult<S>>>
where
    S: DocumentSchema,
    L: FnOnce(&Path, &Path, &Path, &str) -> Result<ReviewLaunch>,
    P: FnMut(&str) -> Result<Option<u32>>,
{
    let lock_path = LockGuard::lock_path(document_path);
    let lock_guard = match LockGuard::acquire(document_path) {
        Ok(guard) => guard,
        Err(HumanInTheLoopError::Io(error))
            if error.kind() == std::io::ErrorKind::AlreadyExists =>
        {
            eprintln!("{}", editor_already_open_message(&lock_path));
            return Ok(None);
        }
        Err(error) => return Err(error),
    };

    // Snapshot the document before the editor opens so we can emit a diff
    // afterwards. Background callers (e.g. Claude Code skills launching this
    // command via run_in_background) read the diff from stdout instead of
    // re-reading the whole file, which keeps token usage proportional to the
    // edit size rather than the file size.
    let pre_edit = std::fs::read_to_string(document_path)?;

    // The address a previous review left must not be queried during this one.
    let address_path = editor_address_path(document_path);
    let _ = std::fs::remove_file(&address_path);
    let _address_cleanup = tempfile::TempPath::try_from_path(address_path)?;

    // Create a FIFO for the review-complete process to signal completion.
    // The FifoCleanupGuard ensures the FIFO is removed on early return.
    let done_fifo_path = create_fifo_with_suffix(document_path, ".done")?;
    let mut done_fifo_cleanup = FifoCleanupGuard::new(&done_fifo_path);

    // Open the reader before launching either surface so a fast completion
    // signal cannot race with the read call.
    let done_fifo_reader = open_fifo_reader(&done_fifo_path)?;

    let finish_fifo_path = create_fifo_at_path(&finish_request_fifo_path(document_path))?;
    let mut finish_fifo_cleanup = FifoCleanupGuard::new(&finish_fifo_path);
    let finish_fifo_reader = open_fifo_reader(&finish_fifo_path)?;
    let finish_ack_fifo_path = create_fifo_at_path(&finish_ack_fifo_path(document_path))?;
    let mut finish_ack_fifo_cleanup = FifoCleanupGuard::new(&finish_ack_fifo_path);

    let review = launch_review(
        document_path,
        &done_fifo_path,
        &finish_fifo_path,
        lock_guard.lock_id(),
    )?;

    let completion_signal = {
        let _pending_review = pending_review::PendingReviewGuard::for_current_session(
            pending_review_marker,
            document_path,
            review.queue_key.as_deref(),
        );
        if let Some(session) = review.session.as_deref() {
            review_wait::wait_for_fifo_signal_or_process_exit(
                done_fifo_reader,
                &done_fifo_path,
                || resolve_shell_pid(session),
            )?
        } else {
            review_wait::wait_for_fifo_signal_or_process_exit(
                done_fifo_reader,
                &done_fifo_path,
                || lock_guard.review_child_pid(),
            )?
        }
    };

    let action_result = action_result_after_review_completion(completion_signal, document_path)?;
    let completed_by_watch_web = action_result.is_some();
    if let Some(action_result) = action_result.as_ref() {
        action_result.print_for_agent();
    }

    drop(finish_fifo_reader);
    finish_fifo_cleanup.disarm();
    let _ = remove_fifo_if_present(&finish_fifo_path);
    finish_ack_fifo_cleanup.disarm();
    let _ = remove_fifo_if_present(&finish_ack_fifo_path);

    // Clean up the FIFO (disarm guard since we're cleaning up explicitly)
    done_fifo_cleanup.disarm();
    let _ = std::fs::remove_file(&done_fifo_path);

    // Emit a diff of what the user edited so background callers can pick it
    // up from stdout without re-reading the file.
    let post_edit = if completed_by_watch_web {
        match take_action_document_snapshot(document_path)? {
            Some(snapshot) => snapshot,
            None => std::fs::read_to_string(document_path)?,
        }
    } else {
        std::fs::read_to_string(document_path)?
    };
    if let Err(e) = print_edit_diff(&pre_edit, &post_edit)
        && e.kind() != std::io::ErrorKind::BrokenPipe
    {
        return Err(e.into());
    }

    // Reuse the in-memory `post_edit` for the document parse to avoid a
    // second read of the same file.
    let document = Document::<S>::from_content(document_path.to_path_buf(), &post_edit)?;
    let finish_reason = ReviewFinishReason::from_completion_signal(completion_signal);
    Ok(Some(ReviewResult {
        document,
        finish_reason,
        action_result,
    }))
}

fn editor_already_open_message(lock_path: &Path) -> String {
    format!(
        "Skipped: Editor is already open for this file (lock: {}).",
        lock_path.display()
    )
}

/// Write a unified diff of pre/post edit content to stdout, or `(no edits)`
/// when unchanged. Color is enabled only when stdout is a TTY.
fn print_edit_diff(pre: &str, post: &str) -> std::io::Result<()> {
    use crossterm::tty::IsTty;
    let use_color = std::io::stdout().is_tty();
    let mut stdout = std::io::stdout().lock();
    write_edit_diff(&mut stdout, pre, post, use_color)
}

/// Emit a hunk-based unified diff between `pre` and `post` to `writer`, or a
/// "(no edits)" notice when they match. Factored out for unit testing.
fn write_edit_diff<W: Write>(
    writer: &mut W,
    pre: &str,
    post: &str,
    use_color: bool,
) -> std::io::Result<()> {
    if pre == post {
        writeln!(writer, "(no edits)")?;
        return Ok(());
    }
    write_unified_diff(writer, pre, post, DIFF_CONTEXT_LINES, use_color)
}

/// Create a FIFO (named pipe) next to `document_path` with the given suffix.
///
/// Example: suffix `.done` for `/tmp/foo.md` yields `/tmp/foo.md.done`.
#[cfg(unix)]
fn create_fifo_with_suffix(document_path: &Path, suffix: &str) -> Result<PathBuf> {
    create_fifo_at_path(&path_with_suffix(document_path, suffix))
}

/// Wait for a FIFO signal until `timeout`, returning `TerminalLaunchFailed` on expiry.
/// Used for the started-FIFO so a dead terminal emulator doesn't cause the parent process to hang.
///
/// `file` is non-blocking, so this waits for it to become readable until the deadline passes.
#[cfg(unix)]
fn wait_for_fifo_signal_with_timeout(
    mut file: std::fs::File,
    _fifo_path: &Path,
    timeout: Duration,
) -> Result<()> {
    use std::os::fd::AsRawFd;
    use std::time::Instant;

    let deadline = Instant::now() + timeout;
    loop {
        if try_read_fifo_byte(&mut file)?.is_some() {
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(HumanInTheLoopError::TerminalLaunchFailed {
                timeout_secs: timeout.as_secs(),
            });
        }
        crate::infra::process::wait_for_exit_or_readable_fd(&[], file.as_raw_fd(), Some(remaining));
    }
}

/// RAII guard that removes the FIFO file on drop.
///
/// Used in `start_review` to ensure the FIFO is cleaned up on early-return
/// error paths (e.g., if `current_exe()` or `launch_terminal()` fails).
struct FifoCleanupGuard {
    fifo_path: PathBuf,
    disarmed: bool,
}

impl FifoCleanupGuard {
    fn new(fifo_path: &Path) -> Self {
        Self {
            fifo_path: fifo_path.to_path_buf(),
            disarmed: false,
        }
    }

    fn disarm(&mut self) {
        self.disarmed = true;
    }
}

impl Drop for FifoCleanupGuard {
    fn drop(&mut self) {
        if !self.disarmed {
            let _ = remove_fifo_if_present(&self.fifo_path);
        }
    }
}

/// RAII guard that writes to a FIFO on drop to signal the waiting process.
///
/// Ensures the FIFO is signaled even if the review-complete process panics
/// or encounters an error, preventing the parent process from hanging.
///
/// Uses `O_NONBLOCK` when opening the FIFO so that if the parent reader
/// process has already exited (e.g., Ctrl+C), the write silently fails
/// instead of blocking forever.
///
/// Should be created as early as possible in the review-complete process
/// to ensure signaling even if later initialization (e.g., config loading) fails.
pub struct FifoSignalGuard {
    fifo_path: PathBuf,
    signal: u8,
}

impl FifoSignalGuard {
    pub fn new(fifo_path: &Path) -> Self {
        Self {
            fifo_path: fifo_path.to_path_buf(),
            signal: b'0',
        }
    }

    pub fn set_signal(&mut self, signal: u8) {
        self.signal = signal;
    }
}

impl Drop for FifoSignalGuard {
    fn drop(&mut self) {
        signal_fifo_with_byte(&self.fifo_path, self.signal);
    }
}

/// Write to a FIFO in non-blocking mode.
///
/// Uses `O_WRONLY | O_NONBLOCK` so the open returns ENXIO immediately
/// if no reader has the FIFO open, instead of blocking forever.
pub(crate) fn signal_fifo_with_byte(fifo_path: &Path, byte: u8) {
    let _ = try_signal_fifo_with_byte(fifo_path, byte);
}

pub(crate) fn try_signal_fifo_with_byte(fifo_path: &Path, byte: u8) -> std::io::Result<()> {
    #[cfg(unix)]
    open_fifo_writer(fifo_path)?.write_all(&[byte])?;

    #[cfg(not(unix))]
    let _ = (fifo_path, byte);

    Ok(())
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use serde::{Deserialize, Serialize};
    use tempfile::TempDir;

    #[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
    struct ReviewTestSchema;

    impl DocumentSchema for ReviewTestSchema {
        fn is_approved(&self) -> bool {
            false
        }
    }

    #[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
    struct WatchWebReviewSchema {
        submit: bool,
    }

    impl DocumentSchema for WatchWebReviewSchema {
        fn is_approved(&self) -> bool {
            self.submit
        }
    }

    struct ReviewDocumentFixture {
        _temp_dir: TempDir,
        path: PathBuf,
    }

    #[fixture]
    fn review_document() -> ReviewDocumentFixture {
        let temp_dir = TempDir::new().expect("tempdir");
        let path = temp_dir.path().join("review.md");
        std::fs::write(&path, "draft").expect("write document");
        ReviewDocumentFixture {
            _temp_dir: temp_dir,
            path,
        }
    }

    #[test]
    #[ignore = "spawned by the killed review child integration test"]
    fn killed_review_child_worker() {
        let document_path = PathBuf::from(
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_DOCUMENT").expect("document path"),
        );
        let lock_id = std::env::var("ARMYKNIFE_REVIEW_TEST_LOCK_ID").expect("lock ID");
        let ready_file =
            PathBuf::from(std::env::var_os("ARMYKNIFE_REVIEW_TEST_READY_FILE").expect("ready"));
        let _cleanup_guard =
            CleanupGuard::new(&document_path, &lock_id, None).expect("register review child");
        std::fs::write(ready_file, "ready").expect("write ready marker");

        loop {
            std::thread::park();
        }
    }

    #[test]
    #[ignore = "spawned by the watch-web review action integration test"]
    fn watch_web_review_parent_worker() {
        use std::io::Write;
        use std::ops::{Deref, DerefMut};
        use std::os::fd::AsRawFd;
        use std::process::Stdio;

        struct ChildGuard(std::process::Child);

        impl Deref for ChildGuard {
            type Target = std::process::Child;

            fn deref(&self) -> &Self::Target {
                &self.0
            }
        }

        impl DerefMut for ChildGuard {
            fn deref_mut(&mut self) -> &mut Self::Target {
                &mut self.0
            }
        }

        impl Drop for ChildGuard {
            fn drop(&mut self) {
                if self.0.try_wait().ok().flatten().is_none() {
                    let _ = self.0.kill();
                }
                let _ = self.0.wait();
            }
        }

        let _deadline = TestWorkerDeadline::new(Duration::from_secs(30));

        let document_path = PathBuf::from(
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_DOCUMENT").expect("document path"),
        );
        let ready_file =
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_READY_FILE").expect("ready file path");
        let release_file =
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_RELEASE_FILE").expect("release file path");
        let finished_file = std::env::var_os("ARMYKNIFE_REVIEW_TEST_FINISHED_FILE")
            .expect("review finished file path");
        let output_path =
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_OUTPUT_FILE").expect("output file path");
        let output_file = std::fs::File::create(output_path).expect("output file should open");
        // SAFETY: stdout is a valid process file descriptor in this test worker.
        let saved_stdout = unsafe { libc::dup(libc::STDOUT_FILENO) };
        assert!(saved_stdout >= 0, "stdout should be duplicated");
        // SAFETY: `output_file` remains open until stdout is restored.
        let redirected_stdout = unsafe { libc::dup2(output_file.as_raw_fd(), libc::STDOUT_FILENO) };
        assert_eq!(redirected_stdout, libc::STDOUT_FILENO);

        let mut review_child = None;
        let result = start_review_with_marker::<WatchWebReviewSchema, _, _>(
            &document_path,
            None,
            |document_path, done_fifo_path, finish_fifo_path, lock_id| {
                let mut child_command =
                    crate::infra::process::new_command(std::env::current_exe()?);
                child_command
                    .args([
                        "--exact",
                        "shared::human_in_the_loop::review_completion::tests::watch_web_review_child_worker",
                        "--ignored",
                        "--nocapture",
                    ])
                    .env("ARMYKNIFE_REVIEW_TEST_DOCUMENT", document_path)
                    .env("ARMYKNIFE_REVIEW_TEST_DONE_FIFO", done_fifo_path)
                    .env("ARMYKNIFE_REVIEW_TEST_FINISH_FIFO", finish_fifo_path)
                    .env("ARMYKNIFE_REVIEW_TEST_LOCK_ID", lock_id)
                    .env("ARMYKNIFE_REVIEW_TEST_READY_FILE", ready_file)
                    .env("ARMYKNIFE_REVIEW_TEST_RELEASE_FILE", release_file)
                    .env("ARMYKNIFE_REVIEW_TEST_FINISHED_FILE", finished_file)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                let child = crate::infra::process::spawn(child_command)?;
                review_child = Some(ChildGuard(child));
                Ok(ReviewLaunch::without_queue(None))
            },
            |_| Ok(Some(std::process::id())),
        );
        std::io::stdout()
            .flush()
            .expect("review output should flush");
        // SAFETY: `saved_stdout` is the descriptor duplicated before redirection.
        let restored_stdout = unsafe { libc::dup2(saved_stdout, libc::STDOUT_FILENO) };
        // SAFETY: the saved descriptor is no longer needed after restoration.
        let closed_stdout = unsafe { libc::close(saved_stdout) };
        assert_eq!((restored_stdout, closed_stdout), (libc::STDOUT_FILENO, 0));

        let child_status = review_child
            .as_mut()
            .expect("review child should be launched")
            .wait()
            .expect("review child should exit");
        let result = result
            .map(|review| review.map(|review| (review.document.path, review.document.frontmatter)))
            .map_err(|error| error.to_string());

        assert_eq!(
            (result, child_status.success()),
            (
                Ok(Some(
                    (document_path, WatchWebReviewSchema { submit: true },)
                )),
                true,
            ),
        );
    }

    struct FifoReaderFixture {
        _temp: TempDir,
        fifo_path: PathBuf,
        reader: std::fs::File,
    }

    #[fixture]
    fn fifo_reader() -> FifoReaderFixture {
        let temp = TempDir::new().expect("tempdir");
        let doc = temp.path().join("doc.md");
        std::fs::write(&doc, "").expect("write doc");
        let fifo_path = create_fifo_with_suffix(&doc, ".started").expect("create fifo");
        let reader = open_fifo_reader(&fifo_path).expect("open reader");
        FifoReaderFixture {
            _temp: temp,
            fifo_path,
            reader,
        }
    }

    #[rstest]
    fn wait_for_fifo_signal_with_timeout_times_out_without_writer(fifo_reader: FifoReaderFixture) {
        let start = std::time::Instant::now();
        let err = wait_for_fifo_signal_with_timeout(
            fifo_reader.reader,
            &fifo_reader.fifo_path,
            Duration::from_millis(300),
        )
        .expect_err("expected timeout");
        let elapsed = start.elapsed();

        assert!(matches!(
            err,
            HumanInTheLoopError::TerminalLaunchFailed { .. }
        ));
        assert!(
            elapsed >= Duration::from_millis(250),
            "returned too early: {elapsed:?}"
        );
    }

    #[rstest]
    fn wait_for_fifo_signal_with_timeout_returns_ok_when_signaled(fifo_reader: FifoReaderFixture) {
        // Spawn a thread that signals the FIFO after a short delay.
        let writer_path = fifo_reader.fifo_path.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            signal_fifo_with_byte(&writer_path, b'0');
        });

        let timeout = Duration::from_secs(30);
        let start = std::time::Instant::now();
        let result =
            wait_for_fifo_signal_with_timeout(fifo_reader.reader, &fifo_reader.fifo_path, timeout)
                .map_err(|error| error.to_string());

        // A wait that misses the byte still reads it, but only at the deadline.
        assert_eq!((result, start.elapsed() < timeout), (Ok(()), true));
    }

    #[rstest]
    fn create_fifo_with_suffix_appends_suffix() {
        let temp = TempDir::new().expect("tempdir");
        let doc = temp.path().join("foo.md");
        std::fs::write(&doc, "").expect("write doc");

        let fifo = create_fifo_with_suffix(&doc, ".started").expect("create fifo");
        assert_eq!(
            fifo.file_name().and_then(|s| s.to_str()),
            Some("foo.md.started")
        );

        use std::os::unix::fs::FileTypeExt;
        let metadata = std::fs::metadata(&fifo).expect("stat fifo");
        assert!(metadata.file_type().is_fifo(), "expected FIFO file type");
    }

    #[rstest]
    fn create_fifo_at_path_preserves_an_existing_regular_file() {
        let temp = TempDir::new().expect("tempdir");
        let fifo_path = temp.path().join("example-review.md.finish");
        let original_contents = "keep this file";
        std::fs::write(&fifo_path, original_contents).expect("write existing file");

        let result = create_fifo_at_path(&fifo_path);
        let existing_contents = std::fs::read_to_string(&fifo_path).expect("read existing file");
        let rejected_existing_file = matches!(
            result,
            Err(HumanInTheLoopError::Io(error))
                if error.kind() == std::io::ErrorKind::AlreadyExists
        );

        assert_eq!(
            (rejected_existing_file, existing_contents),
            (true, original_contents.to_string()),
        );
    }

    #[rstest]
    fn start_review_releases_parent_lock_after_done_fifo_signal(
        review_document: ReviewDocumentFixture,
    ) {
        let document_path = review_document.path;
        let mut lock_was_held_during_launch = false;

        let result = start_review_with_launcher::<ReviewTestSchema, _, _>(
            &document_path,
            |path, done_fifo_path, _lock_id| {
                lock_was_held_during_launch = LockGuard::is_locked(path);
                signal_fifo_with_byte(done_fifo_path, b'0');
                Ok(None)
            },
            |_| Ok(Some(std::process::id())),
        )
        .expect("start review")
        .map(|document| (document.path, document.frontmatter));

        assert_eq!(
            (
                result,
                lock_was_held_during_launch,
                LockGuard::is_locked(&document_path),
            ),
            (Some((document_path, ReviewTestSchema)), true, false,),
        );
    }

    #[rstest]
    #[case::document_stays(false)]
    #[case::action_moved_the_document(true)]
    fn start_review_returns_the_watch_web_action_result(
        review_document: ReviewDocumentFixture,
        #[case] moves_document: bool,
    ) {
        let document_path = review_document.path;
        let expected_result = ReviewDocumentActionResult::new(
            ReviewDocumentAction::CreatePr,
            true,
            "Pull request created.".to_owned(),
            document_hash(&document_path).expect("document hash should be read"),
            None,
        );

        let result = start_review_with_marker::<ReviewTestSchema, _, _>(
            &document_path,
            None,
            |path, done_fifo_path, _finish_fifo_path, _lock_id| {
                if moves_document {
                    save_action_document_snapshot(path, "draft")?;
                    std::fs::remove_file(path)?;
                }
                save_action_result(path, &expected_result)?;
                signal_fifo_with_byte(done_fifo_path, b'1');
                Ok(ReviewLaunch::without_queue(None))
            },
            |_| Ok(Some(std::process::id())),
        )
        .expect("start review")
        .map(|review| (review.action_result, review.finish_reason));

        assert_eq!(result, Some((Some(expected_result), None)),);
    }

    #[rstest]
    fn start_review_replaces_a_stale_lock_and_proceeds(review_document: ReviewDocumentFixture) {
        let document_path = review_document.path;
        let lock_path = LockGuard::lock_path(&document_path);
        std::fs::write(
            &lock_path,
            indoc! {"
                armyknife-review-lock-v1
                id=expired-session
                pid=4294967295
            "},
        )
        .expect("write stale lock");
        let mut lock_was_held_during_launch = false;

        let result = start_review_with_launcher::<ReviewTestSchema, _, _>(
            &document_path,
            |path, done_fifo_path, _lock_id| {
                lock_was_held_during_launch = LockGuard::is_locked(path);
                signal_fifo_with_byte(done_fifo_path, b'0');
                Ok(None)
            },
            |_| Ok(Some(std::process::id())),
        )
        .expect("start review")
        .map(|document| (document.path, document.frontmatter));

        assert_eq!(
            (
                result,
                lock_was_held_during_launch,
                LockGuard::is_locked(&document_path),
            ),
            (Some((document_path, ReviewTestSchema)), true, false,),
        );
    }

    #[rstest]
    fn start_review_releases_parent_lock_when_launch_fails(review_document: ReviewDocumentFixture) {
        let document_path = review_document.path;
        let result = start_review_with_launcher::<ReviewTestSchema, _, _>(
            &document_path,
            |_, _, _| Err(HumanInTheLoopError::CommandFailed("launch failed".into())),
            |_| Ok(Some(std::process::id())),
        )
        .map(|document| document.map(|document| document.path))
        .map_err(|error| error.to_string());

        assert_eq!(
            (result, LockGuard::is_locked(&document_path)),
            (Err("Command failed: launch failed".into()), false),
        );
    }

    #[rstest]
    fn start_review_does_not_remove_a_newer_review_lock(review_document: ReviewDocumentFixture) {
        let document_path = review_document.path;
        let mut lock_was_held_during_launch = false;
        let mut newer_review_lock = None;

        let result = start_review_with_launcher::<ReviewTestSchema, _, _>(
            &document_path,
            |path, done_fifo_path, lock_id| {
                lock_was_held_during_launch = LockGuard::is_locked(path);
                drop(CleanupGuard::new(path, lock_id, None).expect("register child lock"));
                newer_review_lock = Some(LockGuard::acquire(path).expect("new review lock"));
                signal_fifo_with_byte(done_fifo_path, b'0');
                Ok(None)
            },
            |_| Ok(Some(std::process::id())),
        )
        .expect("start review")
        .map(|document| (document.path, document.frontmatter));
        let lock_after_start_review = LockGuard::is_locked(&document_path);
        drop(newer_review_lock);

        assert_eq!(
            (
                result,
                lock_was_held_during_launch,
                lock_after_start_review,
                LockGuard::is_locked(&document_path),
            ),
            (Some((document_path, ReviewTestSchema)), true, true, false,),
        );
    }

    #[rstest]
    fn start_review_skips_without_removing_an_existing_lock(
        review_document: ReviewDocumentFixture,
    ) {
        let document_path = review_document.path;
        let lock_path = LockGuard::lock_path(&document_path);
        std::fs::write(&lock_path, "another review").expect("write existing lock");
        let mut launch_called = false;

        let result = start_review_with_launcher::<ReviewTestSchema, _, _>(
            &document_path,
            |_, _, _| {
                launch_called = true;
                Ok(None)
            },
            |_| Ok(Some(std::process::id())),
        )
        .expect("skip existing review")
        .map(|document| document.path);
        let lock_contents = std::fs::read_to_string(lock_path).expect("read existing lock");

        assert_eq!(
            (result, launch_called, lock_contents),
            (None, false, "another review".into())
        );
    }

    #[rstest]
    fn editor_already_open_message_names_the_lock_file(review_document: ReviewDocumentFixture) {
        let lock_path = LockGuard::lock_path(&review_document.path);

        assert_eq!(
            editor_already_open_message(&lock_path),
            format!(
                "Skipped: Editor is already open for this file (lock: {}).",
                lock_path.display()
            ),
        );
    }

    #[rstest]
    fn start_review_cleans_lock_and_review_fifos_when_review_session_disappears(
        review_document: ReviewDocumentFixture,
    ) {
        let document_path = review_document.path;
        let mut done_fifo_path = None;
        let mut finish_fifo_path = None;

        let result = start_review_with_marker::<ReviewTestSchema, _, _>(
            &document_path,
            None,
            |_, done_path, finish_path, _lock_id| {
                done_fifo_path = Some(done_path.to_path_buf());
                finish_fifo_path = Some(finish_path.to_path_buf());
                Ok(ReviewLaunch::without_queue(Some(
                    "review-session".to_string(),
                )))
            },
            |_| Ok(Some(u32::MAX)),
        )
        .map(|document| document.is_some())
        .map_err(|error| error.to_string());
        let done_fifo_path = done_fifo_path.expect("launcher receives done FIFO path");
        let finish_fifo_path = finish_fifo_path.expect("launcher receives finish FIFO path");

        assert_eq!(
            (
                result,
                LockGuard::is_locked(&document_path),
                done_fifo_path.exists(),
                finish_fifo_path.exists(),
                exit_code::REVIEW_SESSION_CLOSED,
            ),
            (
                Err("Review editor session ended before the review completed".into()),
                false,
                false,
                false,
                4,
            ),
        );
    }

    #[rstest]
    fn start_review_returns_and_cleans_up_when_review_process_is_killed(
        review_document: ReviewDocumentFixture,
    ) {
        use std::process::Stdio;

        let document_path = review_document.path;
        let cache_home = TempDir::new().expect("cache home should be created");
        let session_id = "review-parent-session";
        let ready_file = document_path.with_extension("review-child-ready");
        let worker_done_file = document_path.with_extension("review-parent-worker-done");
        let mut command = crate::infra::process::new_command(
            std::env::current_exe().expect("current test executable should be found"),
        );
        command
            .args([
                "--exact",
                "shared::human_in_the_loop::tests::killed_review_parent_worker",
                "--ignored",
                "--nocapture",
            ])
            .env("ARMYKNIFE_REVIEW_TEST_DOCUMENT", &document_path)
            .env("ARMYKNIFE_REVIEW_TEST_READY_FILE", &ready_file)
            .env(
                "ARMYKNIFE_REVIEW_TEST_PARENT_WORKER_DONE_FILE",
                &worker_done_file,
            )
            .env("XDG_CACHE_HOME", cache_home.path())
            .env("ARMYKNIFE_SESSION_ID", session_id)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let status = crate::infra::process::spawn(command)
            .expect("review parent worker should spawn")
            .wait()
            .expect("review parent worker should exit");

        assert_eq!((status.success(), worker_done_file.exists()), (true, true));
    }

    #[test]
    #[ignore = "spawned by the killed review process integration test"]
    fn killed_review_parent_worker() {
        use std::os::unix::process::ExitStatusExt;
        use std::process::Stdio;

        let _deadline = TestWorkerDeadline::new(Duration::from_secs(30));
        let document_path = PathBuf::from(
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_DOCUMENT").expect("document path"),
        );
        let ready_file = PathBuf::from(
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_READY_FILE").expect("ready file path"),
        );
        let worker_done_file = PathBuf::from(
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_PARENT_WORKER_DONE_FILE")
                .expect("worker completion file path"),
        );
        let session_id = std::env::var("ARMYKNIFE_SESSION_ID").expect("session ID");
        let sessions_dir = crate::commands::agent::store::sessions_dir()
            .expect("session directory should resolve");
        let session: crate::commands::agent::types::Session =
            serde_json::from_value(serde_json::json!({
                "session_id": session_id.clone(),
                "cwd": "/tmp/example",
                "transcript_path": null,
                "tmux_info": null,
                "status": "stopped",
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-01T00:00:00Z",
                "last_message": null,
            }))
            .expect("session fixture should deserialize");
        crate::commands::agent::store::save_session_to(&sessions_dir, &session)
            .expect("session fixture should save");
        let mut child_reaper = None;
        let mut launched_at = None;

        let result = start_review_with_marker::<ReviewTestSchema, _, _>(
            &document_path,
            None,
            |document_path, _done_fifo_path, _finish_fifo_path, lock_id| {
                let mut command = crate::infra::process::new_command(std::env::current_exe()?);
                command
                    .args([
                        "--exact",
                        "shared::human_in_the_loop::tests::killed_review_child_worker",
                        "--ignored",
                        "--nocapture",
                    ])
                    .env("ARMYKNIFE_REVIEW_TEST_DOCUMENT", document_path)
                    .env("ARMYKNIFE_REVIEW_TEST_LOCK_ID", lock_id)
                    .env("ARMYKNIFE_REVIEW_TEST_READY_FILE", &ready_file)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                let mut child = crate::infra::process::spawn(command)?;

                let started_at = std::time::Instant::now();
                while !ready_file.exists() && started_at.elapsed() < Duration::from_secs(5) {
                    std::thread::sleep(Duration::from_millis(10));
                }
                if !ready_file.exists() {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(HumanInTheLoopError::CommandFailed(
                        "review child did not register its lock PID".into(),
                    ));
                }

                let child_session_id = session_id.clone();
                let child_sessions_dir = sessions_dir.clone();
                child_reaper = Some(std::thread::spawn(move || {
                    let started_at = std::time::Instant::now();
                    let pending_review_was_recorded = loop {
                        let session = crate::commands::agent::store::load_session_from(
                            &child_sessions_dir,
                            &child_session_id,
                        )
                        .ok()
                        .flatten();
                        if session
                            .is_some_and(|session| !session.pending_human_review_ids.is_empty())
                        {
                            break true;
                        }
                        if started_at.elapsed() >= Duration::from_secs(5) {
                            break false;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    };
                    let child_kill_succeeded = child.kill().is_ok();
                    let status = child.wait().expect("review child should exit");
                    (pending_review_was_recorded, child_kill_succeeded, status)
                }));
                launched_at = Some(std::time::Instant::now());
                Ok(ReviewLaunch::without_queue(None))
            },
            |_| Ok(None),
        )
        .map(|review| review.is_some())
        .map_err(|error| error.to_string());
        let (pending_review_was_recorded, child_kill_succeeded, child_status) = child_reaper
            .expect("review child should be launched")
            .join()
            .expect("review child reaper should finish");
        let session_after_review =
            crate::commands::agent::store::load_session_from(&sessions_dir, &session_id)
                .expect("session should load after review")
                .expect("session should exist after review");
        let done_fifo_path = path_with_suffix(&document_path, ".done");
        let finish_fifo_path = finish_request_fifo_path(&document_path);
        let finish_ack_fifo_path = finish_ack_fifo_path(&document_path);

        assert_eq!(
            (
                result,
                child_status.signal(),
                child_kill_succeeded,
                pending_review_was_recorded,
                session_after_review.pending_human_review_ids.is_empty(),
                launched_at.is_some_and(|started_at| started_at.elapsed() < Duration::from_secs(8)),
                LockGuard::is_locked(&document_path),
                done_fifo_path.exists(),
                finish_fifo_path.exists(),
                finish_ack_fifo_path.exists(),
                exit_code::REVIEW_SESSION_CLOSED,
            ),
            (
                Err("Review editor session ended before the review completed".into()),
                Some(libc::SIGKILL),
                true,
                true,
                true,
                true,
                false,
                false,
                false,
                false,
                4,
            ),
        );
        std::fs::write(worker_done_file, "done").expect("worker completion marker should write");
    }

    #[rstest]
    fn start_review_keeps_no_editor_address_across_reviews(review_document: ReviewDocumentFixture) {
        let document_path = review_document.path;
        let address_path = editor_address_path(&document_path);
        std::fs::write(&address_path, "previous review").expect("write stale address");
        let mut stale_address_was_present = None;

        start_review_with_launcher::<ReviewTestSchema, _, _>(
            &document_path,
            |_, done_fifo_path, _lock_id| {
                stale_address_was_present = Some(address_path.exists());
                std::fs::write(&address_path, "this review")?;
                signal_fifo_with_byte(done_fifo_path, b'0');
                Ok(None)
            },
            |_| Ok(Some(std::process::id())),
        )
        .expect("start review");

        assert_eq!(
            (stale_address_was_present, address_path.exists()),
            (Some(false), false)
        );
    }

    // The exact diff format is covered by `shared::diff` tests; here we only
    // verify the unique behavior layered on top: emit "(no edits)" for
    // identical content, otherwise delegate to the underlying diff writer.

    #[rstest]
    #[case::identical_content("same\n", "same\n")]
    #[case::both_empty("", "")]
    fn write_edit_diff_emits_no_edits_marker_when_unchanged(#[case] pre: &str, #[case] post: &str) {
        let mut buf = Vec::new();
        write_edit_diff(&mut buf, pre, post, false).expect("write");
        assert_eq!(String::from_utf8(buf).expect("utf8"), "(no edits)\n");
    }

    #[rstest]
    fn write_edit_diff_emits_hunk_when_changed() {
        let mut buf = Vec::new();
        write_edit_diff(&mut buf, "old\n", "new\n", false).expect("write");
        assert_eq!(
            String::from_utf8(buf).expect("utf8"),
            indoc::indoc! {"
                @@ -1 +1 @@
                -old
                +new
            "}
        );
    }
}
