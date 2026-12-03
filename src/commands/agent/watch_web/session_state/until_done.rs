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
        #[cfg(test)]
        eprintln!("until-done conflict: selected session is ended or sweep-signaled");
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    if session.archived_at.is_some()
        || store::is_session_closed_from(&sessions_dir, id)
            .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?
    {
        #[cfg(test)]
        eprintln!("until-done conflict: selected session is archived or closed");
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    if request_targets.is_empty() {
        return Err(LaterError::with_message(
            StatusCode::BAD_REQUEST,
            "Until done requires at least one target.",
        ));
    }
    let targets = normalize_targets(request_targets)?;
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
    let sibling_session_ids =
        active_sibling_session_ids(state, &sessions_dir, &task.id, id).await?;
    let _session_locks = lock_related_sessions(&sessions_dir, id, &sibling_session_ids).await?;
    let mut locked_session_ids = _session_locks
        .iter()
        .map(|locks| locks.session_id.clone())
        .collect::<Vec<_>>();
    locked_session_ids.sort();
    let mut expected_session_ids = sibling_session_ids.clone();
    expected_session_ids.push(id.to_owned());
    expected_session_ids.sort();
    if locked_session_ids != expected_session_ids {
        #[cfg(test)]
        eprintln!(
            "until-done conflict: lock IDs differ: locked={locked_session_ids:?}, expected={expected_session_ids:?}"
        );
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    let fresh_primary = load_session(state, id).map_err(LaterError::from)?;
    if fresh_primary.status == SessionStatus::Ended
        || fresh_primary.archived_at.is_some()
        || fresh_primary.sweep_signaled
        || store::is_session_closed_from(&sessions_dir, id)
            .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?
    {
        #[cfg(test)]
        eprintln!(
            "until-done conflict: selected session changed: status={:?}, archived={}, sweep-signaled={}",
            fresh_primary.status,
            fresh_primary.archived_at.is_some(),
            fresh_primary.sweep_signaled
        );
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    let refreshed_primary_task_id = load_primary_task_id(state, id).map_err(LaterError::from)?;
    let refreshed_task = state
        .tq_blockers
        .find_task_for_session(id.to_owned(), refreshed_primary_task_id)
        .await
        .map_err(|error| {
            tracing::warn!(%error, session_id = %id, "failed to recheck the selected session's tq task");
            LaterError::new(StatusCode::BAD_GATEWAY)
        })?;
    if refreshed_task.as_ref().map(|current| current.id.as_str()) != Some(task.id.as_str()) {
        #[cfg(test)]
        eprintln!(
            "until-done conflict: selected task changed: before={}, after={:?}",
            task.id,
            refreshed_task.as_ref().map(|current| current.id.as_str())
        );
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    let mut refreshed_sibling_ids =
        active_sibling_session_ids(state, &sessions_dir, &task.id, id).await?;
    refreshed_sibling_ids.sort();
    let mut sibling_session_ids = sibling_session_ids;
    sibling_session_ids.sort();
    if refreshed_sibling_ids != sibling_session_ids {
        #[cfg(test)]
        eprintln!(
            "until-done conflict: sibling IDs changed: before={sibling_session_ids:?}, after={refreshed_sibling_ids:?}"
        );
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    let mut primary_stop_already_sent = false;
    if fresh_primary.engine == Engine::Claude {
        let question_requests = later_until_done::question_request_status(&fresh_primary, &sessions_dir)
            .await
            .map_err(|error| {
                tracing::warn!(%error, session_id = %id, "failed to inspect current AskUserQuestion requests");
                LaterError::new(StatusCode::BAD_GATEWAY)
            })?;
        if matches!(
            question_stop_disposition(&question_requests)?,
            QuestionStopDisposition::AlreadySent
        ) {
            later_until_done::resolve_pending_questions(&fresh_primary, &sessions_dir)
                .await
                .map_err(|error| {
                    tracing::warn!(%error, session_id = %id, "failed to resolve an already-stopped AskUserQuestion");
                    LaterError::new(StatusCode::BAD_GATEWAY)
                })?;
            if sibling_session_ids.is_empty() {
                return Ok(StatusCode::NO_CONTENT);
            }
            primary_stop_already_sent = true;
        }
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
        #[cfg(test)]
        eprintln!(
            "until-done conflict: fresh selected session is ended, archived, sweep-signaled, or closed: status={:?}, archived={}, sweep-signaled={}",
            fresh_session.status,
            fresh_session.archived_at.is_some(),
            fresh_session.sweep_signaled
        );
        rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    if !primary_stop_already_sent && fresh_session.engine == Engine::Claude {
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
            later_until_done::resolve_pending_questions(&fresh_session, &sessions_dir)
                .await
                .map_err(|error| {
                    tracing::warn!(%error, session_id = %id, "failed to resolve an already-stopped AskUserQuestion");
                    LaterError::new(StatusCode::BAD_GATEWAY)
                })?;
            primary_stop_already_sent = true;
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
    let set_at = event_data.set_at;
    if !primary_stop_already_sent
        && let Err(error) =
            (state.until_done_stopper)(fresh_session, sessions_dir.clone(), event_data.clone())
                .await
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
    stop_sibling_sessions(
        state,
        &sessions_dir,
        &task.id,
        &targets,
        &event_data,
        sibling_session_ids,
    )
    .await?;
    tracing::debug!(task_id = %task.id, "added until-done tq task blockers");
    Ok(StatusCode::NO_CONTENT)
}

async fn lock_related_sessions(
    sessions_dir: &std::path::Path,
    selected_session_id: &str,
    sibling_session_ids: &[String],
) -> Result<Vec<super::super::session_id::CurrentSessionLocks>, LaterError> {
    let mut session_ids = sibling_session_ids.to_vec();
    session_ids.push(selected_session_id.to_owned());
    session_ids.sort();
    session_ids.dedup();
    let mut locks = Vec::with_capacity(session_ids.len());
    for session_id in session_ids {
        let session_locks =
            super::super::session_id::lock_current_action_and_delivery(sessions_dir, &session_id)
                .await
                .map_err(|error| {
                    if super::super::is_invalid_session_id_error(&error) {
                        LaterError::new(StatusCode::NOT_FOUND)
                    } else {
                        LaterError::new(StatusCode::INTERNAL_SERVER_ERROR)
                    }
                })?;
        if locks
            .iter()
            .any(|existing: &super::super::session_id::CurrentSessionLocks| {
                existing.session_id == session_locks.session_id
            })
        {
            continue;
        }
        locks.push(session_locks);
    }
    Ok(locks)
}

async fn active_sibling_session_ids(
    state: &SessionStateStore,
    sessions_dir: &std::path::Path,
    task_id: &str,
    selected_session_id: &str,
) -> Result<Vec<String>, LaterError> {
    let sessions_dir = sessions_dir.to_owned();
    let (sessions, states, closed_session_ids) = tokio::task::spawn_blocking(move || {
        let read_store = store::WatchWebReadStore::open(&sessions_dir);
        Ok::<_, anyhow::Error>((
            read_store.list_all_sessions()?,
            read_store.watch_web_session_states()?,
            read_store.closed_session_ids()?,
        ))
    })
    .await
    .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?
    .map_err(|error| {
        tracing::warn!(%error, "failed to load sessions linked to the until-done task");
        LaterError::new(StatusCode::INTERNAL_SERVER_ERROR)
    })?;
    let active_sessions = sessions
        .into_iter()
        .filter(|session| {
            session.status != SessionStatus::Ended
                && !session.sweep_signaled
                && !closed_session_ids.contains(&session.session_id)
        })
        .collect::<Vec<_>>();
    let Some(enrichment) = &state.enrichment else {
        return Ok(Vec::new());
    };
    let metadata = enrichment.task_metadata(&active_sessions).await;
    Ok(super::super::until_done::sessions_for_task(
        task_id,
        &active_sessions,
        &states,
        &metadata.links,
    )
    .into_iter()
    .filter(|session_id| session_id != selected_session_id)
    .collect())
}

async fn stop_sibling_sessions(
    state: &SessionStateStore,
    sessions_dir: &std::path::Path,
    task_id: &str,
    targets: &[String],
    event_data: &store::WatchWebActionEventData,
    sibling_session_ids: Vec<String>,
) -> Result<(), LaterError> {
    let previous_states = store::watch_web_session_states_from(sessions_dir)
        .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?
        .into_iter()
        .map(|saved| (saved.session_id.clone(), saved))
        .collect::<std::collections::HashMap<_, _>>();
    let mut first_error = None;
    for sibling_id in sibling_session_ids {
        let result = stop_sibling_session(
            state,
            sessions_dir,
            task_id,
            targets,
            event_data,
            &sibling_id,
            previous_states.get(&sibling_id),
        )
        .await;
        if first_error.is_none() {
            first_error = result.err();
        }
    }
    first_error.map_or(Ok(()), Err)
}

async fn stop_sibling_session(
    state: &SessionStateStore,
    sessions_dir: &std::path::Path,
    task_id: &str,
    targets: &[String],
    event_data: &store::WatchWebActionEventData,
    sibling_id: &str,
    previous_state: Option<&store::WatchWebSessionState>,
) -> Result<(), LaterError> {
    let is_closed = store::is_session_closed_from(sessions_dir, sibling_id)
        .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?;
    let session = match load_session(state, sibling_id) {
        Ok(session)
            if session.status != SessionStatus::Ended
                && session.archived_at.is_none()
                && !session.sweep_signaled
                && !is_closed =>
        {
            session
        }
        Ok(_) => return Ok(()),
        Err(status) => return Err(LaterError::from(status)),
    };
    save_later_after_until_done(state, sibling_id, task_id, targets, session.updated_at)
        .map_err(LaterError::from)?;
    if session.engine == Engine::Claude {
        let question_requests = later_until_done::question_request_status(&session, sessions_dir)
            .await
            .map_err(|error| {
                tracing::warn!(%error, session_id = %sibling_id, "failed to inspect sibling AskUserQuestion requests");
                restore_later_state(sessions_dir, sibling_id, previous_state);
                LaterError::new(StatusCode::BAD_GATEWAY)
            })?;
        match question_stop_disposition(&question_requests) {
            Ok(QuestionStopDisposition::Proceed) => {}
            Ok(QuestionStopDisposition::AlreadySent) => {
                later_until_done::resolve_pending_questions(&session, sessions_dir)
                    .await
                    .map_err(|error| {
                        tracing::warn!(%error, session_id = %sibling_id, "failed to resolve an already-stopped sibling AskUserQuestion");
                        restore_later_state(sessions_dir, sibling_id, previous_state);
                        LaterError::new(StatusCode::BAD_GATEWAY)
                    })?;
                return super::clear_until_done_needs_action(state, sibling_id)
                    .map_err(LaterError::from);
            }
            Err(error) => {
                restore_later_state(sessions_dir, sibling_id, previous_state);
                return Err(error);
            }
        }
    }
    if let Err(error) =
        (state.until_done_stopper)(session, sessions_dir.to_owned(), event_data.clone()).await
    {
        tracing::warn!(%error, session_id = %sibling_id, "failed to stop a sibling session for Later until-done");
        if let super::UntilDoneStopError::Committed(_) = error {
            if let Some(enrichment) = &state.enrichment {
                enrichment.seed_blockers_for_task(task_id, targets).await;
            }
        } else {
            restore_later_state(sessions_dir, sibling_id, previous_state);
        }
        return Err(LaterError::new(StatusCode::BAD_GATEWAY));
    }
    super::clear_until_done_needs_action(state, sibling_id).map_err(LaterError::from)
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
        #[cfg(test)]
        eprintln!("until-done conflict: question request was already resolved without a sent stop");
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
