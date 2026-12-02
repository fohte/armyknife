use std::collections::{HashMap, HashSet};

use chrono::Utc;
use tokio::sync::broadcast;

use super::blockers::{SessionBlockerKind, SessionBlockerState, SessionBlockerView};
use super::session_enrichment::SessionEnrichmentCache;
use crate::commands::agent::types::Session;
use crate::commands::agent::watch_web::sessions::primary_task_id;
use crate::commands::agent::{session_status, store};
use crate::infra::tq::{TqChangeResource, TqEvent};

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
    if !matches!(event, TqEvent::Connected | TqEvent::Change(_)) {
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
    let sessions_dir_for_load = sessions_dir.clone();
    let loaded_sessions = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<Session>> {
        let mut sessions = store::list_all_sessions_from(&sessions_dir_for_load)?;
        let active_sessions = session_status::list_sessions_with_bg_run_status()?;
        let active_by_id = active_sessions
            .iter()
            .map(|session| (session.session_id.as_str(), session))
            .collect::<HashMap<_, _>>();
        for session in &mut sessions {
            if let Some(active) = active_by_id.get(session.session_id.as_str()) {
                *session = (*active).clone();
            } else {
                session_status::include_pending_status(session);
            }
        }
        Ok(sessions)
    })
    .await;
    let sessions = match loaded_sessions {
        Ok(Ok(sessions)) => sessions,
        Ok(Err(error)) => {
            tracing::warn!(%error, "failed to load sessions for until-done waits");
            return;
        }
        Err(error) => {
            tracing::warn!(%error, "failed to join until-done session load");
            return;
        }
    };
    let states = match tokio::task::spawn_blocking({
        let sessions_dir = sessions_dir.clone();
        move || store::watch_web_session_states_from(&sessions_dir)
    })
    .await
    {
        Ok(Ok(states)) => states,
        Ok(Err(error)) => {
            tracing::warn!(%error, "failed to load until-done wait state");
            return;
        }
        Err(error) => {
            tracing::warn!(%error, "failed to join until-done state load");
            return;
        }
    };
    if !states
        .iter()
        .any(|state| state.until_done_task_id.is_some())
    {
        return;
    }
    let (metadata, fresh_task_ids) = enrichment
        .task_metadata_with_fresh_blocker_task_ids(&sessions)
        .await;

    let mut failed_task_ids = HashSet::new();
    for state in &states {
        let (Some(task_id), Some(targets)) = (
            state.until_done_task_id.as_deref(),
            state.until_done_targets.as_deref(),
        ) else {
            continue;
        };
        if !fresh_task_ids.contains(task_id) {
            continue;
        }
        if failed_task_ids.contains(task_id) {
            continue;
        }
        let blockers = metadata
            .blockers
            .get(task_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let Some(resolution) = wait_resolution(blockers, targets) else {
            continue;
        };
        if resolution == WaitResolution::Waiting {
            continue;
        }

        let target_views = target_views(blockers, targets);
        let mut same_task_sessions =
            sessions_for_task(task_id, &sessions, &states, &metadata.links);
        if !same_task_sessions.contains(&state.session_id) {
            same_task_sessions.push(state.session_id.clone());
        }
        let waiting_session_ids = states
            .iter()
            .filter(|candidate| candidate.until_done_task_id.as_deref() == Some(task_id))
            .map(|candidate| candidate.session_id.as_str())
            .collect::<HashSet<_>>();
        let reason = (resolution == WaitResolution::Failed).then(|| failure_reason(&target_views));

        let mut session_action_guards = Vec::new();
        let occurred_at = match resolution {
            WaitResolution::Resolved => {
                let Some(session) = sessions
                    .iter()
                    .find(|session| session.session_id == state.session_id)
                else {
                    continue;
                };
                match super::actions::continue_until_done(
                    session.clone(),
                    task_id,
                    targets,
                    CONTINUE_MESSAGE,
                    session_store_events.resubscribe(),
                    resume_pending.clone(),
                )
                .await
                {
                    Ok(Some((occurred_at, guard))) => {
                        session_action_guards.push(guard);
                        for session_id in same_task_sessions.iter().filter(|session_id| {
                            *session_id != &state.session_id
                                && !waiting_session_ids.contains(session_id.as_str())
                        }) {
                            session_action_guards
                                .push(super::actions::lock_session_action(session_id).await);
                        }
                        occurred_at
                    }
                    Ok(None) => continue,
                    Err(error) => {
                        tracing::warn!(%error, session_id = %state.session_id, "failed to continue an until-done session");
                        continue;
                    }
                }
            }
            WaitResolution::Failed => {
                for session_id in &same_task_sessions {
                    session_action_guards
                        .push(super::actions::lock_session_action(session_id).await);
                }
                Utc::now()
            }
            WaitResolution::Waiting => continue,
        };

        if resolution == WaitResolution::Failed {
            failed_task_ids.insert(task_id.to_owned());
        }
        let result = store::WatchWebUntilDoneResult {
            outcome: match resolution {
                WaitResolution::Resolved => store::WatchWebUntilDoneOutcome::Resumed,
                WaitResolution::Failed => store::WatchWebUntilDoneOutcome::Failed,
                WaitResolution::Waiting => continue,
            },
            task_id: task_id.to_owned(),
            targets: target_views,
            occurred_at,
            reason,
        };

        for session_id in &same_task_sessions {
            if resolution == WaitResolution::Resolved
                && session_id != &state.session_id
                && waiting_session_ids.contains(session_id.as_str())
            {
                continue;
            }
            let sessions_dir = sessions_dir.clone();
            let id = session_id.clone();
            let task = task_id.to_owned();
            let expected_wait_targets = states
                .iter()
                .find(|candidate| {
                    candidate.session_id == id
                        && candidate.until_done_task_id.as_deref() == Some(task_id)
                })
                .and_then(|candidate| candidate.until_done_targets.clone());
            let needs_action = resolution == WaitResolution::Failed || id != state.session_id;
            let session_result = (resolution == WaitResolution::Failed || id == state.session_id)
                .then(|| result.clone());
            let update_result = tokio::task::spawn_blocking(move || {
                store::finish_watch_web_until_done_from(
                    &sessions_dir,
                    &id,
                    &task,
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

    #[test]
    fn completed_targets_resolve_the_wait() {
        assert_eq!(
            wait_resolution(
                &[blocker(SessionBlockerState::Resolved)],
                &["https://github.com/sample/project/pull/3".to_owned()],
            ),
            Some(WaitResolution::Resolved),
        );
    }

    #[test]
    fn failed_targets_fail_the_wait() {
        assert_eq!(
            wait_resolution(
                &[blocker(SessionBlockerState::Failed)],
                &["https://github.com/sample/project/pull/3".to_owned()],
            ),
            Some(WaitResolution::Failed),
        );
    }

    #[test]
    fn missing_targets_do_not_resolve_the_wait() {
        assert_eq!(
            wait_resolution(
                &[],
                &["https://github.com/sample/project/pull/3".to_owned()]
            ),
            None,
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
