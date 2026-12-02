use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;

use super::super::super::store;
use super::super::super::types::{Engine, Session, SessionStatus};
use super::super::messages::action_event;
use super::super::session_state::UntilDoneStopError;
use super::ActionRuntime;
use super::messages::{QueuedPromptDelivery, send_queued_prompt};
use super::runtime::LiveActionRuntime;

pub(in crate::commands::agent::watch_web) async fn send_stop_message(
    session: Session,
    sessions_dir: PathBuf,
    event_data: store::WatchWebActionEventData,
) -> Result<(), UntilDoneStopError> {
    send_stop_message_with_runtime(
        session,
        sessions_dir,
        event_data,
        Arc::new(LiveActionRuntime),
    )
    .await
}

async fn send_stop_message_with_runtime(
    session: Session,
    sessions_dir: PathBuf,
    event_data: store::WatchWebActionEventData,
    runtime: Arc<dyn ActionRuntime>,
) -> Result<(), UntilDoneStopError> {
    if session.sweep_signaled || session.status == SessionStatus::Ended {
        return Err(UntilDoneStopError::Delivery(anyhow::anyhow!(
            "session is being stopped or has ended"
        )));
    }
    let event_text = action_event::later_until_done_event_text(&event_data);
    if !matches!(
        session.status,
        SessionStatus::Running | SessionStatus::WaitingInput
    ) {
        let sessions_dir = sessions_dir.clone();
        let session_id = session.session_id.clone();
        tokio::task::spawn_blocking(move || {
            store::insert_watch_web_later_until_done_event_from(
                &sessions_dir,
                &session_id,
                &action_event::new_action_message_id(),
                &event_text,
                &event_data,
            )
        })
        .await
        .map_err(|error| UntilDoneStopError::Delivery(error.into()))?
        .map_err(UntilDoneStopError::Delivery)?;
    } else {
        let marker = if session.engine == Engine::Claude {
            let marker_session_id = session.session_id.clone();
            let marker_sessions_dir = sessions_dir.clone();
            Some(
                tokio::task::spawn_blocking(move || {
                    store::ensure_watch_web_user_marker_from(
                        &marker_sessions_dir,
                        &marker_session_id,
                    )
                })
                .await
                .map_err(|error| UntilDoneStopError::Delivery(error.into()))?
                .map_err(UntilDoneStopError::Delivery)?,
            )
        } else {
            None
        };
        send_queued_prompt(QueuedPromptDelivery {
            runtime,
            sessions_dir: sessions_dir.clone(),
            session: session.clone(),
            marker,
            message_id: Some(action_event::new_action_message_id()),
            action_event_kind: Some(store::WatchWebActionEventKind::LaterUntilDone),
            action_event_data: Some(event_data.clone()),
            queued_content: event_text,
            message_content: action_event::LATER_UNTIL_DONE_STOP_MESSAGE.to_owned(),
            queued_attachments: Vec::new(),
            attachment_paths: Vec::new(),
            cleanup_attachments_on_failure: false,
        })
        .await
        .map_err(|error| UntilDoneStopError::Delivery(anyhow::anyhow!(error.message)))?;
    }
    if session.engine == Engine::Claude {
        resolve_pending_questions(&session, &sessions_dir)
            .await
            .map_err(UntilDoneStopError::PendingQuestionResolution)?;
    }
    Ok(())
}

pub(in crate::commands::agent::watch_web) async fn resolve_pending_questions(
    session: &Session,
    sessions_dir: &Path,
) -> Result<()> {
    let pending_question_requests = session
        .pending_permission_request_ids
        .iter()
        .filter(|(agent_key, _)| {
            session
                .pending_permission_agent_ids
                .contains(agent_key.as_str())
        })
        .map(|(agent_key, request_id)| (agent_key.clone(), request_id.clone()))
        .collect::<Vec<_>>();
    let session_id = session.session_id.clone();
    let sessions_dir = sessions_dir.to_path_buf();
    tokio::task::spawn_blocking(move || {
        for (agent_key, request_id) in pending_question_requests {
            let Some(request) =
                store::permission_request_data(&sessions_dir, &session_id, &request_id)?
            else {
                continue;
            };
            if !request.pending || request.tool_name.as_deref() != Some("AskUserQuestion") {
                continue;
            }
            store::resolve_permission_request_with_answers(
                &sessions_dir,
                &session_id,
                &agent_key,
                &request_id,
                &store::PermissionRequestDecision::Deny {
                    message: "The user asked the session to wait in Later.".to_owned(),
                    interrupt: false,
                },
                None,
            )?;
        }
        Ok::<(), anyhow::Error>(())
    })
    .await??;
    Ok(())
}

#[cfg(test)]
#[path = "tests/later_until_done.rs"]
mod tests;
