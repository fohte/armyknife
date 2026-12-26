//! Delivering a message to the agent while keeping its queued prompt row in step.

use std::{path::PathBuf, sync::Arc};

use chrono::Utc;

use super::super::super::super::{
    store,
    types::{Engine, Session},
};
use super::super::super::attachments;
use super::super::delivery_record::record_delivery;
use super::super::{ActionRuntime, ApiError, codex_rush, held_prompts, run_blocking};

pub(in crate::commands::agent::watch_web::actions) struct QueuedPromptDelivery {
    pub(in crate::commands::agent::watch_web::actions) runtime: Arc<dyn ActionRuntime>,
    pub(in crate::commands::agent::watch_web::actions) sessions_dir: PathBuf,
    pub(in crate::commands::agent::watch_web::actions) session: Session,
    pub(in crate::commands::agent::watch_web::actions) marker: Option<String>,
    pub(in crate::commands::agent::watch_web::actions) message_id: Option<String>,
    pub(in crate::commands::agent::watch_web::actions) action_event_kind:
        Option<store::WatchWebActionEventKind>,
    pub(in crate::commands::agent::watch_web::actions) action_event_data:
        Option<store::WatchWebPromptEventData>,
    pub(in crate::commands::agent::watch_web::actions) queued_content: String,
    pub(in crate::commands::agent::watch_web::actions) message_content: String,
    pub(in crate::commands::agent::watch_web::actions) queued_attachments:
        Vec<store::WatchWebQueuedAttachment>,
    pub(in crate::commands::agent::watch_web::actions) attachment_paths: Vec<PathBuf>,
    pub(in crate::commands::agent::watch_web::actions) cleanup_attachments_on_failure: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QueueStoreFailurePolicy {
    RejectDelivery,
    DeliverWithoutQueue,
}

pub(in crate::commands::agent::watch_web::actions) async fn send_queued_prompt(
    delivery: QueuedPromptDelivery,
) -> Result<String, ApiError> {
    send_queued_prompt_with_before_delivery(delivery, || {}, || false).await
}

/// Like [`send_queued_prompt`], but succeeds despite a delivery error when the transcript shows
/// that the agent received the message.
pub(in crate::commands::agent::watch_web::actions) async fn send_resent_prompt(
    delivery: QueuedPromptDelivery,
) -> Result<String, ApiError> {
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

pub(super) async fn send_queued_prompt_with_before_delivery<F>(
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

pub(in crate::commands::agent::watch_web::actions) async fn send_queued_prompt_best_effort(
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
    let sent_at = match &action_event_data {
        Some(store::WatchWebPromptEventData::LaterUntilDone(event_data)) => event_data.set_at,
        Some(store::WatchWebPromptEventData::Todo(_)) | None => Utc::now(),
    };
    let queued_prompt_id = run_blocking({
        let sessions_dir = sessions_dir.clone();
        let session_id = session.session_id.clone();
        let message_id = message_id.clone();
        let action_event_data = action_event_data.clone();
        move || match (action_event_data, action_event_kind) {
            (Some(store::WatchWebPromptEventData::LaterUntilDone(event_data)), _) => {
                store::insert_watch_web_later_until_done_event_from(
                    &sessions_dir,
                    &session_id,
                    &message_id,
                    &queued_content,
                    &event_data,
                )
            }
            (Some(store::WatchWebPromptEventData::Todo(todo)), Some(kind)) => {
                store::insert_watch_web_todo_event_from(
                    &sessions_dir,
                    &session_id,
                    &message_id,
                    &queued_content,
                    &queued_attachments,
                    (kind, &todo),
                    sent_at,
                )
            }
            (None, _) | (Some(store::WatchWebPromptEventData::Todo(_)), None) => {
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
    let content =
        super::super::super::messages::queued_prompt::add_id_marker(&content, &message_id);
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
                && held_prompts::received(session.clone(), message_id.clone()).await =>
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
                if let Err(keep_error) = held_prompts::keep_abandoned(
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

pub(in crate::commands::agent::watch_web::actions) async fn remove_attachments(
    paths: Vec<PathBuf>,
) {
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

pub(in crate::commands::agent::watch_web::actions) fn watch_web_message_content(
    session: &Session,
    marker: Option<&str>,
    content: &str,
) -> String {
    match (session.engine, marker) {
        (Engine::Claude, Some(marker)) => {
            super::super::super::super::watch_web_user_marker::prefix_message(marker, content)
        }
        _ => content.to_string(),
    }
}
