use std::collections::{HashMap, HashSet};
use std::future::Future;

use anyhow::Result;
use chrono::{DateTime, Utc};
use tokio::sync::broadcast;

use super::blockers::{SessionBlockerKind, SessionBlockerState, SessionBlockerView};
use super::session_enrichment::{SessionEnrichmentCache, SessionTaskMetadata};
use crate::commands::agent::store;
use crate::commands::agent::types::Session;
use crate::commands::agent::watch_web::sessions::primary_task_id;
use crate::infra::tq::{TqChangeEvent, TqChangeResource, TqEvent};

pub(super) const CONTINUE_MESSAGE: &str = "The blockers are done. Continue with the task.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaitResolution {
    Waiting,
    Resolved,
    Failed,
}

pub(super) async fn handle_tq_event(
    event: &TqEvent,
    enrichment: &SessionEnrichmentCache,
    session_store_events: broadcast::Receiver<()>,
    resume_pending: super::actions::PendingSessionResumes,
) {
    if !matches!(
        event,
        TqEvent::Connected
            | TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task
                    | TqChangeResource::Github
                    | TqChangeResource::Unknown,
                ..
            })
    ) {
        return;
    }

    if let TqEvent::Change(change) = event
        && matches!(
            change.resource,
            TqChangeResource::Task | TqChangeResource::Github
        )
    {
        let references = change
            .id
            .iter()
            .chain(change.task_ids.iter().flatten())
            .collect::<HashSet<_>>();
        if references.is_empty() {
            enrichment.invalidate_all_blockers().await;
        } else {
            for reference in references {
                enrichment
                    .invalidate_blocker_parents_for_reference(reference)
                    .await;
            }
        }
    }

    handle_waits(enrichment, session_store_events, resume_pending).await;
}

pub(super) async fn handle_session_store_event(
    enrichment: &SessionEnrichmentCache,
    session_store_events: broadcast::Receiver<()>,
    resume_pending: super::actions::PendingSessionResumes,
) {
    handle_waits(enrichment, session_store_events, resume_pending).await;
}

