use std::collections::HashSet;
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

type PendingQuestionRequest = (String, String, bool);

pub(in crate::commands::agent::watch_web) struct QuestionRequestStatus {
    pub(in crate::commands::agent::watch_web) requests: Vec<(String, bool)>,
    pub(in crate::commands::agent::watch_web) sent_request_ids: HashSet<String>,
}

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
    mut event_data: store::WatchWebActionEventData,
    runtime: Arc<dyn ActionRuntime>,
) -> Result<(), UntilDoneStopError> {
    if session.sweep_signaled || session.status == SessionStatus::Ended {
        return Err(UntilDoneStopError::Delivery(anyhow::anyhow!(
            "session is being stopped or has ended"
        )));
    }
    let pending_questions = if session.engine == Engine::Claude {
        pending_question_requests(&session, &sessions_dir)
            .await
            .map_err(UntilDoneStopError::Delivery)?
    } else {
        Vec::new()
    };
    let question_request_ids: Vec<String> = pending_questions
        .iter()
        .map(|(_, request_id, _)| request_id.clone())
        .collect();
    event_data.attempted_question_request_ids = question_request_ids.clone();
    let event_text = action_event::later_until_done_event_text(&event_data);
    if !matches!(
        session.status,
        SessionStatus::Running | SessionStatus::WaitingInput
    ) {
        let mut event_data = event_data;
        event_data.recorded_without_delivery = true;
        let previously_recorded_request_ids =
            store::watch_web_later_until_done_events_from(&sessions_dir, &session.session_id)
                .map_err(UntilDoneStopError::Delivery)?
                .into_iter()
                .filter(|event| event.recorded_without_delivery)
                .flat_map(|event| event.attempted_question_request_ids)
                .collect::<std::collections::HashSet<_>>();
        event_data
            .attempted_question_request_ids
            .retain(|request_id| !previously_recorded_request_ids.contains(request_id));
        if pending_questions.is_empty() || !event_data.attempted_question_request_ids.is_empty() {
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
        }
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
        let message_id = action_event::new_action_message_id();
        let message_id = send_queued_prompt(QueuedPromptDelivery {
            runtime,
            sessions_dir: sessions_dir.clone(),
            session: session.clone(),
            marker,
            message_id: Some(message_id),
            action_event_kind: Some(store::WatchWebActionEventKind::LaterUntilDone),
            action_event_data: Some(store::WatchWebPromptEventData::LaterUntilDone(
                event_data.clone(),
            )),
            queued_content: event_text,
            message_content: action_event::LATER_UNTIL_DONE_STOP_MESSAGE.to_owned(),
            queued_attachments: Vec::new(),
            attachment_paths: Vec::new(),
            cleanup_attachments_on_failure: false,
        })
        .await
        .map_err(|error| UntilDoneStopError::Delivery(anyhow::anyhow!(error.message)))?;

        if !pending_questions.is_empty() {
            let mut delivered_event_data = event_data;
            delivered_event_data.sent_question_request_ids = question_request_ids;
            let delivered_session_id = session.session_id.clone();
            let delivered_sessions_dir = sessions_dir.clone();
            match tokio::task::spawn_blocking(move || {
                store::record_watch_web_later_until_done_event_delivery_from(
                    &delivered_sessions_dir,
                    &delivered_session_id,
                    &message_id,
                    &delivered_event_data,
                )
            })
            .await
            {
                Ok(Ok(())) => {}
                Ok(Err(error)) => tracing::warn!(
                    %error,
                    session_id = %session.session_id,
                    "failed to record delivered Later question request IDs"
                ),
                Err(error) => tracing::warn!(
                    %error,
                    session_id = %session.session_id,
                    "failed to record delivered Later question request IDs"
                ),
            }
        }
    }
    if session.engine == Engine::Claude && !pending_questions.is_empty() {
        resolve_question_requests(&session, &sessions_dir, pending_questions)
            .await
            .map_err(UntilDoneStopError::Committed)?;
    }
    Ok(())
}

pub(in crate::commands::agent::watch_web) async fn resolve_pending_questions(
    session: &Session,
    sessions_dir: &Path,
) -> Result<()> {
    let pending_questions = pending_question_requests(session, sessions_dir).await?;
    resolve_question_requests(session, sessions_dir, pending_questions).await
}

