//! The held-message half of the idle worker.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::sync::OwnedMutexGuard;

use super::super::super::held_prompts as held_prompts_actions;
use super::{RestartWorkerContext, RetryContext, schedule_retry};
use crate::commands::agent::store::{self, WatchWebQueuedPrompt, held_prompts};
use crate::commands::agent::types::Session;

const RESUME_RETRY_INTERVAL: Duration = Duration::from_secs(3);

/// The held message to deliver now that the turn has ended, unless the previous one has not started a turn.
pub(super) async fn next(
    sessions_dir: &Path,
    session_id: &str,
    held: Vec<WatchWebQueuedPrompt>,
) -> Result<Option<WatchWebQueuedPrompt>> {
    if held.is_empty() {
        return Ok(None);
    }
    let sessions_dir = sessions_dir.to_path_buf();
    let session_id = session_id.to_owned();
    let awaiting_turn = tokio::task::spawn_blocking(move || {
        held_prompts::awaiting_turn(&sessions_dir, &session_id)
    })
    .await
    .context("held message worker failed")??;
    Ok(held.into_iter().next().filter(|_| !awaiting_turn))
}

pub(super) async fn deliver(
    worker_context: RestartWorkerContext,
    session_id: String,
    session: Session,
    prompt: WatchWebQueuedPrompt,
    guard: OwnedMutexGuard<()>,
) -> Result<()> {
    let generation = tokio::task::spawn_blocking({
        let sessions_dir = worker_context.sessions_dir.clone();
        let session_id = session_id.clone();
        move || store::watch_web_session_start_generation_from(&sessions_dir, &session_id)
    })
    .await
    .context("session generation lookup worker failed")??;
    if worker_context
        .resume_pending
        .is_pending(&session_id, session.status, generation)
        .await
    {
        schedule_retry(
            &worker_context,
            RESUME_RETRY_INTERVAL,
            session_id,
            RetryContext::default(),
        )
        .await;
        return Ok(());
    }
    if let Err(error) = held_prompts_actions::deliver(
        worker_context.sessions_dir,
        worker_context.runtime,
        worker_context.resume_pending,
        session,
        prompt,
        guard,
    )
    .await
    {
        tracing::warn!(session_id, error = %error.message, "failed to deliver a held message");
    }
    Ok(())
}
