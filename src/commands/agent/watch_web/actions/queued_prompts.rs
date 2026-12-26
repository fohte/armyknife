use std::path::{Path, PathBuf};

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use serde::Serialize;

use super::super::super::store::{
    self, WatchWebPromptHold, WatchWebQueuedAttachment, WatchWebQueuedPrompt,
};
use super::super::super::types::{Engine, Session, SessionStatus};
use super::messages::{QueuedPromptDelivery, lock_session_action};
use super::{
    ActionState, ApiError, Success, load_session, messages, resolve_sessions_dir, run_blocking,
};

pub(super) async fn discard(
    State(state): State<ActionState>,
    RoutePath((id, message_id)): RoutePath<(String, String)>,
) -> Result<Json<Success>, ApiError> {
    let _guard = lock_session_action(&state.session_action_locks, &id).await;
    let session = load_session(state.clone(), id).await?;
    let (sessions_dir, prompt) = load_undelivered_prompt(&state, &session, &message_id).await?;
    let session_id = session.session_id.clone();
    let resend_message_id = run_blocking({
        let sessions_dir = sessions_dir.clone();
        let session_id = session_id.clone();
        let prompt_id = prompt.id;
        move || {
            store::watch_web_queued_prompt_resend_message_id_from(
                &sessions_dir,
                &session_id,
                prompt_id,
            )
        }
    })
    .await?;
    let replacement = if let Some(resend_message_id) = resend_message_id {
        load_prompt_by_message_id(&sessions_dir, &session_id, &resend_message_id).await?
    } else {
        None
    };
    let session_id = session.session_id.clone();
    run_blocking(move || {
        store::delete_watch_web_queued_prompts_from(&sessions_dir, &session_id, &[prompt.id])
    })
    .await?;
    if replacement.is_none() {
        messages::remove_attachments(attachment_paths(&prompt)).await;
    }
    Ok(Json(Success::new()))
}

/// Resends on its own task, so that a dropped request cannot abandon the delivery halfway.
pub(super) async fn resend(
    State(state): State<ActionState>,
    RoutePath((id, message_id)): RoutePath<(String, String)>,
) -> Result<Json<ResendSuccess>, ApiError> {
    tokio::spawn(resend_prompt(state, id, message_id))
        .await
        .map_err(ApiError::internal)?
}

async fn resend_prompt(
    state: ActionState,
    id: String,
    message_id: String,
) -> Result<Json<ResendSuccess>, ApiError> {
    let _guard = lock_session_action(&state.session_action_locks, &id).await;
    let session = load_session(state.clone(), id).await?;
    if session.status == SessionStatus::Ended {
        return Err(ApiError::conflict("session has ended"));
    }
    if session.sweep_signaled {
        return Err(ApiError::conflict("session is being stopped"));
    }
    let (sessions_dir, prompt) = load_undelivered_prompt(&state, &session, &message_id).await?;
    let session_id = session.session_id.clone();
    let prompt_id = prompt.id;
    let existing_resend_message_id = run_blocking({
        let sessions_dir = sessions_dir.clone();
        let session_id = session_id.clone();
        move || {
            store::watch_web_queued_prompt_resend_message_id_from(
                &sessions_dir,
                &session_id,
                prompt_id,
            )
        }
    })
    .await?;
    let resend_message_id = match existing_resend_message_id {
        Some(message_id) => message_id,
        None => {
            let message_id = uuid::Uuid::new_v4().to_string();
            run_blocking({
                let sessions_dir = sessions_dir.clone();
                let session_id = session_id.clone();
                let message_id = message_id.clone();
                move || {
                    store::set_watch_web_queued_prompt_resend_message_id_from(
                        &sessions_dir,
                        &session_id,
                        prompt_id,
                        &message_id,
                    )
                }
            })
            .await?;
            message_id
        }
    };
    if load_prompt_by_message_id(&sessions_dir, &session_id, &resend_message_id)
        .await?
        .is_some()
    {
        delete_source_prompt(&sessions_dir, &session_id, prompt_id).await?;
        return Ok(Json(ResendSuccess {
            ok: true,
            queued_prompt_id: resend_message_id,
        }));
    }
    let attachment_paths = resend_attachment_paths(&prompt)?;
    let marker = if session.engine == Engine::Claude {
        let session_id = session_id.clone();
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
    let message_content = match prompt.action_event_kind {
        Some(kind) => {
            crate::commands::agent::watch_web::messages::action_event::message_content_for_kind(
                kind,
                &prompt.content,
            )
        }
        None => prompt.content.clone(),
    };
    let message_content = crate::commands::agent::watch_web::attachments::append_paths_to_message(
        message_content,
        &attachment_paths,
    );
    let new_message_id = messages::send_resent_prompt(QueuedPromptDelivery {
        runtime: state.runtime,
        sessions_dir: sessions_dir.clone(),
        session: session.clone(),
        marker,
        message_id: Some(resend_message_id.clone()),
        action_event_kind: prompt.action_event_kind,
        action_event_data: prompt.action_event_data.clone(),
        queued_content: prompt.content.clone(),
        message_content,
        queued_attachments: prompt.attachments.clone(),
        attachment_paths,
        cleanup_attachments_on_failure: false,
    })
    .await
    // The requester may be gone, so the returned error reaches nobody.
    .inspect_err(|error| {
        tracing::warn!(
            session_id,
            error = %error.message,
            "failed to resend a watch-web message"
        );
    })?;
    delete_source_prompt(&sessions_dir, &session_id, prompt_id).await?;
    Ok(Json(ResendSuccess {
        ok: true,
        queued_prompt_id: new_message_id,
    }))
}

async fn delete_source_prompt(
    sessions_dir: &Path,
    session_id: &str,
    prompt_id: i64,
) -> Result<(), ApiError> {
    let sessions_dir = sessions_dir.to_path_buf();
    let session_id = session_id.to_owned();
    run_blocking(move || {
        store::delete_watch_web_queued_prompts_from(&sessions_dir, &session_id, &[prompt_id])
    })
    .await
}

async fn load_prompt_by_message_id(
    sessions_dir: &Path,
    session_id: &str,
    message_id: &str,
) -> Result<Option<WatchWebQueuedPrompt>, ApiError> {
    let sessions_dir = sessions_dir.to_path_buf();
    let session_id = session_id.to_owned();
    let message_id = message_id.to_owned();
    let prompts =
        run_blocking(move || store::watch_web_queued_prompts_from(&sessions_dir, &session_id))
            .await?;
    Ok(prompts
        .into_iter()
        .find(|prompt| prompt.message_id.as_deref() == Some(message_id.as_str())))
}

async fn load_undelivered_prompt(
    state: &ActionState,
    session: &Session,
    message_id: &str,
) -> Result<(PathBuf, WatchWebQueuedPrompt), ApiError> {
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
    // Only Claude can lose a message it has already received.
    if session.engine != Engine::Claude && prompt.hold != Some(WatchWebPromptHold::Undelivered) {
        return Err(ApiError::conflict("queued prompt is not undelivered"));
    }
    let current_pid = (state.current_peer_pid)(&session.session_id);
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

pub(super) fn resend_attachment_paths(
    prompt: &WatchWebQueuedPrompt,
) -> Result<Vec<PathBuf>, ApiError> {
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
