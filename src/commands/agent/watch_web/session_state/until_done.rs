use std::collections::HashSet;

use axum::http::StatusCode;
use chrono::DateTime;

use super::blockers::{is_until_done_target, load_primary_task_id, targets_contain_task};
use super::{LaterError, SessionStateStore, load_session};
use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, Session, SessionStatus};
use crate::commands::agent::watch_web::actions::later_until_done;

enum QuestionStopDisposition {
    Proceed,
    AlreadySent,
}

pub(super) async fn set_later(
    state: &SessionStateStore,
    session: Session,
    id: &str,
    request_targets: &[String],
) -> Result<StatusCode, LaterError> {
    let sessions_dir = sessions_dir(state)?;
    if session.status == SessionStatus::Ended || session.sweep_signaled {
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    if session.archived_at.is_some()
        || store::is_session_closed_from(&sessions_dir, id)
            .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?
    {
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    if request_targets.is_empty() {
        return Err(LaterError::with_message(
            StatusCode::BAD_REQUEST,
            "Until done requires at least one target.",
        ));
    }
    let targets = normalize_targets(request_targets)?;
    if session.engine == Engine::Claude {
        let question_requests = later_until_done::question_request_status(
            &session,
            &sessions_dir,
        )
        .await
        .map_err(|error| {
            tracing::warn!(%error, session_id = %id, "failed to inspect current AskUserQuestion requests");
            LaterError::new(StatusCode::BAD_GATEWAY)
        })?;
        if matches!(
            question_stop_disposition(&question_requests)?,
            QuestionStopDisposition::AlreadySent
        ) {
            later_until_done::resolve_pending_questions(&session, &sessions_dir)
                .await
                .map_err(|error| {
                    tracing::warn!(%error, session_id = %id, "failed to resolve an already-stopped AskUserQuestion");
                    LaterError::new(StatusCode::BAD_GATEWAY)
                })?;
            return Ok(StatusCode::NO_CONTENT);
        }
    }
    let primary_task_id = load_primary_task_id(state, id).map_err(LaterError::from)?;
    let task = state
        .tq_blockers
        .find_task_for_session(id.to_owned(), primary_task_id)
        .await
        .map_err(|error| {
            tracing::warn!(%error, session = %id, "failed to find the session's primary tq task");
            LaterError::new(StatusCode::BAD_GATEWAY)
        })?
        .ok_or_else(|| {
            LaterError::with_message(
                StatusCode::BAD_REQUEST,
                "Session is not linked to a tq task.",
            )
        })?;
    if targets_contain_task(&targets, &task) {
        return Err(LaterError::with_message(
            StatusCode::BAD_REQUEST,
            "A tq task cannot block itself.",
        ));
    }

    let previous_state = store::watch_web_session_states_from(&sessions_dir)
        .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?
        .into_iter()
        .find(|saved| saved.session_id == id);
    let blocker_addition = state
        .tq_blockers
        .add_blockers(task.id.clone(), targets.clone())
        .await
        .map_err(|error| {
            tracing::warn!(%error, session_id = %id, "failed to add until-done blockers");
            LaterError::new(StatusCode::BAD_GATEWAY)
        })?;
    let newly_added_targets = blocker_addition.newly_added_targets;
    let targets = blocker_addition.targets;
    let event_targets = match state
        .tq_blockers
        .resolve_targets(task.id.clone(), targets.clone())
        .await
    {
        Ok(targets) => targets,
        Err(error) => {
            tracing::warn!(%error, session_id = %id, "failed to resolve until-done target metadata");
            rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
            return Err(LaterError::new(StatusCode::BAD_GATEWAY));
        }
    };
    let fresh_session = match load_session(state, id) {
        Ok(session) => session,
        Err(status) => {
            restore_later_state(&sessions_dir, id, previous_state.as_ref());
            rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
            return Err(LaterError::from(status));
        }
    };
    if fresh_session.archived_at.is_some()
        || fresh_session.status == SessionStatus::Ended
        || fresh_session.sweep_signaled
        || store::is_session_closed_from(&sessions_dir, id)
            .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?
    {
        rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    if fresh_session.engine == Engine::Claude {
        let question_requests = match later_until_done::question_request_status(
            &fresh_session,
            &sessions_dir,
        )
        .await
        {
            Ok(request_ids) => request_ids,
            Err(error) => {
                tracing::warn!(%error, session_id = %id, "failed to inspect current AskUserQuestion requests");
                rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
                return Err(LaterError::new(StatusCode::BAD_GATEWAY));
            }
        };
        let disposition = match question_stop_disposition(&question_requests) {
            Ok(disposition) => disposition,
            Err(error) => {
                rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
                return Err(error);
            }
        };
        if matches!(disposition, QuestionStopDisposition::AlreadySent) {
            rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
            later_until_done::resolve_pending_questions(&fresh_session, &sessions_dir)
                .await
                .map_err(|error| {
                    tracing::warn!(%error, session_id = %id, "failed to resolve an already-stopped AskUserQuestion");
                    LaterError::new(StatusCode::BAD_GATEWAY)
                })?;
            return Ok(StatusCode::NO_CONTENT);
        }
    }
    if let Err(status) =
        save_later_after_until_done(state, id, &task.id, &targets, fresh_session.updated_at)
    {
        rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
        return Err(LaterError::from(status));
    }

    let event_data = store::WatchWebActionEventData {
        targets: event_targets,
        set_at: state.clock.now(),
        attempted_question_request_ids: Vec::new(),
        sent_question_request_ids: Vec::new(),
        recorded_without_delivery: false,
    };
    if let Err(error) =
        (state.until_done_stopper)(fresh_session, sessions_dir.clone(), event_data).await
    {
        tracing::warn!(%error, session_id = %id, "failed to complete the Later until-done stop action");
        if let super::UntilDoneStopError::Committed(_) = error {
            if let Some(enrichment) = &state.enrichment {
                enrichment.seed_blockers_for_task(&task.id, &targets).await;
            }
        } else {
            restore_later_state(&sessions_dir, id, previous_state.as_ref());
            rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
        }
        return Err(LaterError::new(StatusCode::BAD_GATEWAY));
    }
    if let Some(enrichment) = &state.enrichment {
        enrichment.seed_blockers_for_task(&task.id, &targets).await;
    }
    super::clear_until_done_needs_action(state, id).map_err(LaterError::from)?;
    tracing::debug!(task_id = %task.id, "added until-done tq task blockers");
    Ok(StatusCode::NO_CONTENT)
}

fn normalize_targets(targets: &[String]) -> Result<Vec<String>, LaterError> {
    let mut normalized = Vec::with_capacity(targets.len());
    let mut seen = HashSet::with_capacity(targets.len());
    for target in targets {
        let target = target.trim();
        if !is_until_done_target(target) {
            return Err(LaterError::with_message(
                StatusCode::BAD_REQUEST,
                "Each target must be a tq task ID or number, or a canonical GitHub issue or pull request URL.",
            ));
        }
        if seen.insert(target) {
            normalized.push(target.to_owned());
        }
    }
    Ok(normalized)
}

fn question_stop_disposition(
    requests: &later_until_done::QuestionRequestStatus,
) -> Result<QuestionStopDisposition, LaterError> {
    if requests.requests.is_empty() {
        return Ok(QuestionStopDisposition::Proceed);
    }
    if requests
        .requests
        .iter()
        .any(|(request_id, pending)| !pending && !requests.sent_request_ids.contains(request_id))
    {
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    if requests
        .requests
        .iter()
        .all(|(request_id, _)| requests.sent_request_ids.contains(request_id))
    {
        return Ok(QuestionStopDisposition::AlreadySent);
    }
    Ok(QuestionStopDisposition::Proceed)
}

fn sessions_dir(state: &SessionStateStore) -> Result<std::path::PathBuf, LaterError> {
    match &state.sessions_dir {
        Some(dir) => Ok(dir.clone()),
        None => {
            store::sessions_dir().map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))
        }
    }
}

fn save_later_after_until_done(
    state: &SessionStateStore,
    id: &str,
    task_id: &str,
    targets: &[String],
    activity_snapshot: DateTime<chrono::Utc>,
) -> Result<(), StatusCode> {
    let updated = if let Some(dir) = &state.sessions_dir {
        store::set_watch_web_later_after_until_done_in(dir, id, task_id, targets, activity_snapshot)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    } else {
        store::set_watch_web_later_after_until_done(id, task_id, targets, activity_snapshot)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    };
    updated.then_some(()).ok_or(StatusCode::NOT_FOUND)
}

fn restore_later_state(
    sessions_dir: &std::path::Path,
    id: &str,
    previous_state: Option<&store::WatchWebSessionState>,
) {
    if let Err(error) = store::restore_watch_web_later_in(sessions_dir, id, previous_state) {
        tracing::warn!(%error, session_id = %id, "failed to restore Later state after stop-message delivery failed");
    }
}

async fn rollback_until_done_blockers(
    state: &SessionStateStore,
    task_id: &str,
    targets: &[String],
) {
    if targets.is_empty() {
        return;
    }
    if let Err(error) = state
        .tq_blockers
        .remove_blockers(task_id.to_owned(), targets.to_vec())
        .await
    {
        tracing::warn!(%error, task_id, "failed to remove until-done blockers after Later setup failed");
    }
}
