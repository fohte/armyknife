mod delivery;

use anyhow::Result;
use axum::Json;
use axum::extract::{Path as RoutePath, State};
use serde::Deserialize;
use tokio::sync::{OwnedMutexGuard, oneshot};

use self::delivery::send_queued_prompt_with_before_delivery;
pub(super) use self::delivery::{
    QueuedPromptDelivery, remove_attachments, send_queued_prompt, send_queued_prompt_best_effort,
    send_resent_prompt, watch_web_message_content,
};
use super::super::super::{
    peer::notify,
    store,
    types::{Engine, Session, SessionStatus},
};
use super::super::attachments;
use super::delivery_record::clear_until_done_wait;
use super::{
    ActionState, ApiError, load_session, load_session_start_generation, resolve_sessions_dir,
    run_blocking,
};

pub(super) const MAX_MESSAGE_BODY_BYTES: usize = 72 * 1024 * 1024;

pub(in crate::commands::agent::watch_web) async fn lock_session_action(
    locks: &super::SessionActionLocks,
    session_id: &str,
) -> OwnedMutexGuard<()> {
    locks
        .get_or_create(session_id.to_owned())
        .await
        .lock_owned()
        .await
}

pub(super) fn send_live_message(session: &Session, content: &str) -> Result<Option<u32>> {
    send_via_peer_notify(&session.session_id, content, |session_id, content| {
        notify::notify_with_receiver_pid(session_id, content, None, None)
    })
}

#[derive(Deserialize)]
pub(super) struct MessageRequest {
    content: String,
    #[serde(default)]
    attachments: Vec<attachments::Request>,
    #[serde(default)]
    images: Vec<attachments::LegacyImageRequest>,
    #[serde(default, rename = "messageId")]
    message_id: Option<String>,
    #[serde(default, rename = "whenIdle")]
    when_idle: bool,
}

fn is_valid_message_id(message_id: &str) -> bool {
    matches!(uuid::Uuid::parse_str(message_id), Ok(parsed) if parsed.to_string() == message_id)
}

/// Delivers on its own task, so that a dropped request cannot abandon the delivery halfway.
pub(super) async fn send_message(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
    Json(request): Json<MessageRequest>,
) -> Result<Json<MessageSuccess>, ApiError> {
    // The receiver is dropped with this future, which tells the task that nobody waits for it.
    let (requester, _response) = oneshot::channel::<()>();
    tokio::spawn(deliver_message(state, id, request, requester))
        .await
        .map_err(ApiError::internal)?
}