async fn handle_waits(
    enrichment: &SessionEnrichmentCache,
    session_store_events: broadcast::Receiver<()>,
    resume_pending: super::actions::PendingSessionResumes,
) {
    let sessions_dir = match store::sessions_dir() {
        Ok(path) => path,
        Err(error) => {
            tracing::warn!(%error, "failed to locate sessions for until-done waits");
            return;
        }
    };
    let waits = match tokio::task::spawn_blocking({
        let sessions_dir = sessions_dir.clone();
        move || store::watch_web_until_done_waits_from(&sessions_dir)
    })
    .await
    {
        Ok(Ok(waits)) => waits,
        Ok(Err(error)) => {
            tracing::warn!(%error, "failed to load until-done waits");
            return;
        }
        Err(error) => {
            tracing::warn!(%error, "failed to join until-done wait load");
            return;
        }
    };
    if waits.is_empty() {
        return;
    }
    let waiting_sessions = match tokio::task::spawn_blocking({
        let sessions_dir = sessions_dir.clone();
        let waits = waits.clone();
        move || -> Result<Vec<Session>> {
            waits
                .iter()
                .filter_map(|wait| {
                    match store::load_session_from(&sessions_dir, &wait.session_id) {
                        Ok(Some(session)) => Some(Ok(session)),
                        Ok(None) => None,
                        Err(error) => Some(Err(error)),
                    }
                })
                .collect()
        }
    })
    .await
    {
        Ok(Ok(sessions)) => sessions,
        Ok(Err(error)) => {
            tracing::warn!(%error, "failed to load waiting sessions");
            return;
        }
        Err(error) => {
            tracing::warn!(%error, "failed to join waiting session load");
            return;
        }
    };
    if waiting_sessions.is_empty() {
        return;
    }
    let (metadata, fresh_task_ids) = enrichment
        .task_metadata_with_fresh_blocker_task_ids(&waiting_sessions)
        .await;

    let mut sibling_context = None;
    let mut failed_task_ids = HashSet::new();
    for wait in &waits {
        let Some(session) = waiting_sessions
            .iter()
            .find(|session| session.session_id == wait.session_id)
        else {
            continue;
        };
        if !fresh_task_ids.contains(&wait.task_id) {
            continue;
        }
        let blockers = metadata
            .blockers
            .get(&wait.task_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let Some(resolution) = wait_resolution(blockers, &wait.targets) else {
            continue;
        };
        if resolution == WaitResolution::Waiting {
            continue;
        }

        if sibling_context.is_none() {
            sibling_context = match load_sibling_context(&sessions_dir, enrichment).await {
                Ok(context) => Some(context),
                Err(error) => {
                    tracing::warn!(%error, "failed to load sessions related to an until-done wait");
                    return;
                }
            };
        }
        let Some((all_sessions, all_states, all_metadata)) = sibling_context.as_ref() else {
            continue;
        };
        let target_views = target_views(blockers, &wait.targets);
        let same_task_sessions =
            sessions_for_task(&wait.task_id, all_sessions, all_states, &all_metadata.links);
        let mut same_task_sessions = same_task_sessions;
        if !same_task_sessions.contains(&wait.session_id) {
            same_task_sessions.push(wait.session_id.clone());
        }
        if resolution == WaitResolution::Failed && !failed_task_ids.insert(wait.task_id.clone()) {
            continue;
        }
        let waiting_session_ids = waits
            .iter()
            .filter(|candidate| candidate.task_id == wait.task_id)
            .map(|candidate| candidate.session_id.as_str())
            .collect::<HashSet<_>>();
        let mut session_action_guards = Vec::new();
        if resolution == WaitResolution::Failed {
            for session_id in &same_task_sessions {
                session_action_guards.push(super::actions::lock_session_action(session_id).await);
            }
        }
        let expected_targets = wait.targets.clone();
        let continuation_task_id = wait.task_id.clone();
        let task_id = wait.task_id.clone();
        let session_store_events = session_store_events.resubscribe();
        let resume_pending = resume_pending.clone();
        let continue_session = move || async move {
            let Some((occurred_at, guard)) = super::actions::continue_until_done(
                session.clone(),
                &continuation_task_id,
                &expected_targets,
                CONTINUE_MESSAGE,
                session_store_events,
                resume_pending,
            )
            .await?
            else {
                return Ok(None);
            };
            Ok(Some((occurred_at, guard)))
        };
        let sessions_dir_for_finish = sessions_dir.clone();
        let persisted_session_id = wait.session_id.clone();
        let persisted_task_id = task_id.clone();
        let persisted_targets = wait.targets.clone();
        let completion = apply_wait_resolution(
            resolution,
            &task_id,
            target_views,
            continue_session,
            move |result| async move {
                tokio::task::spawn_blocking(move || {
                    store::finish_watch_web_until_done_from(
                        &sessions_dir_for_finish,
                        &persisted_session_id,
                        &persisted_task_id,
                        Some(&persisted_targets),
                        Some(&result),
                        resolution == WaitResolution::Failed,
                    )
                })
                .await?
            },
        )
        .await;
        let (result, continuation_guard) = match completion {
            Ok(Some(completion)) => completion,
            Ok(None) => continue,
            Err(error) => {
                tracing::warn!(%error, session_id = %wait.session_id, "failed to complete an until-done wait");
                continue;
            }
        };
        if let Some(guard) = continuation_guard {
            session_action_guards.push(guard);
        }

        for session_id in same_task_sessions.iter().filter(|session_id| {
            *session_id != &wait.session_id
                && (resolution == WaitResolution::Failed
                    || !waiting_session_ids.contains(session_id.as_str()))
        }) {
            if resolution == WaitResolution::Resolved {
                session_action_guards.push(super::actions::lock_session_action(session_id).await);
            }
            let sessions_dir = sessions_dir.clone();
            let id = session_id.clone();
            let task_id = wait.task_id.clone();
            let expected_wait_targets = waits
                .iter()
                .find(|candidate| candidate.session_id == id && candidate.task_id == wait.task_id)
                .map(|candidate| candidate.targets.clone());
            let needs_action = resolution == WaitResolution::Failed || id != wait.session_id;
            let session_result = (resolution == WaitResolution::Failed).then(|| result.clone());
            let update_result = tokio::task::spawn_blocking(move || {
                store::finish_watch_web_until_done_from(
                    &sessions_dir,
                    &id,
                    &task_id,
                    expected_wait_targets.as_deref(),
                    session_result.as_ref(),
                    needs_action,
                )
            })
            .await;
            match update_result {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => {
                    tracing::warn!(%error, session_id = %session_id, "failed to update until-done session action state")
                }
                Err(error) => {
                    tracing::warn!(%error, session_id = %session_id, "failed to join until-done session action state update")
                }
            }
        }
    }
}

async fn load_sibling_context(
    sessions_dir: &std::path::Path,
    enrichment: &SessionEnrichmentCache,
) -> Result<(
    Vec<Session>,
    Vec<store::WatchWebSessionState>,
    SessionTaskMetadata,
)> {
    let (sessions, states) = tokio::task::spawn_blocking({
        let sessions_dir = sessions_dir.to_owned();
        move || {
            Ok::<_, anyhow::Error>((
                store::list_all_sessions_from(&sessions_dir)?,
                store::watch_web_session_states_from(&sessions_dir)?,
            ))
        }
    })
    .await??;
    let metadata = enrichment.task_metadata(&sessions).await;
    Ok((sessions, states, metadata))
}

async fn apply_wait_resolution<G, Continue, ContinueFuture, Persist, PersistFuture>(
    resolution: WaitResolution,
    task_id: &str,
    targets: Vec<store::WatchWebUntilDoneTarget>,
    continue_session: Continue,
    persist: Persist,
) -> Result<Option<(store::WatchWebUntilDoneResult, Option<G>)>>
where
    Continue: FnOnce() -> ContinueFuture,
    ContinueFuture: Future<Output = Result<Option<(DateTime<Utc>, G)>>>,
    Persist: FnOnce(store::WatchWebUntilDoneResult) -> PersistFuture,
    PersistFuture: Future<Output = Result<bool>>,
{
    let (outcome, occurred_at, guard) = match resolution {
        WaitResolution::Resolved => {
            let Some((occurred_at, guard)) = continue_session().await? else {
                return Ok(None);
            };
            (
                store::WatchWebUntilDoneOutcome::Resumed,
                occurred_at,
                Some(guard),
            )
        }
        WaitResolution::Failed => (store::WatchWebUntilDoneOutcome::Failed, Utc::now(), None),
        WaitResolution::Waiting => return Ok(None),
    };
    let reason = (resolution == WaitResolution::Failed).then(|| failure_reason(&targets));
    let result = store::WatchWebUntilDoneResult {
        outcome,
        task_id: task_id.to_owned(),
        targets,
        occurred_at,
        reason,
    };
    if !persist(result.clone()).await? {
        return Ok(None);
    }
    Ok(Some((result, guard)))
}

fn sessions_for_task(
    task_id: &str,
    sessions: &[Session],
    states: &[store::WatchWebSessionState],
    links: &HashMap<String, Vec<crate::commands::agent::tq_session_tasks::SessionTask>>,
) -> Vec<String> {
    let state_by_id = states
        .iter()
        .map(|state| (state.session_id.as_str(), state))
        .collect::<HashMap<_, _>>();
    sessions
        .iter()
        .filter(|session| {
            let state = state_by_id.get(session.session_id.as_str());
            let linked_tasks = links
                .get(&session.session_id)
                .into_iter()
                .flatten()
                .map(|task| task.task_id.as_str());
            primary_task_id(
                state.and_then(|state| state.primary_task_id.as_deref()),
                linked_tasks,
            ) == Some(task_id)
        })
        .map(|session| session.session_id.clone())
        .collect()
}

fn wait_resolution(blockers: &[SessionBlockerView], targets: &[String]) -> Option<WaitResolution> {
    let target_blockers = targets
        .iter()
        .map(|target| {
            blockers.iter().find(|blocker| {
                blocker
                    .references
                    .iter()
                    .any(|reference| reference == target)
            })
        })
        .collect::<Option<Vec<_>>>()?;
    if target_blockers
        .iter()
        .any(|blocker| blocker.state == SessionBlockerState::Failed)
    {
        Some(WaitResolution::Failed)
    } else if target_blockers
        .iter()
        .all(|blocker| blocker.state == SessionBlockerState::Resolved)
    {
        Some(WaitResolution::Resolved)
    } else {
        Some(WaitResolution::Waiting)
    }
}

pub(super) fn target_views(
    blockers: &[SessionBlockerView],
    targets: &[String],
) -> Vec<store::WatchWebUntilDoneTarget> {
    targets
        .iter()
        .map(|target| {
            let Some(blocker) = blockers.iter().find(|blocker| {
                blocker
                    .references
                    .iter()
                    .any(|reference| reference == target)
            }) else {
                let fallback = super::blockers::blocker_from_target(target);
                return store::WatchWebUntilDoneTarget {
                    id: target.clone(),
                    kind: blocker_kind(fallback.kind).to_owned(),
                    reference: target.clone(),
                    title: fallback.title,
                    url: fallback.url,
                    state: "waiting".to_owned(),
                };
            };
            let id = match blocker.kind {
                SessionBlockerKind::TqTask => blocker.references.first(),
                SessionBlockerKind::GithubIssue | SessionBlockerKind::GithubPullRequest => {
                    blocker.url.as_ref()
                }
            }
            .map(String::as_str)
            .unwrap_or(target);
            store::WatchWebUntilDoneTarget {
                id: id.to_owned(),
                kind: blocker_kind(blocker.kind).to_owned(),
                reference: target.clone(),
                title: blocker.title.clone(),
                url: blocker.url.clone(),
                state: blocker_state(blocker.state).to_owned(),
            }
        })
        .collect()
}

fn blocker_kind(kind: SessionBlockerKind) -> &'static str {
    match kind {
        SessionBlockerKind::TqTask => "tq_task",
        SessionBlockerKind::GithubIssue => "github_issue",
        SessionBlockerKind::GithubPullRequest => "github_pull_request",
    }
}

