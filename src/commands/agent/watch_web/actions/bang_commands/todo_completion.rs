//! Completes the to-do whose commands were run, once they have all succeeded.

use std::path::Path;

use anyhow::Result;
use chrono::Utc;

use super::super::{ApiError, run_blocking};
use super::runs::{CommandRuns, RequiredProgress, RunningCommand, TodoTarget};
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
            "the to-do is closed or its text has changed",
        ))
    }
}

/// What the result of a command says about the to-do it was run from.
pub(super) struct TodoReport {
    pub(super) seq: i64,
    pub(super) state: TodoState,
}

pub(super) enum TodoState {
    /// The run completed the to-do.
    Done,
    AlreadyClosed,
    /// The run succeeded, but not every required command has.
    Waiting,
    Open,
}

/// Completes the to-do of a run if it was the last success required, and reports where that leaves
/// the to-do. `None` for a run without one. A failure leaves the to-do open and is only logged, as
/// the result still has to be sent.
pub(super) async fn settle(
    runs: &CommandRuns,
    sessions_dir: &Path,
    run_id: &str,
    succeeded: bool,
) -> Option<TodoReport> {
    let run = runs.running_run(run_id)?;
    let seq = run.todo.as_ref()?.seq;
    let progress = succeeded.then(|| runs.record_success(run_id)).flatten();
    let session_id = run.session_id.clone();
    let sessions_dir = sessions_dir.to_path_buf();
    let state = run_blocking(move || complete(&sessions_dir, &run, seq, progress))
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(
                session_id = %session_id,
                error = %error.message,
                "failed to read or complete the to-do of a command"
            );
            TodoState::Open
        });
    Some(TodoReport { seq, state })
}

fn complete(
    sessions_dir: &Path,
    run: &RunningCommand,
    seq: i64,
    progress: Option<RequiredProgress>,
) -> Result<TodoState> {
    let _todo_guard = store::lock_agent_todo_resolution(sessions_dir, &run.session_id)?;
    let todos = store::agent_todos_from(sessions_dir, &run.session_id)?;
    let Some(todo) = todos.iter().find(|todo| todo.seq == seq) else {
        return Ok(TodoState::Open);
    };
    if todo.completed_at.is_some() {
        return Ok(TodoState::AlreadyClosed);
    }
    if todo.detail.as_deref() != Some(run.message_text.as_str()) {
        return Ok(TodoState::Open);
    }
    Ok(match progress {
        Some(RequiredProgress::Complete) => {
            let resolved = store::resolve_agent_todo_from_at(
                sessions_dir,
                &run.session_id,
                seq,
                store::TodoResolution::Completed,
                None,
                Utc::now(),
            )?;
            if resolved {
                TodoState::Done
            } else {
                TodoState::AlreadyClosed
            }
        }
        Some(RequiredProgress::Waiting) => TodoState::Waiting,
        None => TodoState::Open,
    })
}

fn is_open(sessions_dir: &Path, session_id: &str, seq: i64, body: &str) -> Result<bool> {
    Ok(store::agent_todos_from(sessions_dir, session_id)?
        .iter()
        .any(|todo| {
            todo.seq == seq && todo.completed_at.is_none() && todo.detail.as_deref() == Some(body)
        }))
}
