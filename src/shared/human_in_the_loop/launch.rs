use std::path::Path;

use crate::shared::config::EditorConfig;

use super::{
    FifoCleanupGuard, HumanInTheLoopError, LaunchOptions, Result, ReviewHandler,
    TERMINAL_STARTUP_TIMEOUT, create_fifo_with_suffix, open_fifo_reader,
    wait_for_fifo_signal_with_timeout,
};

pub(super) struct ReviewContext<'a> {
    pub(super) lock_id: &'a str,
    pub(super) done_fifo_path: &'a Path,
    pub(super) finish_fifo_path: &'a Path,
    pub(super) window_title: &'a str,
}

/// Returns the shpool session running the editor when launched in tmux. The
/// caller watches it to notice the editor ending without a completion signal,
/// and holds the queue entry until the review ends.
pub(super) fn launch_review<S, H>(
    tmux_pane_id: Option<&str>,
    document_path: &Path,
    context: &ReviewContext<'_>,
    handler: &H,
    editor_config: &EditorConfig,
) -> Result<(Option<String>, Option<super::queue_entry::QueueEntry>)>
where
    S: super::DocumentSchema,
    H: ReviewHandler<S>,
{
    let exe_path = std::env::current_exe()?;
    let review_args = build_review_args(
        handler.build_complete_args(document_path, tmux_pane_id, context.window_title),
        context,
    );

    let mut queue_entry = None;
    if let Some(parent_pane_id) = tmux_pane_id {
        let shpool_session = crate::infra::tmux::new_editor_session_name(parent_pane_id);
        super::tmux::open_review_pane(
            parent_pane_id,
            context.window_title,
            &shpool_session,
            exe_path.as_os_str(),
            &review_args,
            context.done_fifo_path,
            &mut queue_entry,
        )?;
        return Ok((Some(shpool_session), queue_entry));
    }

    launch_in_terminal(
        &exe_path,
        &review_args,
        document_path,
        context.window_title,
        editor_config,
    )?;
    Ok((None, None))
}

fn build_review_args(
    mut args: Vec<std::ffi::OsString>,
    context: &ReviewContext<'_>,
) -> Vec<std::ffi::OsString> {
    args.extend([
        "--done-fifo".into(),
        context.done_fifo_path.as_os_str().to_os_string(),
        "--finish-fifo".into(),
        context.finish_fifo_path.as_os_str().to_os_string(),
        "--review-lock-id".into(),
        context.lock_id.into(),
    ]);
    args
}

fn launch_in_terminal(
    exe_path: &Path,
    review_args: &[std::ffi::OsString],
    document_path: &Path,
    window_title: &str,
    editor_config: &EditorConfig,
) -> Result<()> {
    // The wrapper shell signals startup after the terminal is ready to run the
    // review command, so a failed GUI launch does not leave the parent waiting.
    let started_fifo_path = create_fifo_with_suffix(document_path, ".started")?;
    let mut started_fifo_cleanup = FifoCleanupGuard::new(&started_fifo_path);
    let started_fifo_reader = open_fifo_reader(&started_fifo_path)?;

    let options = LaunchOptions {
        window_title: window_title.to_string(),
        ..Default::default()
    };
    let outcome = super::launch_terminal(
        &editor_config.terminal,
        &options,
        exe_path,
        review_args,
        Some(&started_fifo_path),
    )?;

    if !outcome.status.success() {
        return Err(HumanInTheLoopError::CommandFailed(format!(
            "Terminal exited with status: {}",
            outcome.status
        )));
    }

    if outcome.signals_started {
        wait_for_fifo_signal_with_timeout(
            started_fifo_reader,
            &started_fifo_path,
            TERMINAL_STARTUP_TIMEOUT,
        )?;
    } else {
        drop(started_fifo_reader);
    }

    started_fifo_cleanup.disarm();
    let _ = std::fs::remove_file(&started_fifo_path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_arguments_include_both_review_fifo_paths() {
        let done_fifo_path = Path::new("/tmp/example-review.md.done");
        let finish_fifo_path = Path::new("/tmp/example-review.md.finish");
        let context = ReviewContext {
            lock_id: "example-lock-id",
            done_fifo_path,
            finish_fifo_path,
            window_title: "Example review",
        };

        assert_eq!(
            build_review_args(vec!["--example-option".into()], &context)
                .iter()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            vec![
                "--example-option",
                "--done-fifo",
                "/tmp/example-review.md.done",
                "--finish-fifo",
                "/tmp/example-review.md.finish",
                "--review-lock-id",
                "example-lock-id",
            ],
        );
    }
}