fn blocker_state(state: SessionBlockerState) -> &'static str {
    match state {
        SessionBlockerState::Waiting => "waiting",
        SessionBlockerState::Resolved => "resolved",
        SessionBlockerState::Failed => "failed",
    }
}

fn failure_reason(targets: &[store::WatchWebUntilDoneTarget]) -> String {
    let failed = targets
        .iter()
        .filter(|target| target.state == "failed")
        .map(|target| match target.kind.as_str() {
            "github_pull_request" => format!("{} was closed without merging", target.title),
            "github_issue" => format!("{} could not be completed", target.title),
            "tq_task" => format!("{} was not completed", target.title),
            _ => format!("{} failed", target.title),
        })
        .collect::<Vec<_>>();
    format!("Waiting target failure: {}", failed.join(", "))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::TimeZone;
    use rstest::rstest;

    use super::*;

    fn blocker(state: SessionBlockerState) -> SessionBlockerView {
        SessionBlockerView {
            kind: SessionBlockerKind::GithubPullRequest,
            title: "Sample pull request".to_owned(),
            url: Some("https://github.com/sample/project/pull/3".to_owned()),
            state,
            references: vec!["https://github.com/sample/project/pull/3".to_owned()],
        }
    }

    #[rstest]
    #[case::resolved(SessionBlockerState::Resolved, true, Some(WaitResolution::Resolved))]
    #[case::failed(SessionBlockerState::Failed, true, Some(WaitResolution::Failed))]
    #[case::waiting(SessionBlockerState::Waiting, true, Some(WaitResolution::Waiting))]
    #[case::missing(SessionBlockerState::Waiting, false, None)]
    fn wait_resolution_matches_target_state(
        #[case] state: SessionBlockerState,
        #[case] target_exists: bool,
        #[case] expected: Option<WaitResolution>,
    ) {
        let blockers = target_exists
            .then(|| blocker(state))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(
            wait_resolution(
                &blockers,
                &["https://github.com/sample/project/pull/3".to_owned()],
            ),
            expected,
        );
    }

    #[tokio::test]
    async fn resolved_wait_continues_before_persisting_the_result() {
        let occurred_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let continue_events = Arc::clone(&events);
        let persist_events = Arc::clone(&events);
        let persisted_result = Arc::new(Mutex::new(None));
        let persisted_result_for_callback = Arc::clone(&persisted_result);
        let target = store::WatchWebUntilDoneTarget {
            id: "https://github.com/sample/project/pull/3".to_owned(),
            kind: "github_pull_request".to_owned(),
            reference: "https://github.com/sample/project/pull/3".to_owned(),
            title: "Sample pull request".to_owned(),
            url: Some("https://github.com/sample/project/pull/3".to_owned()),
            state: "resolved".to_owned(),
        };

        let completion = apply_wait_resolution(
            WaitResolution::Resolved,
            "task-fixture",
            vec![target.clone()],
            move || async move {
                continue_events.lock().unwrap().push("continued");
                Ok(Some((occurred_at, "action-lock")))
            },
            move |result| async move {
                persist_events.lock().unwrap().push("persisted");
                *persisted_result_for_callback.lock().unwrap() = Some(result);
                Ok(true)
            },
        )
        .await;
        let completion = completion.expect("resolved wait should be processed");
        let expected_result = store::WatchWebUntilDoneResult {
            outcome: store::WatchWebUntilDoneOutcome::Resumed,
            task_id: "task-fixture".to_owned(),
            targets: vec![target],
            occurred_at,
            reason: None,
        };

        assert_eq!(
            (
                completion,
                persisted_result.lock().unwrap().clone(),
                events.lock().unwrap().clone(),
            ),
            (
                Some((expected_result.clone(), Some("action-lock"))),
                Some(expected_result),
                vec!["continued", "persisted"],
            ),
        );
    }

    #[tokio::test]
    async fn failed_wait_persists_failure_without_continuing() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let continue_events = Arc::clone(&events);
        let persist_events = Arc::clone(&events);
        let persisted_result = Arc::new(Mutex::new(None));
        let persisted_result_for_callback = Arc::clone(&persisted_result);
        let target = store::WatchWebUntilDoneTarget {
            id: "https://github.com/sample/project/pull/3".to_owned(),
            kind: "github_pull_request".to_owned(),
            reference: "https://github.com/sample/project/pull/3".to_owned(),
            title: "Sample pull request".to_owned(),
            url: Some("https://github.com/sample/project/pull/3".to_owned()),
            state: "failed".to_owned(),
        };

        let completion = apply_wait_resolution(
            WaitResolution::Failed,
            "task-fixture",
            vec![target.clone()],
            move || async move {
                continue_events.lock().unwrap().push("continued");
                Ok(Some((Utc::now(), ())))
            },
            move |result| async move {
                persist_events.lock().unwrap().push("persisted");
                *persisted_result_for_callback.lock().unwrap() = Some(result.clone());
                Ok(result.outcome == store::WatchWebUntilDoneOutcome::Failed)
            },
        )
        .await;
        let Some((mut result, guard)) = completion.expect("failed wait should be processed") else {
            panic!("failed wait should be persisted");
        };
        let normalized_time = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        result.occurred_at = normalized_time;
        let mut persisted = persisted_result
            .lock()
            .unwrap()
            .clone()
            .expect("failure should be passed to persistence");
        persisted.occurred_at = normalized_time;

        assert_eq!(
            (result, persisted, guard, events.lock().unwrap().clone()),
            (
                store::WatchWebUntilDoneResult {
                    outcome: store::WatchWebUntilDoneOutcome::Failed,
                    task_id: "task-fixture".to_owned(),
                    targets: vec![store::WatchWebUntilDoneTarget {
                        id: "https://github.com/sample/project/pull/3".to_owned(),
                        kind: "github_pull_request".to_owned(),
                        reference: "https://github.com/sample/project/pull/3".to_owned(),
                        title: "Sample pull request".to_owned(),
                        url: Some("https://github.com/sample/project/pull/3".to_owned()),
                        state: "failed".to_owned(),
                    }],
                    occurred_at: normalized_time,
                    reason: Some(
                        "Waiting target failure: Sample pull request was closed without merging"
                            .to_owned(),
                    ),
                },
                store::WatchWebUntilDoneResult {
                    outcome: store::WatchWebUntilDoneOutcome::Failed,
                    task_id: "task-fixture".to_owned(),
                    targets: vec![store::WatchWebUntilDoneTarget {
                        id: "https://github.com/sample/project/pull/3".to_owned(),
                        kind: "github_pull_request".to_owned(),
                        reference: "https://github.com/sample/project/pull/3".to_owned(),
                        title: "Sample pull request".to_owned(),
                        url: Some("https://github.com/sample/project/pull/3".to_owned()),
                        state: "failed".to_owned(),
                    }],
                    occurred_at: normalized_time,
                    reason: Some(
                        "Waiting target failure: Sample pull request was closed without merging"
                            .to_owned(),
                    ),
                },
                None::<()>,
                vec!["persisted"],
            ),
        );
    }

    #[test]
    fn failure_reason_identifies_closed_unmerged_pull_requests() {
        assert_eq!(
            failure_reason(&[store::WatchWebUntilDoneTarget {
                id: "https://github.com/sample/project/pull/3".to_owned(),
                kind: "github_pull_request".to_owned(),
                reference: "https://github.com/sample/project/pull/3".to_owned(),
                title: "Sample pull request".to_owned(),
                url: Some("https://github.com/sample/project/pull/3".to_owned()),
                state: "failed".to_owned(),
            }]),
            "Waiting target failure: Sample pull request was closed without merging",
        );
    }

    #[test]
    fn target_ids_use_the_canonical_task_id_when_saved_by_number() {
        assert_eq!(
            target_views(
                &[SessionBlockerView {
                    kind: SessionBlockerKind::TqTask,
                    title: "Sample prerequisite".to_owned(),
                    url: None,
                    state: SessionBlockerState::Waiting,
                    references: vec!["canonical-task-id".to_owned(), "17".to_owned()],
                }],
                &["17".to_owned()],
            ),
            vec![store::WatchWebUntilDoneTarget {
                id: "canonical-task-id".to_owned(),
                kind: "tq_task".to_owned(),
                reference: "17".to_owned(),
                title: "Sample prerequisite".to_owned(),
                url: None,
                state: "waiting".to_owned(),
            }],
        );
    }
}
