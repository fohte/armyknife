use std::path::Path;

use crate::shared::config::EditorConfig;

use super::editor::{ReviewEditorOutcome, run_editor_for_review};
use super::review_finish::{
    ReviewDocumentOperationLock, ReviewFinishAcknowledgement, ReviewFinishReason,
    finish_ack_fifo_path, open_fifo_reader, remove_fifo_if_present, try_read_fifo_byte,
};
use super::{
    CleanupGuard, Document, DocumentSchema, FifoSignalGuard, Result, ReviewHandler, run_editor,
    try_signal_fifo_with_byte,
};

pub(crate) trait ReviewEditorRunner {
    fn run(
        &self,
        document_path: &Path,
        window_title: Option<&str>,
        finish_fifo_path: Option<&Path>,
    ) -> Result<ReviewEditorOutcome>;
}

impl ReviewEditorRunner for EditorConfig {
    fn run(
        &self,
        document_path: &Path,
        window_title: Option<&str>,
        finish_fifo_path: Option<&Path>,
    ) -> Result<ReviewEditorOutcome> {
        match finish_fifo_path {
            Some(finish_fifo_path) => run_editor_for_review(
                &self.editor_command,
                document_path,
                window_title,
                finish_fifo_path,
            ),
            None => run_editor(&self.editor_command, document_path, window_title)
                .map(ReviewEditorOutcome::Exited)
                .map_err(Into::into),
        }
    }
}

/// Run the editor and invoke the review handler after editing has finished.
///
/// The caller creates a `FifoSignalGuard` before calling this function so the
/// parent receives completion even if initialization fails.
pub(crate) fn complete_review<S, H, E>(
    document_path: &Path,
    window_title: Option<&str>,
    handler: &H,
    editor_runner: &E,
    finish_fifo_path: Option<&Path>,
    _cleanup_guard: &CleanupGuard,
    mut done_fifo_guard: Option<&mut FifoSignalGuard>,
) -> Result<()>
where
    S: DocumentSchema,
    H: ReviewHandler<S>,
    E: ReviewEditorRunner,
{
    let editor_outcome = editor_runner.run(document_path, window_title, finish_fifo_path)?;
    let finish_signal = match finish_fifo_path {
        Some(path) => finalize_finish_request(document_path, path, &editor_outcome)?,
        None => match &editor_outcome {
            ReviewEditorOutcome::FinishRequested(signal) => Some(*signal),
            ReviewEditorOutcome::Exited(_) => None,
        },
    };
    let editor_succeeded = match editor_outcome {
        ReviewEditorOutcome::Exited(status) => status.success(),
        ReviewEditorOutcome::FinishRequested(_) => true,
    };

    if !editor_succeeded && finish_signal.is_none() {
        eprintln!("Editor exited with non-zero status");
        return Ok(());
    }

    let handler_result =
        Document::<S>::from_path(document_path.to_path_buf()).and_then(|document| {
            match finish_signal.and_then(ReviewFinishReason::from_completion_signal) {
                Some(reason) => handler.on_review_finished(&document, reason),
                None if finish_signal.is_some() => handler.on_watch_web_review_complete(&document),
                None => handler.on_review_complete(&document),
            }
        });
    if finish_signal.is_some() {
        let acknowledgement = if handler_result.is_ok() {
            ReviewFinishAcknowledgement::Completed
        } else {
            ReviewFinishAcknowledgement::HandlerRejected
        };
        if let Err(error) = try_signal_fifo_with_byte(
            &finish_ack_fifo_path(document_path),
            acknowledgement.signal_byte(),
        ) {
            tracing::warn!(%error, "failed to acknowledge review finish result");
        }
    }
    if handler_result.is_ok()
        && let (Some(signal), Some(done_fifo_guard)) = (finish_signal, done_fifo_guard.as_mut())
    {
        done_fifo_guard.set_signal(signal);
    }
    handler_result?;
    Ok(())
}

