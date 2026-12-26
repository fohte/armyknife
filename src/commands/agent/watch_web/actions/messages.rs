use std::{path::PathBuf, sync::Arc};

use anyhow::Result;
use axum::Json;
use axum::extract::{Path as RoutePath, State};
use chrono::Utc;
use serde::Deserialize;
use tokio::sync::{OwnedMutexGuard, oneshot};

use super::super::super::{
    peer::notify,
    store,
    types::{Engine, Session, SessionStatus},
};
use super::super::attachments;
use super::delivery_record::{clear_until_done_wait, record_delivery};
use super::{
    ActionState, ApiError, codex_rush, load_session, load_session_start_generation,
    resolve_sessions_dir, run_blocking,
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

pub(super) struct QueuedPromptDelivery {
    pub(super) runtime: Arc<dyn super::ActionRuntime>,
    pub(super) sessions_dir: PathBuf,
    pub(super) session: Session,
    pub(super) marker: Option<String>,
    pub(super) message_id: Option<String>,
    pub(super) action_event_kind: Option<store::WatchWebActionEventKind>,
    pub(super) action_event_data: Option<store::WatchWebActionEventData>,
    pub(super) queued_content: String,
    pub(super) message_content: String,
    pub(super) queued_attachments: Vec<store::WatchWebQueuedAttachment>,
    pub(super) attachment_paths: Vec<PathBuf>,
    pub(super) cleanup_attachments_on_failure: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QueueStoreFailurePolicy {
    RejectDelivery,
    DeliverWithoutQueue,
}

pub(super) async fn send_queued_prompt(delivery: QueuedPromptDelivery) -> Result<String, ApiError> {
    send_queued_prompt_with_before_delivery(delivery, || {}, || false).await
}

/// Like [`send_queued_prompt`], but succeeds despite a delivery error when the transcript shows
/// that the agent received the message.
pub(super) async fn send_resent_prompt(delivery: QueuedPromptDelivery) -> Result<String, ApiError> {
    send_queued_prompt_with_policy_and_before_delivery(
        delivery,
        QueueStoreFailurePolicy::RejectDelivery,
        || {},
        || false,
        true,
    )
    .await?
    .ok_or_else(|| ApiError::internal("queued prompt ID is missing after delivery"))
}

async fn send_queued_prompt_with_before_delivery<F>(
    delivery: QueuedPromptDelivery,
    before_delivery: F,
    requester_gone: impl FnOnce() -> bool,
) -> Result<String, ApiError>
where
    F: FnOnce(),
{
    send_queued_prompt_with_policy_and_before_delivery(
        delivery,
        QueueStoreFailurePolicy::RejectDelivery,
        before_delivery,
        requester_gone,
        false,
    )
    .await?
    .ok_or_else(|| ApiError::internal("queued prompt ID is missing after delivery"))
}

pub(super) async fn send_queued_prompt_best_effort(
    delivery: QueuedPromptDelivery,
) -> Result<Option<String>, ApiError> {
    send_queued_prompt_with_policy_and_before_delivery(
        delivery,
        QueueStoreFailurePolicy::DeliverWithoutQueue,
        || {},
        || false,
        false,
    )
    .await
}

async fn send_queued_prompt_with_policy_and_before_delivery<F>(
    delivery: QueuedPromptDelivery,
    queue_store_failure_policy: QueueStoreFailurePolicy,
    before_delivery: F,
    requester_gone: impl FnOnce() -> bool,
    keep_if_received: bool,
) -> Result<Option<String>, ApiError>
where
    F: FnOnce(),
{
    let QueuedPromptDelivery {
        runtime,
        sessions_dir,
        session,
        marker,
        message_id,
        action_event_kind,
        action_event_data,
        queued_content,
        message_content,
        queued_attachments,
        attachment_paths,
        cleanup_attachments_on_failure,
    } = delivery;
    let message_id = message_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let sent_at = action_event_data
        .as_ref()
        .map_or_else(Utc::now, |event_data| event_data.set_at);
    let queued_prompt_id = run_blocking({
        let sessions_dir = sessions_dir.clone();
        let session_id = session.session_id.clone();
        let message_id = message_id.clone();
        let action_event_data = action_event_data.clone();
        move || {
            if let Some(event_data) = action_event_data {
                store::insert_watch_web_later_until_done_event_from(
                    &sessions_dir,
                    &session_id,
                    &message_id,
                    &queued_content,
                    &event_data,
                )
            } else {
                store::insert_watch_web_queued_prompt_from(
                    &sessions_dir,
                    &session_id,
                    &message_id,
                    &queued_content,
                    &queued_attachments,
                    action_event_kind,
                    sent_at,
                )
            }
        }
    })
    .await;
    let queued_prompt_id = match queued_prompt_id {
        Ok(id) => id,
        Err(error) => {
            if queue_store_failure_policy == QueueStoreFailurePolicy::RejectDelivery {
                if cleanup_attachments_on_failure {
                    remove_attachments(attachment_paths).await;
                }
                return Err(error);
            }
            tracing::warn!(
                session_id = %session.session_id,
                error = %error.message,
                "failed to save sent watch-web queued prompt; delivering without queue metadata"
            );
            before_delivery();
            let content = watch_web_message_content(&session, marker.as_deref(), &message_content);
            let send_session = session.clone();
            if let Err(error) = run_blocking(move || {
                codex_rush::send_message(runtime.as_ref(), &send_session, None, &content)
            })
            .await
            {
                if cleanup_attachments_on_failure {
                    remove_attachments(attachment_paths).await;
                }
                return Err(error);
            }
            return Ok(None);
        }
    };

    before_delivery();
    let content = watch_web_message_content(&session, marker.as_deref(), &message_content);
    let content = super::super::messages::queued_prompt::add_id_marker(&content, &message_id);
    let send_session = session.clone();
    let sent_message_id = message_id.clone();
    let sent = run_blocking(move || {
        codex_rush::send_message(
            runtime.as_ref(),
            &send_session,
            Some(&sent_message_id),
            &content,
        )
    })
    .await;
    let sent = match sent {
        Err(error)
            if keep_if_received
                && super::held_prompts::received(session.clone(), message_id.clone()).await =>
        {
            tracing::warn!(
                session_id = %session.session_id,
                error = %error.message,
                "kept a watch-web message that the agent received despite a delivery error"
            );
            Ok(None)
        }
        sent => sent,
    };
    let receiver_pid = match sent {
        Ok(receiver_pid) => receiver_pid,
        Err(error) => {
            if requester_gone() {
                // Nobody receives the returned error.
                tracing::warn!(
                    session_id = %session.session_id,
                    error = %error.message,
                    "failed to send a watch-web message after its request was dropped"
                );
                if let Err(keep_error) = super::held_prompts::keep_abandoned(
                    sessions_dir,
                    session.clone(),
                    queued_prompt_id,
                    message_id,
                    sent_at,
                )
                .await
                {
                    tracing::warn!(
                        session_id = %session.session_id,
                        error = %keep_error.message,
                        "failed to keep an abandoned watch-web message"
                    );
                }
                return Err(error);
            }
            let cleanup_session_id = session.session_id.clone();
            let delete_result = run_blocking({
                let sessions_dir = sessions_dir.clone();
                let cleanup_session_id = cleanup_session_id.clone();
                move || {
                    store::delete_watch_web_queued_prompts_from(
                        &sessions_dir,
                        &cleanup_session_id,
                        &[queued_prompt_id],
                    )
                }
            })
            .await;
            let row_cleaned = if let Err(delete_error) = delete_result {
                tracing::warn!(
                    session_id = %cleanup_session_id,
                    error = %delete_error.message,
                    "failed to remove unsent watch-web queued prompt"
                );
                match run_blocking(move || {
                    store::mark_watch_web_queued_prompts_resolved_from(
                        &sessions_dir,
                        &cleanup_session_id,
                        &[queued_prompt_id],
                    )
                })
                .await
                {
                    Ok(()) => true,
                    Err(mark_error) => {
                        tracing::warn!(
                            session_id = %session.session_id,
                            error = %mark_error.message,
                            "failed to resolve unsent watch-web queued prompt"
                        );
                        false
                    }
                }
            } else {
                true
            };
            if row_cleaned && cleanup_attachments_on_failure {
                remove_attachments(attachment_paths).await;
            } else if !row_cleaned {
                tracing::warn!(
                    session_id = %session.session_id,
                    "unsent watch-web queued prompt remains unresolved"
                );
            }
            return Err(error);
        }
    };
    record_delivery(
        sessions_dir,
        &session.session_id,
        queued_prompt_id,
        receiver_pid,
        sent_at,
    )
    .await;
    Ok(Some(message_id))
}

pub(super) async fn remove_attachments(paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    if let Err(error) = run_blocking(move || {
        attachments::remove(&paths);
        Ok(())
    })
    .await
    {
        tracing::warn!(error = %error.message, "failed to remove unsent watch-web attachments");
    }
}

pub(super) fn watch_web_message_content(
    session: &Session,
    marker: Option<&str>,
    content: &str,
) -> String {
    match (session.engine, marker) {
        (Engine::Claude, Some(marker)) => {
            super::super::super::watch_web_user_marker::prefix_message(marker, content)
        }
        _ => content.to_string(),
    }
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