pub(in crate::commands::agent::watch_web) async fn question_request_status(
    session: &Session,
    sessions_dir: &Path,
) -> Result<QuestionRequestStatus> {
    let mut requests = question_requests(session, sessions_dir, false)
        .await?
        .into_iter()
        .map(|(_, request_id, pending)| (request_id, pending))
        .collect::<Vec<_>>();
    let has_current_permission_requests = session
        .pending_permission_request_ids
        .keys()
        .any(|agent_key| session.pending_permission_agent_ids.contains(agent_key));
    if !has_current_permission_requests {
        return Ok(QuestionRequestStatus {
            requests,
            sent_request_ids: HashSet::new(),
        });
    }
    let event_dir = sessions_dir.to_path_buf();
    let session_id = session.session_id.clone();
    let events = tokio::task::spawn_blocking(move || {
        store::watch_web_later_until_done_events_from(&event_dir, &session_id)
    })
    .await??;
    let sent_request_ids = events
        .iter()
        .flat_map(|event| event.sent_question_request_ids.iter().cloned())
        .collect::<HashSet<_>>();
    let recorded_request_ids = events
        .iter()
        .flat_map(|event| {
            event
                .attempted_question_request_ids
                .iter()
                .chain(&event.sent_question_request_ids)
                .cloned()
        })
        .collect::<HashSet<_>>();
    let mut known_request_ids = requests
        .iter()
        .map(|(request_id, _)| request_id.clone())
        .collect::<HashSet<_>>();
    for (agent_key, request_id) in &session.pending_permission_request_ids {
        if session
            .pending_permission_agent_ids
            .contains(agent_key.as_str())
            && recorded_request_ids.contains(request_id)
            && known_request_ids.insert(request_id.clone())
        {
            requests.push((request_id.clone(), false));
        }
    }
    Ok(QuestionRequestStatus {
        requests,
        sent_request_ids,
    })
}

async fn pending_question_requests(
    session: &Session,
    sessions_dir: &Path,
) -> Result<Vec<PendingQuestionRequest>> {
    question_requests(session, sessions_dir, true).await
}

async fn question_requests(
    session: &Session,
    sessions_dir: &Path,
    pending_only: bool,
) -> Result<Vec<PendingQuestionRequest>> {
    let pending_permission_requests = session
        .pending_permission_request_ids
        .iter()
        .filter(|(agent_key, _)| {
            session
                .pending_permission_agent_ids
                .contains(agent_key.as_str())
        })
        .map(|(agent_key, request_id)| (agent_key.clone(), request_id.clone()))
        .collect::<Vec<_>>();
    if pending_permission_requests.is_empty() {
        return Ok(Vec::new());
    }
    let session_id = session.session_id.clone();
    let sessions_dir = sessions_dir.to_path_buf();
    tokio::task::spawn_blocking(move || -> Result<Vec<PendingQuestionRequest>> {
        let mut pending_questions = Vec::new();
        let requests = store::permission_request_data_for_agents(
            &sessions_dir,
            &session_id,
            &pending_permission_requests,
        )?;
        for ((agent_key, request_id), request) in
            pending_permission_requests.into_iter().zip(requests)
        {
            let Some(request) = request else {
                continue;
            };
            if request.tool_name.as_deref() != Some("AskUserQuestion")
                || (pending_only && !request.pending)
            {
                continue;
            }
            pending_questions.push((agent_key, request_id, request.pending));
        }
        Ok(pending_questions)
    })
    .await?
}

async fn resolve_question_requests(
    session: &Session,
    sessions_dir: &Path,
    pending_questions: Vec<PendingQuestionRequest>,
) -> Result<()> {
    let session_id = session.session_id.clone();
    let sessions_dir = sessions_dir.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let requests = pending_questions
            .into_iter()
            .map(|(agent_key, request_id, _)| (agent_key, request_id))
            .collect::<Vec<_>>();
        store::resolve_permission_requests_with_answers(
            &sessions_dir,
            &session_id,
            &requests,
            &store::PermissionRequestDecision::Deny {
                message: "The user asked the session to wait in Later.".to_owned(),
                interrupt: false,
            },
            None,
        )
    })
    .await??;
    Ok(())
}

#[cfg(test)]
#[path = "tests/later_until_done.rs"]
mod tests;
