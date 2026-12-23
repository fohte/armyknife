use std::collections::HashSet;

use axum::http::StatusCode;
use chrono::DateTime;

use super::blockers::{
    BlockerAddition, is_until_done_target, load_primary_task_id, targets_contain_task,
};
use super::{LaterError, SessionStateStore, load_session};
use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, Session, SessionStatus};
use crate::commands::agent::watch_web::actions::later_until_done;
use crate::commands::agent::watch_web::approvals::{self, CheckError};

mod siblings;

#[derive(Clone, Copy)]
pub(super) enum QuestionStopDisposition {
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
    if !is_active(&session)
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
    let approval_views = approvals::check(state.enrichment.as_ref(), &targets)
        .await
        .map_err(|error| match error {
            CheckError::NotAPullRequest => LaterError::with_message(
                StatusCode::BAD_REQUEST,
                "An approval target must name an existing pull request.",
            ),
            CheckError::Unavailable => LaterError::with_message(
                StatusCode::BAD_GATEWAY,
                "Could not get the pull request's state from GitHub.",
            ),
        })?;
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

    let task_lock_dir = sessions_dir.clone();
    let task_lock_id = task.id.clone();
    let _task_lock = tokio::task::spawn_blocking(move || {
        store::lock_watch_web_until_done_task_from(&task_lock_dir, &task_lock_id)
    })
    .await
    .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?
    .map_err(|error| {
        tracing::warn!(%error, task_id = %task.id, "failed to lock until-done task updates");
        LaterError::new(StatusCode::INTERNAL_SERVER_ERROR)
    })?;

    let sibling_session_ids =
        siblings::active_sibling_session_ids(state, &sessions_dir, &task.id, id).await?;
    siblings::preflight_sibling_sessions(state, &sessions_dir, &sibling_session_ids).await?;

