use std::borrow::Borrow;
use std::collections::HashMap;

use super::super::blockers::{SessionBlockerKind, SessionBlockerState, SessionBlockerView};
use super::{CONTINUE_MESSAGE, WaitResolution};
use crate::commands::agent::store::{self, WatchWebTargetCondition};
use crate::commands::agent::types::Session;
use crate::commands::agent::wait::Lookup;
use crate::commands::agent::watch_web::approvals::ends_merge_wait;
use crate::commands::agent::watch_web::sessions::primary_task_id;

pub(in crate::commands::agent::watch_web) fn sessions_for_task<S: Borrow<Session>>(
    task_id: &str,
    sessions: &[S],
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
            let session = <S as Borrow<Session>>::borrow(*session);
            session.status != crate::commands::agent::types::SessionStatus::Ended
                && session.archived_at.is_none()
        })
        .filter(|session| {
            let session = <S as Borrow<Session>>::borrow(*session);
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
        .map(|session| <S as Borrow<Session>>::borrow(session).session_id.clone())
        .collect()
}

/// `blockers` as `wait` sees them. The shared list is left as it is, because a
/// session which did not create the pull request keeps waiting for the merge.
/// A blocker tq has already cleared or failed stays so.
pub(super) fn with_requested_changes(
    blockers: &[SessionBlockerView],
    wait: &store::WatchWebUntilDoneWait,
    session: &Session,
    pull_request_states: &Lookup,
) -> Vec<SessionBlockerView> {
    let mut blockers = blockers.to_vec();
    for target in &wait.targets {
        if ends_merge_wait(target, wait.registered_at, session, pull_request_states)
            && let Some(blocker) = blockers
                .iter_mut()
                .find(|blocker| blocker.references.contains(target))
            && blocker.is_waiting()
        {
            blocker.state = SessionBlockerState::Resolved;
            blocker.condition = Some(WatchWebTargetCondition::ChangesRequested);
        }
    }
    blockers
}

/// `counts_changes_requested` is false for a wait saved without a registration
/// time, which can share its view with a later wait on the same pull request.
pub(super) fn wait_resolution(
    blockers: &[SessionBlockerView],
    targets: &[String],
    counts_changes_requested: bool,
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
    let changes_requested = |blocker: &&SessionBlockerView| {
        blocker.condition == Some(WatchWebTargetCondition::ChangesRequested)
    };
    if target_blockers
        .iter()
        .any(|blocker| blocker.state == SessionBlockerState::Failed)
    {
        Some(WaitResolution::Failed)
    } else if (counts_changes_requested && target_blockers.iter().any(changes_requested))
        || target_blockers.iter().all(|blocker| {
            blocker.state == SessionBlockerState::Resolved && !changes_requested(blocker)
        })
    {
        Some(WaitResolution::Resolved)
    } else {
        Some(WaitResolution::Waiting)
    }
}

/// What a session is told when its wait is over.
pub(super) fn continue_message(targets: &[store::WatchWebUntilDoneTarget]) -> String {
    let requested = targets
        .iter()
        .filter(|target| target.condition == Some(WatchWebTargetCondition::ChangesRequested))
        .map(|target| target.url.as_deref().unwrap_or(&target.reference))
        .collect::<Vec<_>>();
    if requested.is_empty() {
        return CONTINUE_MESSAGE.to_owned();
    }
    format!(
        "The wait is over because changes were requested on {}. Address the review, or decide how to proceed.",
        requested.join(", ")
    )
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
            let (id, reference) = match blocker.kind {
                // The target can be the task's internal ID; people know the task by its number.
                SessionBlockerKind::TqTask => {
                    (blocker.references.first(), blocker.references.get(1))
                }
                SessionBlockerKind::GithubIssue | SessionBlockerKind::GithubPullRequest => {
                    (blocker.url.as_ref(), None)
                }
            };
            store::WatchWebUntilDoneTarget {
                id: id.unwrap_or(target).clone(),
                kind: blocker_kind(blocker.kind).to_owned(),
                reference: reference.unwrap_or(target).clone(),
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
