//! Taking back a message the agent has not read.

use std::path::PathBuf;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use serde::Serialize;

use super::super::{ActionState, ApiError, load_session, resolve_sessions_dir, run_blocking};
use super::{find, not_held, process_if_idle};
use crate::commands::agent::store::{self, WatchWebPromptHold, held_prompts};
use crate::commands::agent::types::Engine;
use crate::commands::agent::watch_web::{attachments, messages as conversation};

/// Takes back a message the agent has not read. Repeating the request returns the same message.
///
/// Does not wait for the session action lock, which a Codex delivery keeps until the message is
/// read.
pub(in crate::commands::agent::watch_web::actions) async fn cancel(
    State(state): State<ActionState>,
    RoutePath((id, message_id)): RoutePath<(String, String)>,
) -> Result<Json<CancelSuccess>, ApiError> {
    let session = load_session(state.clone(), id).await?;
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let session_id = session.session_id;
    let prompt = find(sessions_dir.clone(), session_id.clone(), message_id.clone()).await?;
    let cancellable = match prompt.hold {
        Some(WatchWebPromptHold::Held | WatchWebPromptHold::Cancelled) => true,
        // Only Claude Code can drop a message it has queued, through its prompt hook.
        None if session.engine == Engine::Claude && prompt.action_event_kind.is_none() => {
            is_queued(&state, sessions_dir.clone(), session_id.clone(), &message_id).await?
                // A concurrent cancel also takes the message off the screen.
                || find(sessions_dir.clone(), session_id.clone(), message_id)
                    .await?
                    .hold
                    == Some(WatchWebPromptHold::Cancelled)
        }
        _ => false,
    };
    if !cancellable {
        return Err(not_held());
    }
    // Read before cancelling, so that an unreadable file leaves the message as it was.
    let stored = prompt.attachments.clone();
    let attachments = tokio::task::spawn_blocking(move || attachments::restore(&stored))
        .await
        .map_err(ApiError::internal)?
        .map_err(|error| {
            ApiError::conflict(format!(
                "cannot cancel because an attachment is unavailable: {error:#}"
            ))
        })?;
    if prompt.hold != Some(WatchWebPromptHold::Cancelled) {
        let prompt_id = prompt.id;
        let handed_over = prompt.hold.is_none();
        let cancelled = run_blocking({
            let sessions_dir = sessions_dir.clone();
            let session_id = session_id.clone();
            move || {
                if handed_over {
                    held_prompts::cancel_handed_over(&sessions_dir, &session_id, prompt_id)
                } else {
                    held_prompts::cancel(&sessions_dir, &session_id, prompt_id)
                }
            }
        })
        .await?;
        if !cancelled {
            return Err(not_held());
        }
        // A cancelled delivery starts no turn, so an idle session may emit no further event.
        process_if_idle(&state, sessions_dir, session_id);
    }
    Ok(Json(CancelSuccess {
        ok: true,
        content: prompt.content,
        attachments,
    }))
}

/// Whether the conversation still shows the message as queued. The transcript can show that the
/// agent read it even when the hook failed to record that.
async fn is_queued(
    state: &ActionState,
    sessions_dir: PathBuf,
    session_id: String,
    message_id: &str,
) -> Result<bool, ApiError> {
    let message_loaders = state.message_loaders.clone();
    let queued = run_blocking(move || {
        conversation::handed_over_queued_messages(
            &session_id,
            |id| store::load_session_from(&sessions_dir, id),
            |id| store::watch_web_user_marker_from(&sessions_dir, id),
            &message_loaders,
        )
    })
    .await?;
    Ok(queued
        .iter()
        .any(|(queued_id, undelivered)| queued_id == message_id && !undelivered))
}

#[derive(Serialize)]
pub(in crate::commands::agent::watch_web::actions) struct CancelSuccess {
    ok: bool,
    content: String,
    attachments: Vec<attachments::Request>,
}