async fn deliver_message(
    state: ActionState,
    id: String,
    request: MessageRequest,
    requester: oneshot::Sender<()>,
) -> Result<Json<MessageSuccess>, ApiError> {
    let _session_action_guard = lock_session_action(&state.session_action_locks, &id).await;
    let session_start_generation = load_session_start_generation(&state, &id).await?;
    let session = load_session(state.clone(), id).await?;
    if session.sweep_signaled {
        return Err(ApiError::conflict("session is being stopped"));
    }
    if session.status == SessionStatus::Ended {
        return Err(ApiError::conflict("session has ended"));
    }
    if request.content.trim().is_empty()
        && request.attachments.is_empty()
        && request.images.is_empty()
    {
        return Err(ApiError::bad_request("message must not be empty"));
    }

    let message_id = request
        .message_id
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    if !is_valid_message_id(&message_id) {
        return Err(ApiError::bad_request("invalid message ID"));
    }

    let attachments = attachments::validate(request.attachments, request.images)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let session_id = session.session_id.clone();
    let sessions_dir_for_wait = sessions_dir.clone();
    let message_id_exists = run_blocking({
        let sessions_dir = sessions_dir.clone();
        let message_id = message_id.clone();
        move || {
            store::watch_web_queued_prompt_message_id_exists_from(
                &sessions_dir,
                &session_id,
                &message_id,
            )
        }
    })
    .await?;
    if message_id_exists {
        return Err(ApiError::conflict("message ID has already been used"));
    }
    if request.when_idle {
        super::held_prompts::hold(
            &state,
            sessions_dir,
            session.session_id,
            message_id.clone(),
            request.content,
            attachments,
        )
        .await?;
        return Ok(Json(MessageSuccess {
            ok: true,
            queued_prompt_id: message_id,
        }));
    }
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
    let saved_attachments =
        run_blocking(move || attachments::save(attachments, state.attachment_dir)).await?;
    let attachment_paths = saved_attachments
        .iter()
        .map(|attachment| attachment.path.clone())
        .collect::<Vec<_>>();
    let queued_content = request.content;
    let content = attachments::append_paths_to_message(queued_content.clone(), &attachment_paths);
    let queued_attachments = attachments::queued_attachments(&saved_attachments);
    let resume_pending = state.resume_pending.clone();
    let is_paused = session.status == SessionStatus::Paused;
    let pending_session_id = session.session_id.clone();
    let pending_attempt = if is_paused {
        Some(
            resume_pending
                .mark_pending(pending_session_id.clone(), session_start_generation)
                .await,
        )
    } else {
        None
    };
    let mut delivery_started = false;
    let queued_prompt_id = send_queued_prompt_with_before_delivery(
        QueuedPromptDelivery {
            runtime: state.runtime,
            sessions_dir,
            session,
            marker,
            message_id: Some(message_id),
            action_event_kind: None,
            action_event_data: None,
            queued_content,
            message_content: content,
            queued_attachments,
            attachment_paths,
            cleanup_attachments_on_failure: true,
        },
        || {
            delivery_started = true;
        },
        move || requester.is_closed(),
    )
    .await;
    let queued_prompt_id = match queued_prompt_id {
        Ok(queued_prompt_id) => queued_prompt_id,
        Err(error) => {
            if let Some(attempt_id) = pending_attempt {
                if delivery_started {
                    resume_pending
                        .mark_stuck(&pending_session_id, attempt_id)
                        .await;
                } else {
                    resume_pending
                        .clear_pending(&pending_session_id, attempt_id)
                        .await;
                }
            }
            return Err(error);
        }
    };
    clear_until_done_wait(sessions_dir_for_wait, &pending_session_id).await;
    Ok(Json(MessageSuccess {
        ok: true,
        queued_prompt_id,
    }))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MessageSuccess {
    ok: bool,
    queued_prompt_id: String,
}

fn send_via_peer_notify(
    session_id: &str,
    content: &str,
    deliver: impl FnOnce(&str, &str) -> Result<(notify::Delivery, Option<u32>)>,
) -> Result<Option<u32>> {
    deliver(session_id, content).map(|(_, receiver_pid)| receiver_pid)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::{is_valid_message_id, send_via_peer_notify};
    use crate::commands::agent::peer::notify;

    #[rstest]
    #[case::canonical_uuid("11111111-1111-4111-8111-111111111111", true)]
    #[case::malformed("not-a-uuid", false)]
    #[case::noncanonical_case("AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA", false)]
    fn validates_message_ids(#[case] message_id: &str, #[case] expected: bool) {
        assert_eq!(is_valid_message_id(message_id), expected);
    }

    #[test]
    fn live_message_adapter_forwards_session_and_content_to_peer_notify() {
        let mut calls = Vec::new();

        let result = send_via_peer_notify(
            "sample-session",
            "continue the investigation",
            |session_id, content| {
                calls.push((session_id.to_string(), content.to_string()));
                Ok((notify::Delivery::Sent, Some(4242)))
            },
        );

        assert_eq!(
            (result.map_err(|error| error.to_string()), calls),
            (
                Ok(Some(4242)),
                vec![(
                    "sample-session".to_string(),
                    "continue the investigation".to_string(),
                )],
            ),
        );
    }
}