    let refreshed_primary_task_id = load_primary_task_id(state, id).map_err(LaterError::from)?;
    let refreshed_task = state
        .tq_blockers
        .find_task_for_session(id.to_owned(), refreshed_primary_task_id.clone())
        .await
        .map_err(|error| {
            tracing::warn!(%error, session_id = %id, "failed to recheck the selected session's tq task");
            LaterError::new(StatusCode::BAD_GATEWAY)
        })?;
    if refreshed_task.as_ref().map(|current| current.id.as_str()) != Some(task.id.as_str()) {
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    let mut refreshed_sibling_ids =
        siblings::active_sibling_session_ids(state, &sessions_dir, &task.id, id).await?;
    refreshed_sibling_ids.sort();
    let mut expected_sibling_ids = sibling_session_ids.clone();
    expected_sibling_ids.sort();
    if refreshed_sibling_ids != expected_sibling_ids {
        return Err(LaterError::new(StatusCode::CONFLICT));
    }

    let primary_locks = super::super::session_id::lock_current_action_and_delivery(
        &sessions_dir,
        id,
        &state.session_action_locks,
    )
    .await
    .map_err(|error| {
        if super::super::is_invalid_session_id_error(&error) {
            LaterError::new(StatusCode::NOT_FOUND)
        } else {
            LaterError::new(StatusCode::INTERNAL_SERVER_ERROR)
        }
    })?;
    if primary_locks.session_id != id {
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    if load_primary_task_id(state, id).map_err(LaterError::from)? != refreshed_primary_task_id {
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    let fresh_primary = load_session(state, id).map_err(LaterError::from)?;
    if !is_active(&fresh_primary)
        || store::is_session_closed_from(&sessions_dir, id)
            .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?
    {
        return Err(LaterError::new(StatusCode::CONFLICT));
    }

    let previous_state = store::watch_web_session_state_from(&sessions_dir, id)
        .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?;
    let mut primary_stop_already_sent = false;
    if fresh_primary.engine == Engine::Claude {
        let question_requests = later_until_done::question_request_status(&fresh_primary, &sessions_dir)
            .await
            .map_err(|error| {
                tracing::warn!(%error, session_id = %id, "failed to inspect current AskUserQuestion requests");
                LaterError::new(StatusCode::BAD_GATEWAY)
            })?;
        let stop_disposition = question_stop_disposition(&question_requests)?;
        let primary_question_already_sent =
            matches!(stop_disposition, QuestionStopDisposition::AlreadySent)
                && !siblings::requires_fresh_stop_message(fresh_primary.status);
        if primary_question_already_sent
            && sibling_session_ids.is_empty()
            && previous_state.as_ref().is_some_and(|saved| {
                saved.until_done_task_id.as_deref() == Some(task.id.as_str())
                    && saved.until_done_targets.as_deref() == Some(targets.as_slice())
            })
        {
            later_until_done::resolve_pending_questions(&fresh_primary, &sessions_dir)
                .await
                .map_err(|error| {
                    tracing::warn!(%error, session_id = %id, "failed to resolve an already-stopped AskUserQuestion");
                    LaterError::new(StatusCode::BAD_GATEWAY)
                })?;
            // A cached view can hold changes requested before this registration.
            if let Some(enrichment) = &state.enrichment {
                enrichment.seed_approvals(&task.id, approval_views);
            }
            // Registering again moves the time changes requested are counted from.
            save_later_after_until_done(state, id, &task.id, &targets, fresh_primary.updated_at)
                .map_err(LaterError::from)?;
            super::clear_until_done_needs_action(state, id).map_err(LaterError::from)?;
            return Ok(StatusCode::NO_CONTENT);
        }
        primary_stop_already_sent = primary_question_already_sent;
    }

    // tq clears a blocker on merge or close only, so an approval target added
    // as one would keep the task blocked after the approval.
    let (approval_targets, blocker_targets): (Vec<_>, Vec<_>) = targets
        .iter()
        .cloned()
        .partition(|target| approvals::parse(target).is_some());
    let blocker_addition = if blocker_targets.is_empty() {
        BlockerAddition {
            targets: Vec::new(),
            newly_added_targets: Vec::new(),
        }
    } else {
        state
            .tq_blockers
            .add_blockers(task.id.clone(), blocker_targets)
            .await
            .map_err(|error| {
                tracing::warn!(%error, session_id = %id, "failed to add until-done blockers");
                LaterError::new(StatusCode::BAD_GATEWAY)
            })?
    };
    let newly_added_targets = blocker_addition.newly_added_targets;
    let blocker_targets = blocker_addition.targets;
    let blocker_event_targets = if blocker_targets.is_empty() {
        Vec::new()
    } else {
        match state
            .tq_blockers
            .resolve_targets(task.id.clone(), blocker_targets.clone())
            .await
        {
            Ok(targets) => targets,
            Err(error) => {
                tracing::warn!(%error, session_id = %id, "failed to resolve until-done target metadata");
                rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
                return Err(LaterError::new(StatusCode::BAD_GATEWAY));
            }
        }
    };
    let event_targets = approvals::in_request_order(
        &targets,
        approvals::wait_targets(&approval_views, &approval_targets),
        blocker_event_targets,
    );
    let targets = approvals::in_request_order(&targets, approval_targets, blocker_targets);
    let fresh_session = match load_session(state, id) {
        Ok(session) => session,
        Err(status) => {
            restore_later_state(&sessions_dir, id, previous_state.as_ref());
            rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
            return Err(LaterError::from(status));
        }
    };
    let closed = match store::is_session_closed_from(&sessions_dir, id) {
        Ok(closed) => closed,
        Err(_) => {
            rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
            return Err(LaterError::new(StatusCode::INTERNAL_SERVER_ERROR));
        }
    };
    if !is_active(&fresh_session) || closed {
        rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
        return Err(LaterError::new(StatusCode::CONFLICT));
    }
    let mut primary_question_request_ids = Vec::new();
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
        primary_question_request_ids = question_request_ids(&question_requests);
        let disposition = match question_stop_disposition(&question_requests) {
            Ok(disposition) => disposition,
            Err(error) => {
                rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
                return Err(error);
            }
        };
        if !primary_question_request_ids.is_empty()
            && matches!(disposition, QuestionStopDisposition::Proceed)
        {
            primary_stop_already_sent = false;
        }
        if matches!(disposition, QuestionStopDisposition::AlreadySent) {
            if let Err(error) =
                later_until_done::resolve_pending_questions(&fresh_session, &sessions_dir).await
            {
                tracing::warn!(%error, session_id = %id, "failed to resolve an already-stopped AskUserQuestion");
                rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
                return Err(LaterError::new(StatusCode::BAD_GATEWAY));
            }
            primary_stop_already_sent = true;
        }
    }
    let primary_requires_fresh_stop = siblings::requires_fresh_stop_message(fresh_session.status);
    if primary_requires_fresh_stop {
        primary_stop_already_sent = false;
    }

    if !primary_stop_already_sent && !primary_requires_fresh_stop {
        match siblings::has_matching_stop_message(
            &sessions_dir,
            id,
            &task.id,
            &targets,
            previous_state.as_ref(),
            &event_targets,
            &primary_question_request_ids,
        )
        .await
        {
            Ok(true) => primary_stop_already_sent = true,
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(%error, session_id = %id, "failed to check for a previous Later stop message");
                rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
                return Err(LaterError::new(StatusCode::INTERNAL_SERVER_ERROR));
            }
        }
    }
    // Before the wait is saved, so that whoever sees it finds these states.
    if let Some(enrichment) = &state.enrichment {
        enrichment.seed_approvals(&task.id, approval_views);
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
    let mut committed_primary_stop_error = false;
    if !primary_stop_already_sent
        && let Err(error) =
            (state.until_done_stopper)(fresh_session, sessions_dir.clone(), event_data.clone())
                .await
    {
        tracing::warn!(%error, session_id = %id, "failed to complete the Later until-done stop action");
        match error {
            super::UntilDoneStopError::Committed(_) => {
                committed_primary_stop_error = true;
            }
            super::UntilDoneStopError::Delivery(_) => {
                restore_later_state(&sessions_dir, id, previous_state.as_ref());
                rollback_until_done_blockers(state, &task.id, &newly_added_targets).await;
                return Err(LaterError::new(StatusCode::BAD_GATEWAY));
            }
        }
    }
    if let Some(enrichment) = &state.enrichment {
        enrichment.seed_blockers_for_task(&task.id, &targets).await;
    }
    super::clear_until_done_needs_action(state, id).map_err(LaterError::from)?;
    drop(primary_locks);

    siblings::stop_sibling_sessions(
        state,
        &sessions_dir,
        &task.id,
        &targets,
        &event_data,
        refreshed_sibling_ids,
    )
    .await;
    tracing::debug!(task_id = %task.id, "added until-done tq task blockers");
    if committed_primary_stop_error {
        return Err(LaterError::new(StatusCode::BAD_GATEWAY));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(super) fn is_active(session: &Session) -> bool {
    session.status != SessionStatus::Ended
        && session.archived_at.is_none()
        && !session.sweep_signaled
}

fn normalize_targets(targets: &[String]) -> Result<Vec<String>, LaterError> {
    let mut normalized = Vec::with_capacity(targets.len());
    let mut seen = HashSet::with_capacity(targets.len());
    for target in targets {
        let target = target.trim();
        if !is_until_done_target(target) && approvals::parse(target).is_none() {
            return Err(LaterError::with_message(
                StatusCode::BAD_REQUEST,
                "Each target must be a tq task ID or number, a canonical GitHub issue or pull request URL, or `approved:` followed by a pull request URL.",
            ));
        }
        if seen.insert(target) {
            normalized.push(target.to_owned());
        }
    }
    Ok(normalized)
}

pub(super) fn question_stop_disposition(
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

pub(super) fn question_request_ids(
    requests: &later_until_done::QuestionRequestStatus,
) -> Vec<String> {
    requests
        .requests
        .iter()
        .map(|(request_id, _)| request_id.clone())
        .collect()
}

fn sessions_dir(state: &SessionStateStore) -> Result<std::path::PathBuf, LaterError> {
    match &state.sessions_dir {
        Some(dir) => Ok(dir.clone()),
        None => {
            store::sessions_dir().map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))
        }
    }
}

pub(super) fn save_later_after_until_done(
    state: &SessionStateStore,
    id: &str,
    task_id: &str,
    targets: &[String],
    activity_snapshot: DateTime<chrono::Utc>,
) -> Result<(), StatusCode> {
    let registered_at = state.clock.now();
    let updated = if let Some(dir) = &state.sessions_dir {
        store::set_watch_web_later_after_until_done_in(
            dir,
            id,
            task_id,
            targets,
            activity_snapshot,
            registered_at,
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    } else {
        store::set_watch_web_later_after_until_done(
            id,
            task_id,
            targets,
            activity_snapshot,
            registered_at,
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    };
    updated.then_some(()).ok_or(StatusCode::NOT_FOUND)
}

pub(super) fn restore_later_state(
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
