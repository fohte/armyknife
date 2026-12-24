//! Completes the to-do whose commands were run, once they have all succeeded.

use std::path::Path;

use anyhow::Result;
use chrono::Utc;

use super::super::{ApiError, run_blocking};
use super::runs::{CommandRuns, RunningCommand, TodoTarget};
use crate::commands::agent::store;

/// Refuses to run for a to-do that is closed or no longer has the body the command was read from,
/// so that a late request does not repeat what completed it.
pub(super) async fn ensure_open(
    sessions_dir: &Path,
    session_id: &str,
    todo: &TodoTarget,
    body: &str,
) -> Result<(), ApiError> {
    let sessions_dir = sessions_dir.to_path_buf();
    let session_id = session_id.to_string();
    let seq = todo.seq;
    let body = body.to_string();
    let open = run_blocking(move || is_open(&sessions_dir, &session_id, seq, &body)).await?;
    if open {
        Ok(())
    } else {
        Err(ApiError::conflict(
            "the to-do is closed or its text has changed; reload it before running",
        ))
    }
}

/// Records the success of a run, and completes its to-do if it was the last one required. A
/// failure leaves the to-do open and is only logged, as the result still has to be sent.
pub(super) async fn record_success(runs: &CommandRuns, sessions_dir: &Path, run_id: &str) {
    let Some(run) = runs.record_success(run_id) else {
        return;
    };
    let session_id = run.session_id.clone();
    let sessions_dir = sessions_dir.to_path_buf();
    if let Err(error) = run_blocking(move || complete(&sessions_dir, &run)).await {
        tracing::warn!(
            session_id = %session_id,
            error = %error.message,
            "failed to complete the to-do of a successful command"
        );
    }
}

fn complete(sessions_dir: &Path, run: &RunningCommand) -> Result<()> {
    let Some(todo) = &run.todo else {
        return Ok(());
    };
    let _todo_guard = store::lock_agent_todo_resolution(sessions_dir, &run.session_id)?;
    if is_open(sessions_dir, &run.session_id, todo.seq, &run.message_text)? {
        store::resolve_agent_todo_from_at(
            sessions_dir,
            &run.session_id,
            todo.seq,
            store::TodoResolution::Completed,
            None,
            Utc::now(),
        )?;
    }
    Ok(())
}

fn is_open(sessions_dir: &Path, session_id: &str, seq: i64, body: &str) -> Result<bool> {
    Ok(store::agent_todos_from(sessions_dir, session_id)?
        .iter()
        .any(|todo| {
            todo.seq == seq && todo.completed_at.is_none() && todo.detail.as_deref() == Some(body)
        }))
}