fn finalize_finish_request(
    document_path: &Path,
    finish_fifo_path: &Path,
    editor_outcome: &ReviewEditorOutcome,
) -> Result<Option<u8>> {
    let _operation_lock = ReviewDocumentOperationLock::acquire(document_path)?;
    let request_signal = if let ReviewEditorOutcome::FinishRequested(signal) = editor_outcome {
        Some(*signal)
    } else {
        let mut finish_reader = open_fifo_reader(finish_fifo_path)?;
        try_read_fifo_byte(&mut finish_reader)?
    };

    remove_fifo_if_present(finish_fifo_path)?;
    Ok(request_signal)
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::path::{Path, PathBuf};
    use std::process::ExitStatus;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use indoc::indoc;
    use rstest::{fixture, rstest};
    use serde::{Deserialize, Serialize};
    use tempfile::TempDir;

    use super::*;
    use crate::shared::human_in_the_loop::editor::{self, ReviewEditorChild};
    use crate::shared::human_in_the_loop::{LockGuard, create_fifo_at_path, signal_fifo_with_byte};

    #[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
    struct WatchWebReviewSchema {
        submit: bool,
    }

    impl DocumentSchema for WatchWebReviewSchema {
        fn is_approved(&self) -> bool {
            self.submit
        }
    }

    struct WatchWebReviewHandler;

    impl ReviewHandler<WatchWebReviewSchema> for WatchWebReviewHandler {
        fn build_complete_args(
            &self,
            _document_path: &Path,
            _tmux_target: Option<&str>,
            _window_title: &str,
        ) -> Vec<std::ffi::OsString> {
            Vec::new()
        }
    }

    struct WaitingReviewEditorRunner {
        ready_file: PathBuf,
    }

    struct WaitingReviewEditor {
        started_at: Instant,
    }

    impl ReviewEditorChild for WaitingReviewEditor {
        fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
            if self.started_at.elapsed() >= Duration::from_secs(10) {
                use std::os::unix::process::ExitStatusExt;
                Ok(Some(ExitStatus::from_raw(1 << 8)))
            } else {
                Ok(None)
            }
        }

        fn terminate_and_wait(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    struct TimedFakeReviewEditor {
        started_at: Instant,
        timeout: Duration,
        termination_count: Arc<AtomicUsize>,
    }

    impl ReviewEditorChild for TimedFakeReviewEditor {
        fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
            if self.started_at.elapsed() >= self.timeout {
                use std::os::unix::process::ExitStatusExt;
                Ok(Some(ExitStatus::from_raw(1 << 8)))
            } else {
                Ok(None)
            }
        }

        fn terminate_and_wait(&mut self) -> std::io::Result<()> {
            self.termination_count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    impl ReviewEditorRunner for WaitingReviewEditorRunner {
        fn run(
            &self,
            document_path: &Path,
            _window_title: Option<&str>,
            finish_fifo_path: Option<&Path>,
        ) -> Result<ReviewEditorOutcome> {
            let finish_fifo_path = finish_fifo_path.ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "finish FIFO should be passed to the editor runner",
                )
            })?;
            let mut finish_reader = open_fifo_reader(finish_fifo_path)?;
            std::fs::write(&self.ready_file, "ready")?;
            editor::wait_for_editor_or_finish_request(
                &mut WaitingReviewEditor {
                    started_at: Instant::now(),
                },
                &mut finish_reader,
                document_path,
            )
        }
    }

    #[test]
    #[ignore = "spawned by the watch-web review action integration test"]
    fn watch_web_review_child_worker() {
        use crate::shared::human_in_the_loop::FifoSignalGuard;

        let _deadline = super::super::TestWorkerDeadline::new(Duration::from_secs(30));

        let document_path = PathBuf::from(
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_DOCUMENT").expect("document path"),
        );
        let done_fifo_path = PathBuf::from(
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_DONE_FIFO").expect("done FIFO path"),
        );
        let finish_fifo_path = PathBuf::from(
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_FINISH_FIFO").expect("finish FIFO path"),
        );
        let lock_id = std::env::var("ARMYKNIFE_REVIEW_TEST_LOCK_ID").expect("lock ID");
        let ready_file = PathBuf::from(
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_READY_FILE").expect("ready file path"),
        );
        let release_file = PathBuf::from(
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_RELEASE_FILE").expect("release file path"),
        );
        let review_finished_file = PathBuf::from(
            std::env::var_os("ARMYKNIFE_REVIEW_TEST_FINISHED_FILE")
                .expect("review finished file path"),
        );

        let mut done_signal = FifoSignalGuard::new(&done_fifo_path);
        let cleanup_guard = CleanupGuard::new(&document_path, &lock_id, None)
            .expect("review child should register its lock holder");
        let editor_runner = WaitingReviewEditorRunner { ready_file };
        complete_review::<WatchWebReviewSchema, _, _>(
            &document_path,
            None,
            &WatchWebReviewHandler,
            &editor_runner,
            Some(&finish_fifo_path),
            &cleanup_guard,
            Some(&mut done_signal),
        )
        .expect("review completion should succeed");

        std::fs::write(&review_finished_file, "finished")
            .expect("review completion marker should be written");
        drop(done_signal);
        let started_at = Instant::now();
        while !release_file.exists() && started_at.elapsed() < Duration::from_secs(15) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let release_received = release_file.exists();
        drop(cleanup_guard);
        assert!(release_received);
    }

    #[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
    struct FinishTestSchema {
        approved: bool,
    }

    impl DocumentSchema for FinishTestSchema {
        fn is_approved(&self) -> bool {
            self.approved
        }
    }

    type FinishedReviewObservation = (PathBuf, ReviewFinishReason, bool, String);

    struct FinishTestHandler {
        completed_documents: Arc<std::sync::Mutex<Vec<(PathBuf, bool, String)>>>,
        watch_web_documents: Arc<std::sync::Mutex<Vec<(PathBuf, bool, String)>>>,
        finished_documents: Arc<std::sync::Mutex<Vec<FinishedReviewObservation>>>,
        fail_watch_web: bool,
    }

    impl ReviewHandler<FinishTestSchema> for FinishTestHandler {
        fn build_complete_args(
            &self,
            _document_path: &Path,
            _tmux_target: Option<&str>,
            _window_title: &str,
        ) -> Vec<std::ffi::OsString> {
            Vec::new()
        }

        fn on_review_complete(&self, document: &Document<FinishTestSchema>) -> Result<()> {
            self.completed_documents
                .lock()
                .expect("editor completion observations should be writable")
                .push((
                    document.path.clone(),
                    document.frontmatter.approved,
                    std::fs::read_to_string(&document.path)?,
                ));
            Ok(())
        }

        fn on_review_finished(
            &self,
            document: &Document<FinishTestSchema>,
            reason: ReviewFinishReason,
        ) -> Result<()> {
            self.finished_documents
                .lock()
                .expect("finished document observations should be writable")
                .push((
                    document.path.clone(),
                    reason,
                    document.frontmatter.approved,
                    std::fs::read_to_string(&document.path)?,
                ));
            Ok(())
        }

        fn on_watch_web_review_complete(
            &self,
            document: &Document<FinishTestSchema>,
        ) -> Result<()> {
            self.watch_web_documents
                .lock()
                .expect("watch-web completion observations should be writable")
                .push((
                    document.path.clone(),
                    document.frontmatter.approved,
                    std::fs::read_to_string(&document.path)?,
                ));
            if self.fail_watch_web {
                Err(std::io::Error::other("watch-web action failed").into())
            } else {
                Ok(())
            }
        }
    }

    struct FakeReviewEditor {
        termination_count: Arc<AtomicUsize>,
    }

    impl ReviewEditorChild for FakeReviewEditor {
        fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
            Ok(None)
        }

        fn terminate_and_wait(&mut self) -> std::io::Result<()> {
            self.termination_count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    struct FakeReviewEditorRunner {
        termination_count: Arc<AtomicUsize>,
        saved_document: String,
        finish_signal: u8,
    }

    struct ExitedReviewEditorRunner {
        saved_document: String,
        raw_status: i32,
    }

    impl ReviewEditorRunner for ExitedReviewEditorRunner {
        fn run(
            &self,
            document_path: &Path,
            _window_title: Option<&str>,
            _finish_fifo_path: Option<&Path>,
        ) -> Result<ReviewEditorOutcome> {
            std::fs::write(document_path, &self.saved_document)?;
            use std::os::unix::process::ExitStatusExt;
            Ok(ReviewEditorOutcome::Exited(
                std::process::ExitStatus::from_raw(self.raw_status),
            ))
        }
    }

    impl ReviewEditorRunner for FakeReviewEditorRunner {
        fn run(
            &self,
            document_path: &Path,
            _window_title: Option<&str>,
            finish_fifo_path: Option<&Path>,
        ) -> Result<ReviewEditorOutcome> {
            let finish_fifo_path = finish_fifo_path.ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "finish FIFO should be passed to the editor runner",
                )
            })?;
            let mut finish_reader = open_fifo_reader(finish_fifo_path)?;
            let mut child = FakeReviewEditor {
                termination_count: self.termination_count.clone(),
            };
            std::fs::write(document_path, &self.saved_document)?;
            signal_fifo_with_byte(finish_fifo_path, self.finish_signal);
            editor::wait_for_editor_or_finish_request(&mut child, &mut finish_reader, document_path)
        }
    }

    struct UnsavedStateReviewEditorRunner {
        ready_sender: std::sync::mpsc::SyncSender<()>,
        unsaved_input: Arc<std::sync::atomic::AtomicBool>,
        termination_count: Arc<AtomicUsize>,
    }

    impl ReviewEditorRunner for UnsavedStateReviewEditorRunner {
        fn run(
            &self,
            document_path: &Path,
            _window_title: Option<&str>,
            finish_fifo_path: Option<&Path>,
        ) -> Result<ReviewEditorOutcome> {
            let finish_fifo_path = finish_fifo_path.ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "finish FIFO should be passed to the editor runner",
                )
            })?;
            let mut finish_reader = open_fifo_reader(finish_fifo_path)?;
            self.ready_sender
                .send(())
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            let mut child = TimedFakeReviewEditor {
                started_at: Instant::now(),
                timeout: Duration::from_secs(10),
                termination_count: self.termination_count.clone(),
            };
            editor::wait_for_editor_or_finish_request_with(
                &mut child,
                &mut finish_reader,
                document_path,
                |_| self.unsaved_input.load(Ordering::SeqCst),
            )
        }
    }

    struct ReviewDocumentFixture {
        _temp_dir: TempDir,
        path: PathBuf,
    }

    #[fixture]
    fn review_document() -> ReviewDocumentFixture {
        let temp_dir = TempDir::new().expect("review directory should be created");
        let path = temp_dir.path().join("example-review.md");
        std::fs::write(&path, "Original draft.").expect("document should be written");
        ReviewDocumentFixture {
            _temp_dir: temp_dir,
            path,
        }
    }

    #[rstest]
    #[case::watch_web_finish(b'0', false, None, b'0', b'0', None)]
    #[case::watch_web_action_finish(b'1', false, None, b'0', b'1', None)]
    #[case::replies_pushed(b'p', false, None, b'0', b'p', Some(ReviewFinishReason::RepliesPushed))]
    #[case::reply_threads_resolved(
        b't',
        false,
        None,
        b'0',
        b't',
        Some(ReviewFinishReason::ReplyThreadsResolved)
    )]
    #[case::pull_request_closed(
        b'c',
        false,
        None,
        b'0',
        b'c',
        Some(ReviewFinishReason::PullRequestClosed)
    )]
    #[case::pull_request_merged(
        b'm',
        false,
        None,
        b'0',
        b'm',
        Some(ReviewFinishReason::PullRequestMerged)
    )]
    #[case::failed_watch_web_action(
        b'1',
        true,
        Some("IO error: watch-web action failed"),
        b'1',
        b'0',
        None
    )]
    fn finish_request_stops_editor_and_dispatches_completion_handler(
        #[case] finish_signal: u8,
        #[case] fail_watch_web: bool,
        #[case] expected_error: Option<&str>,
        #[case] expected_ack_signal: u8,
        #[case] expected_done_signal: u8,
        #[case] expected_finish_reason: Option<ReviewFinishReason>,
        review_document: ReviewDocumentFixture,
    ) {
        let document_path = review_document.path;
        let saved_document = indoc! {"
            ---
            approved: true
            ---
            Saved from the review panel.
        "};
        let lock = LockGuard::acquire(&document_path).expect("review lock should be acquired");
        let cleanup_guard = CleanupGuard::new(&document_path, lock.lock_id(), None)
            .expect("review process should be registered");
        let finish_fifo_path = super::super::finish_request_fifo_path(&document_path);
        create_fifo_at_path(&finish_fifo_path).expect("finish FIFO should be created");
        let done_fifo_path = document_path.with_extension("done");
        create_fifo_at_path(&done_fifo_path).expect("done FIFO should be created");
        let mut done_reader = open_fifo_reader(&done_fifo_path).expect("done reader should open");
        let mut done_signal = FifoSignalGuard::new(&done_fifo_path);
        create_fifo_at_path(&finish_ack_fifo_path(&document_path))
            .expect("acknowledgement FIFO should be created");
        let mut ack_reader = open_fifo_reader(&finish_ack_fifo_path(&document_path))
            .expect("acknowledgement reader should be opened");
        let termination_count = Arc::new(AtomicUsize::new(0));
        let runner = FakeReviewEditorRunner {
            termination_count: termination_count.clone(),
            saved_document: saved_document.to_string(),
            finish_signal,
        };
        let completed_documents = Arc::new(std::sync::Mutex::new(Vec::new()));
        let watch_web_documents = Arc::new(std::sync::Mutex::new(Vec::new()));
        let finished_documents = Arc::new(std::sync::Mutex::new(Vec::new()));
        let handler = FinishTestHandler {
            completed_documents: completed_documents.clone(),
            watch_web_documents: watch_web_documents.clone(),
            finished_documents: finished_documents.clone(),
            fail_watch_web,
        };

        let result = complete_review::<FinishTestSchema, _, _>(
            &document_path,
            None,
            &handler,
            &runner,
            Some(&finish_fifo_path),
            &cleanup_guard,
            Some(&mut done_signal),
        )
        .map_err(|error| error.to_string());
        drop(done_signal);
        let mut ack_signal = [0_u8; 1];
        let ack_bytes_read = ack_reader
            .read(&mut ack_signal)
            .expect("review process should acknowledge the request");
        let mut done_signal_byte = [0_u8; 1];
        let done_bytes_read = done_reader
            .read(&mut done_signal_byte)
            .expect("review process should signal completion");
        let completed_documents = completed_documents
            .lock()
            .expect("completed document observations should be readable")
            .clone();
        let watch_web_documents = watch_web_documents
            .lock()
            .expect("watch-web document observations should be readable")
            .clone();
        let finished_documents = finished_documents
            .lock()
            .expect("finished document observations should be readable")
            .clone();

        let expected_watch_web_documents = if expected_finish_reason.is_none() {
            vec![(document_path.clone(), true, saved_document.to_string())]
        } else {
            Vec::new()
        };
        let expected_finished_documents = expected_finish_reason
            .map(|reason| vec![(document_path, reason, true, saved_document.to_string())])
            .unwrap_or_default();
        let expected_result = expected_error.map_or(Ok(()), |error| Err(error.to_owned()));

        assert_eq!(
            (
                result,
                termination_count.load(Ordering::SeqCst),
                completed_documents,
                watch_web_documents,
                finished_documents,
                ack_bytes_read,
                ack_signal,
                done_bytes_read,
                done_signal_byte,
            ),
            (
                expected_result,
                1,
                Vec::new(),
                expected_watch_web_documents,
                expected_finished_documents,
                1,
                [expected_ack_signal],
                1,
                [expected_done_signal],
            ),
        );
    }

    #[test]
    fn rejected_finish_keeps_review_open_without_calling_completion_handler() {
        let directory = tempfile::tempdir().expect("review directory should be created");
        let document_path = directory.path().join("review.md");
        std::fs::write(
            &document_path,
            indoc! {"
                ---
                approved: false
                ---
                Keep this draft.
            "},
        )
        .expect("review document should be written");
        let review_lock =
            LockGuard::acquire(&document_path).expect("review lock should be acquired");
        let cleanup_guard = CleanupGuard::new(&document_path, review_lock.lock_id(), None)
            .expect("review process should be registered");
        let finish_fifo_path = super::super::finish_request_fifo_path(&document_path);
        let finish_ack_fifo_path = super::super::finish_ack_fifo_path(&document_path);
        create_fifo_at_path(&finish_fifo_path).expect("finish FIFO should be created");
        create_fifo_at_path(&finish_ack_fifo_path).expect("acknowledgement FIFO should be created");
        let (ready_sender, ready_receiver) = std::sync::mpsc::sync_channel(1);
        let unsaved_input = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let termination_count = Arc::new(AtomicUsize::new(0));
        let completed_documents = Arc::new(std::sync::Mutex::new(Vec::new()));
        let watch_web_documents = Arc::new(std::sync::Mutex::new(Vec::new()));
        let finished_documents = Arc::new(std::sync::Mutex::new(Vec::new()));
        let handler = FinishTestHandler {
            completed_documents,
            watch_web_documents: watch_web_documents.clone(),
            finished_documents: finished_documents.clone(),
            fail_watch_web: false,
        };
        let request_actor = {
            let finish_fifo_path = finish_fifo_path.clone();
            let finish_ack_fifo_path = finish_ack_fifo_path.clone();
            let unsaved_input = unsaved_input.clone();
            let completed_documents = handler.completed_documents.clone();
            let watch_web_documents = watch_web_documents.clone();
            let finished_documents = finished_documents.clone();
            std::thread::spawn(move || -> std::io::Result<(u8, usize, u8)> {
                let mut ack_reader = open_fifo_reader(&finish_ack_fifo_path)
                    .map_err(|error| std::io::Error::other(error.to_string()))?;
                ready_receiver
                    .recv_timeout(Duration::from_secs(2))
                    .map_err(|error| std::io::Error::other(error.to_string()))?;
                signal_fifo_with_byte(&finish_fifo_path, b'0');
                let rejected = super::super::review_finish::wait_for_finish_ack(
                    &mut ack_reader,
                    Duration::from_secs(2),
                )?;
                let completed_while_unsaved = completed_documents
                    .lock()
                    .map_err(|error| std::io::Error::other(error.to_string()))?
                    .len()
                    + watch_web_documents
                        .lock()
                        .map_err(|error| std::io::Error::other(error.to_string()))?
                        .len()
                    + finished_documents
                        .lock()
                        .map_err(|error| std::io::Error::other(error.to_string()))?
                        .len();
                unsaved_input.store(false, Ordering::SeqCst);
                signal_fifo_with_byte(&finish_fifo_path, b'0');
                let accepted = super::super::review_finish::wait_for_finish_ack(
                    &mut ack_reader,
                    Duration::from_secs(2),
                )?;
                Ok((rejected, completed_while_unsaved, accepted))
            })
        };
        let runner = UnsavedStateReviewEditorRunner {
            ready_sender,
            unsaved_input,
            termination_count: termination_count.clone(),
        };

        let result = complete_review::<FinishTestSchema, _, _>(
            &document_path,
            None,
            &handler,
            &runner,
            Some(&finish_fifo_path),
            &cleanup_guard,
            None,
        )
        .map_err(|error| error.to_string());
        let acknowledgements = request_actor
            .join()
            .expect("finish request actor should not panic")
            .expect("finish requests should be acknowledged");
        let finished_documents = finished_documents
            .lock()
            .expect("finished review observations should be readable")
            .clone();
        let completed_documents = handler
            .completed_documents
            .lock()
            .expect("completion observations should be readable")
            .clone();
        let watch_web_documents = watch_web_documents
            .lock()
            .expect("watch-web completion observations should be readable")
            .clone();

        assert_eq!(
            (
                result,
                acknowledgements,
                termination_count.load(Ordering::SeqCst),
                completed_documents.len(),
                watch_web_documents.len(),
                finished_documents.len(),
            ),
            (Ok(()), (b'2', 0, b'0'), 1, 0, 1, 0),
        );
    }

    #[rstest]
    #[case::successful_exit(0, true)]
    #[case::signal_exit(libc::SIGTERM, false)]
    fn editor_exit_status_controls_handler_and_signals_done_fifo(
        #[case] raw_status: i32,
        #[case] should_call_handler: bool,
        review_document: ReviewDocumentFixture,
    ) {
        let document_path = review_document.path;
        let saved_document = indoc! {"
            ---
            approved: true
            ---
            Saved in the editor.
        "};
        let lock = LockGuard::acquire(&document_path).expect("review lock should be acquired");
        let cleanup_guard = CleanupGuard::new(&document_path, lock.lock_id(), None)
            .expect("review process should be registered");
        let runner = ExitedReviewEditorRunner {
            saved_document: saved_document.to_string(),
            raw_status,
        };
        let finish_fifo_path = super::super::finish_request_fifo_path(&document_path);
        create_fifo_at_path(&finish_fifo_path).expect("finish FIFO should be created");
        let done_fifo_path = document_path.with_extension("done");
        create_fifo_at_path(&done_fifo_path).expect("done FIFO should be created");
        let mut done_reader = open_fifo_reader(&done_fifo_path).expect("done reader should open");
        let mut done_signal = FifoSignalGuard::new(&done_fifo_path);
        let completed_documents = Arc::new(std::sync::Mutex::new(Vec::new()));
        let watch_web_documents = Arc::new(std::sync::Mutex::new(Vec::new()));
        let finished_documents = Arc::new(std::sync::Mutex::new(Vec::new()));
        let handler = FinishTestHandler {
            completed_documents: completed_documents.clone(),
            watch_web_documents: watch_web_documents.clone(),
            finished_documents: finished_documents.clone(),
            fail_watch_web: false,
        };

        let result = complete_review::<FinishTestSchema, _, _>(
            &document_path,
            None,
            &handler,
            &runner,
            Some(&finish_fifo_path),
            &cleanup_guard,
            Some(&mut done_signal),
        )
        .map_err(|error| error.to_string());
        drop(done_signal);
        let mut done_signal_byte = [0_u8; 1];
        let done_bytes_read = done_reader
            .read(&mut done_signal_byte)
            .expect("review process should signal completion");
        let completed_documents = completed_documents
            .lock()
            .expect("editor completion observations should be readable")
            .clone();
        let watch_web_documents = watch_web_documents
            .lock()
            .expect("watch-web completion observations should be readable")
            .clone();
        let finished_documents = finished_documents
            .lock()
            .expect("finished document observations should be readable")
            .clone();
        let expected_completed_documents = if should_call_handler {
            vec![(document_path, true, saved_document.to_string())]
        } else {
            Vec::new()
        };

        assert_eq!(
            (
                result,
                completed_documents,
                watch_web_documents,
                finished_documents,
                done_bytes_read,
                done_signal_byte,
                finish_fifo_path.exists(),
            ),
            (
                Ok(()),
                expected_completed_documents,
                Vec::new(),
                Vec::new(),
                1,
                *b"0",
                false,
            ),
        );
    }
}
