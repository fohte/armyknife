use std::path::PathBuf;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use serde::Serialize;

use super::super::super::store::{self, WatchWebQueuedAttachment, WatchWebQueuedPrompt};
use super::super::super::types::{Engine, Session, SessionStatus};
use super::messages::{QueuedPromptDelivery, lock_session_action};
use super::{
    ActionState, ApiError, Success, load_session, messages, resolve_sessions_dir, run_blocking,
};

pub(super) async fn discard(
    State(state): State<ActionState>,
    RoutePath((id, message_id)): RoutePath<(String, String)>,
) -> Result<Json<Success>, ApiError> {
    let _guard = lock_session_action(&id).await;
    let session = load_session(state.clone(), id).await?;
    let (sessions_dir, prompt) = load_undelivered_prompt(&state, &session, &message_id).await?;
    let session_id = session.session_id.clone();
    run_blocking(move || {
        store::delete_watch_web_queued_prompts_from(&sessions_dir, &session_id, &[prompt.id])
    })
    .await?;
    messages::remove_attachments(attachment_paths(&prompt)).await;
    Ok(Json(Success::new()))
}

pub(super) async fn resend(
    State(state): State<ActionState>,
    RoutePath((id, message_id)): RoutePath<(String, String)>,
) -> Result<Json<ResendSuccess>, ApiError> {
    let _guard = lock_session_action(&id).await;
    let session = load_session(state.clone(), id).await?;
    if session.status == SessionStatus::Ended {
        return Err(ApiError::conflict("session has ended"));
    }
    if session.sweep_signaled {
        return Err(ApiError::conflict("session is being stopped"));
    }
    let (sessions_dir, prompt) = load_undelivered_prompt(&state, &session, &message_id).await?;
    let attachment_paths = resend_attachment_paths(&prompt)?;
    let marker = if session.engine == Engine::Claude {
        let session_id = session.session_id.clone();
        let sessions_dir = sessions_dir.clone();
        Some(
            run_blocking(move || {
                store::ensure_watch_web_user_marker_from(&sessions_dir, &session_id)
            })
            .await?,
        )
    } else {
        None
    };
    let message_content = crate::commands::agent::watch_web::attachments::append_paths_to_message(
        prompt.content.clone(),
        &attachment_paths,
    );
    let new_message_id = messages::send_queued_prompt(QueuedPromptDelivery {
        runtime: state.runtime,
        sessions_dir: sessions_dir.clone(),
        session: session.clone(),
        marker,
        message_id: None,
        action_event_kind: prompt.action_event_kind,
        queued_content: prompt.content.clone(),
        message_content,
        queued_attachments: prompt.attachments.clone(),
        attachment_paths,
        cleanup_attachments_on_failure: false,
    })
    .await?;

    let session_id = session.session_id;
    run_blocking(move || {
        store::delete_watch_web_queued_prompts_from(&sessions_dir, &session_id, &[prompt.id])
    })
    .await?;
    Ok(Json(ResendSuccess {
        ok: true,
        queued_prompt_id: new_message_id,
    }))
}

async fn load_undelivered_prompt(
    state: &ActionState,
    session: &Session,
    message_id: &str,
) -> Result<(PathBuf, WatchWebQueuedPrompt), ApiError> {
    if session.engine != Engine::Claude {
        return Err(ApiError::conflict("queued prompt is not undelivered"));
    }
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let session_id = session.session_id.clone();
    let prompts = run_blocking({
        let sessions_dir = sessions_dir.clone();
        move || store::watch_web_queued_prompts_from(&sessions_dir, &session_id)
    })
    .await?;
    let prompt = prompts
        .into_iter()
        .find(|prompt| prompt.message_id.as_deref() == Some(message_id))
        .ok_or_else(ApiError::not_found)?;
    let current_pid =
        crate::commands::agent::claude_registry::load_peer_connection(&session.session_id)
            .map(|connection| connection.pid);
    if !crate::commands::agent::watch_web::messages::queued_prompt_delivery::is_undelivered(
        &prompt,
        current_pid,
        |pid| (state.process_is_alive)(pid),
    ) {
        return Err(ApiError::conflict("queued prompt is not undelivered"));
    }
    Ok((sessions_dir, prompt))
}

fn attachment_paths(prompt: &WatchWebQueuedPrompt) -> Vec<PathBuf> {
    prompt
        .attachments
        .iter()
        .filter_map(stored_attachment_path)
        .collect()
}

fn resend_attachment_paths(prompt: &WatchWebQueuedPrompt) -> Result<Vec<PathBuf>, ApiError> {
    prompt
        .attachments
        .iter()
        .map(|attachment| {
            let path = stored_attachment_path(attachment).ok_or_else(|| match attachment {
                WatchWebQueuedAttachment::File { .. } => ApiError::conflict(
                    "cannot resend file attachment because its saved path is unavailable",
                ),
                WatchWebQueuedAttachment::Image { .. } => ApiError::conflict(
                    "cannot resend image attachment because its saved path is unavailable",
                ),
            })?;
            if !path.is_file() {
                return Err(ApiError::conflict(
                    "cannot resend queued prompt because an attachment is unavailable",
                ));
            }
            Ok(path)
        })
        .collect()
}

fn stored_attachment_path(attachment: &WatchWebQueuedAttachment) -> Option<PathBuf> {
    match attachment {
        WatchWebQueuedAttachment::Image { path, .. }
        | WatchWebQueuedAttachment::File { path, .. } => path.as_deref().map(PathBuf::from),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ResendSuccess {
    ok: bool,
    queued_prompt_id: String,
}
