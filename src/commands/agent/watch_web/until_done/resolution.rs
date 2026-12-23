use std::collections::HashMap;

use super::super::blockers::{SessionBlockerKind, SessionBlockerState, SessionBlockerView};
use super::WaitResolution;
use crate::commands::agent::store;
use crate::commands::agent::types::Session;
use crate::commands::agent::watch_web::sessions::primary_task_id;

pub(in crate::commands::agent::watch_web) fn sessions_for_task(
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
            session.status != crate::commands::agent::types::SessionStatus::Ended
                && session.archived_at.is_none()
        })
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

pub(super) fn wait_resolution(
    blockers: &[SessionBlockerView],
    targets: &[String],
) -> Option<WaitResolution> {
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

pub(in crate::commands::agent::watch_web) fn target_views(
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
                let fallback = super::super::blockers::blocker_from_target(target);
                return store::WatchWebUntilDoneTarget {
                    id: fallback.url.clone().unwrap_or_else(|| target.clone()),
                    kind: blocker_kind(fallback.kind).to_owned(),
                    reference: target.clone(),
                    title: fallback.title,
                    url: fallback.url,
                    state: "waiting".to_owned(),
                    condition: fallback.condition,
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
                condition: blocker.condition,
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

pub(super) fn failure_reason(targets: &[store::WatchWebUntilDoneTarget]) -> String {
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
