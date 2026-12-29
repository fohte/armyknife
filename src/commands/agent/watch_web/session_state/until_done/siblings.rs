use std::path::Path;

use axum::http::StatusCode;

use super::{
    QuestionStopDisposition, is_active, question_request_ids, question_stop_disposition,
    restore_later_state, save_later_after_until_done,
};
use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, SessionStatus};
use crate::commands::agent::watch_web::actions::later_until_done;
use crate::commands::agent::watch_web::session_state::{
    LaterError, SessionStateStore, load_session,
};

pub(super) async fn active_sibling_session_ids(
    state: &SessionStateStore,
    sessions_dir: &Path,
    task_id: &str,
    selected_session_id: &str,
) -> Result<Vec<String>, LaterError> {
    let sessions_dir = sessions_dir.to_owned();
    let read_store = state.read_store.clone();
    let (sessions, states, closed_session_ids) = tokio::task::spawn_blocking(move || {
        let read_store =
            read_store.unwrap_or_else(|| store::WatchWebReadStore::open(&sessions_dir));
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
        .filter(|session| is_active(session) && !closed_session_ids.contains(&session.session_id))
        .map(|session| session.as_ref().clone())
        .collect::<Vec<_>>();
    let Some(enrichment) = &state.enrichment else {
        return Ok(Vec::new());
    };
    let candidate_sessions = active_sessions
        .iter()
        .filter(|session| session.session_id != selected_session_id)
        .cloned()
        .collect::<Vec<_>>();
    let metadata = enrichment
        .task_metadata_for_wait(&candidate_sessions, task_id)
        .await
        .map_err(|error| {
            tracing::warn!(%error, task_id, "failed to refresh task links before stopping linked sessions");
            LaterError::new(StatusCode::BAD_GATEWAY)
        })?;
    let mut sibling_ids = super::super::super::until_done::sessions_for_task(
        task_id,
        &active_sessions,
        &states,
        &metadata.links,
    )
    .into_iter()
    .filter(|session_id| session_id != selected_session_id)
    .collect::<Vec<_>>();
    sibling_ids.sort();
    sibling_ids.dedup();
    Ok(sibling_ids)
}

pub(super) async fn preflight_sibling_sessions(
    state: &SessionStateStore,
    sessions_dir: &Path,
    sibling_session_ids: &[String],
) -> Result<(), LaterError> {
    for sibling_id in sibling_session_ids {
        let locks = lock_session(sessions_dir, sibling_id, &state.session_action_locks).await?;
        let id = &locks.session_id;
        let closed = store::is_session_closed_from(sessions_dir, id)
            .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?;
        let session = match load_session(state, id) {
            Ok(session) if is_active(&session) && !closed => session,
            Ok(_) => continue,
            Err(status) => {
                if status == StatusCode::NOT_FOUND {
                    continue;
                }
                return Err(LaterError::from(status));
            }
        };
        if session.engine == Engine::Claude {
            let requests = later_until_done::question_request_status(&session, sessions_dir)
                .await
                .map_err(|error| {
                    tracing::warn!(%error, session_id = %id, "failed to inspect sibling AskUserQuestion requests before saving until-done blockers");
                    LaterError::new(StatusCode::BAD_GATEWAY)
                })?;
            question_stop_disposition(&requests)?;
        }
        drop(locks);
    }
    Ok(())
}

pub(super) async fn stop_sibling_sessions(
    state: &SessionStateStore,
    sessions_dir: &Path,
    task_id: &str,
    targets: &[String],
    event_data: &store::WatchWebActionEventData,
    sibling_session_ids: Vec<String>,
) {
    for sibling_id in sibling_session_ids {
        if let Err(error) = stop_sibling_session(
            state,
            sessions_dir,
            task_id,
            targets,
            event_data,
            &sibling_id,
        )
        .await
        {
            tracing::warn!(?error, session_id = %sibling_id, "failed to stop a sibling session for Later until-done");
        }
    }
}

async fn stop_sibling_session(
    state: &SessionStateStore,
    sessions_dir: &Path,
    task_id: &str,
    targets: &[String],
    event_data: &store::WatchWebActionEventData,
    sibling_id: &str,
) -> Result<(), LaterError> {
    let locks = lock_session(sessions_dir, sibling_id, &state.session_action_locks).await?;
    let id = &locks.session_id;
    let closed = store::is_session_closed_from(sessions_dir, id)
        .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?;
    let session = match load_session(state, id) {
        Ok(session) if is_active(&session) && !closed => session,
        Ok(_) => return Ok(()),
        Err(status) => return Err(LaterError::from(status)),
    };
    let previous_state = store::watch_web_session_state_from(sessions_dir, id)
        .map_err(|_| LaterError::new(StatusCode::INTERNAL_SERVER_ERROR))?;
    let mut current_question_request_ids = Vec::new();
    let mut stop_already_sent = false;
    if session.engine == Engine::Claude {
        let requests = later_until_done::question_request_status(&session, sessions_dir)
            .await
            .map_err(|error| {
                tracing::warn!(%error, session_id = %id, "failed to inspect sibling AskUserQuestion requests");
                LaterError::new(StatusCode::BAD_GATEWAY)
            })?;
        current_question_request_ids = question_request_ids(&requests);
        stop_already_sent = matches!(
            question_stop_disposition(&requests)?,
            QuestionStopDisposition::AlreadySent
        ) && !requires_fresh_stop_message(session.status);
    }
    let matching_stop_message = if requires_fresh_stop_message(session.status) {
        false
    } else {
        has_matching_stop_message(
            sessions_dir,
            id,
            task_id,
            targets,
            previous_state.as_ref(),
            &event_data.targets,
            &current_question_request_ids,
        )
        .await
        .map_err(|error| {
            tracing::warn!(%error, session_id = %id, "failed to check for a previous sibling Later stop message");
            LaterError::new(StatusCode::INTERNAL_SERVER_ERROR)
        })?
    };

    if matching_stop_message {
        if stop_already_sent
            && let Err(error) =
                later_until_done::resolve_pending_questions(&session, sessions_dir).await
        {
            tracing::warn!(%error, session_id = %id, "failed to resolve a sibling AskUserQuestion after its Later stop was delivered");
            return Err(LaterError::new(StatusCode::BAD_GATEWAY));
        }
        // Registering again moves the time changes requested are counted from.
        save_later_after_until_done(state, id, task_id, targets, session.updated_at)
            .map_err(LaterError::from)?;
        super::super::clear_until_done_needs_action(state, id).map_err(LaterError::from)?;
        return Ok(());
    }
    save_later_after_until_done(state, id, task_id, targets, session.updated_at)
        .map_err(LaterError::from)?;
    if stop_already_sent {
        if let Err(error) =
            later_until_done::resolve_pending_questions(&session, sessions_dir).await
        {
            tracing::warn!(%error, session_id = %id, "failed to resolve an already-stopped sibling AskUserQuestion");
            restore_later_state(sessions_dir, id, previous_state.as_ref());
            return Err(LaterError::new(StatusCode::BAD_GATEWAY));
        }
        super::super::clear_until_done_needs_action(state, id).map_err(LaterError::from)?;
        return Ok(());
    }

    if let Err(error) =
        (state.until_done_stopper)(session, sessions_dir.to_owned(), event_data.clone()).await
    {
        tracing::warn!(%error, session_id = %id, "failed to stop a sibling session for Later until-done");
        if let super::super::UntilDoneStopError::Committed(_) = error {
            if let Some(enrichment) = &state.enrichment {
                enrichment.seed_blockers_for_task(task_id, targets).await;
            }
            super::super::clear_until_done_needs_action(state, id).map_err(LaterError::from)?;
            return Ok(());
        }
        restore_later_state(sessions_dir, id, previous_state.as_ref());
        return Err(LaterError::new(StatusCode::BAD_GATEWAY));
    }
    super::super::clear_until_done_needs_action(state, id).map_err(LaterError::from)
}

pub(super) async fn has_matching_stop_message(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    targets: &[String],
    previous_state: Option<&store::WatchWebSessionState>,
    event_targets: &[store::WatchWebWaitTarget],
    current_question_request_ids: &[String],
) -> anyhow::Result<bool> {
    let state_matches = previous_state.is_some_and(|saved| {
        saved.until_done_task_id.as_deref() == Some(task_id)
            && saved.until_done_targets.as_deref() == Some(targets)
    });
    if !state_matches {
        return Ok(false);
    }
    let sessions_dir = sessions_dir.to_owned();
    let session_id = session_id.to_owned();
    // A tq task is identified by its ID. Its reference is not compared, as saved events differ
    // in what they hold there.
    let identity = |target: &mut store::WatchWebWaitTarget| {
        if target.kind == store::WatchWebWaitTargetKind::TqTask {
            target.reference.clone_from(&target.id);
        }
    };
    let mut event_targets = event_targets.to_vec();
    event_targets.iter_mut().for_each(identity);
    let current_question_request_ids = current_question_request_ids.to_vec();
    tokio::task::spawn_blocking(move || {
        let mut has_matching_event = false;
        let mut sent_request_ids = std::collections::HashSet::new();
        for mut data in store::watch_web_later_until_done_events_from(&sessions_dir, &session_id)? {
            // Pull requests saved without a condition waited for a merge.
            for target in &mut data.targets {
                target.condition = target.condition.or_else(|| {
                    store::WatchWebTargetCondition::for_merge_wait(
                        target.kind == store::WatchWebWaitTargetKind::GithubPullRequest,
                    )
                });
                identity(target);
            }
            if data.targets == event_targets {
                has_matching_event = true;
                sent_request_ids.extend(data.sent_question_request_ids);
            }
        }
        Ok(has_matching_event
            && current_question_request_ids
                .iter()
                .all(|request_id| sent_request_ids.contains(request_id)))
    })
    .await?
}

pub(super) fn requires_fresh_stop_message(session_status: SessionStatus) -> bool {
    session_status.is_mid_turn()
}

async fn lock_session(
    sessions_dir: &Path,
    session_id: &str,
    session_action_locks: &super::super::super::actions::SessionActionLocks,
) -> Result<super::super::super::session_id::CurrentSessionLocks, LaterError> {
    super::super::super::session_id::lock_current_action_and_delivery(
        sessions_dir,
        session_id,
        session_action_locks,
    )
    .await
    .map_err(|error| {
        if super::super::super::is_invalid_session_id_error(&error) {
            LaterError::new(StatusCode::NOT_FOUND)
        } else {
            LaterError::new(StatusCode::INTERNAL_SERVER_ERROR)
        }
    })
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use rstest::rstest;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::store::WatchWebTargetCondition;

    const PR_URL: &str = "https://github.com/example-team/sample-repo/pull/23";

    fn pull_request(condition: Option<WatchWebTargetCondition>) -> store::WatchWebWaitTarget {
        store::WatchWebWaitTarget {
            id: PR_URL.to_owned(),
            kind: store::WatchWebWaitTargetKind::GithubPullRequest,
            reference: PR_URL.to_owned(),
            title: "Fixture pull request".to_owned(),
            url: Some(PR_URL.to_owned()),
            state: "waiting".to_owned(),
            condition,
        }
    }

    fn tq_task(reference: &str) -> store::WatchWebWaitTarget {
        store::WatchWebWaitTarget {
            id: "fixture-task-id".to_owned(),
            kind: store::WatchWebWaitTargetKind::TqTask,
            reference: reference.to_owned(),
            title: "Fixture task".to_owned(),
            url: None,
            state: "waiting".to_owned(),
            condition: None,
        }
    }

    #[rstest]
    #[case::saved_without_condition(
        pull_request(None),
        pull_request(Some(WatchWebTargetCondition::Merged)),
        true
    )]
    #[case::saved_for_merge(
        pull_request(Some(WatchWebTargetCondition::Merged)),
        pull_request(Some(WatchWebTargetCondition::Merged)),
        true
    )]
    #[case::saved_for_approval(
        pull_request(Some(WatchWebTargetCondition::Approved)),
        pull_request(Some(WatchWebTargetCondition::Merged)),
        false
    )]
    #[case::tq_task_saved_with_its_id_as_reference(tq_task("fixture-task-id"), tq_task("42"), true)]
    #[tokio::test]
    async fn matches_the_stop_message_of_the_same_wait(
        #[case] saved: store::WatchWebWaitTarget,
        #[case] current: store::WatchWebWaitTarget,
        #[case] expected: bool,
    ) {
        let dir = TempDir::new().expect("temporary sessions directory should be created");
        let session = serde_json::from_value(json!({
            "session_id": "fixture-session",
            "cwd": "/workspace/sample",
            "status": "stopped",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
        }))
        .expect("test session should deserialize");
        store::save_session_to(dir.path(), &session).expect("test session should save");
        let set_at = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let targets = [PR_URL.to_owned()];
        store::set_watch_web_later_after_until_done_in(
            dir.path(),
            "fixture-session",
            "sample-task",
            &targets,
            set_at,
            set_at,
        )
        .expect("until-done wait should save");
        store::insert_watch_web_later_until_done_event_from(
            dir.path(),
            "fixture-session",
            "fixture-message",
            "Later until Fixture pull request",
            &store::WatchWebActionEventData {
                targets: vec![saved],
                set_at,
                attempted_question_request_ids: Vec::new(),
                sent_question_request_ids: Vec::new(),
                recorded_without_delivery: false,
            },
        )
        .expect("stop event should save");
        let previous_state = store::watch_web_session_state_from(dir.path(), "fixture-session")
            .expect("session state should load");

        let matched = has_matching_stop_message(
            dir.path(),
            "fixture-session",
            "sample-task",
            &targets,
            previous_state.as_ref(),
            &[current],
            &[],
        )
        .await
        .expect("stop events should load");

        assert_eq!(matched, expected);
    }
}
