use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;

use crate::commands::agent::store;
use crate::commands::agent::tq_session_tasks::{
    SessionTask, build_all_tasks_by_session, fetch_session_tasks_with_parents,
    order_tasks_by_priority, task_priority_metadata,
};
use crate::infra::tq::TqClient;
use crate::infra::tq::{TqTaskDetails, TqTaskStatus};

pub(in crate::commands::agent::watch_web) type TqOperation<T> =
    Pin<Box<dyn Future<Output = anyhow::Result<T>> + Send + 'static>>;

pub(in crate::commands::agent::watch_web) trait TqBlockerOperations:
    Send + Sync
{
    fn find_task_for_session(
        &self,
        session_id: String,
        primary_task_id: Option<String>,
    ) -> TqOperation<Option<LinkedTqTask>>;
    fn add_blockers(&self, task_id: String, targets: Vec<String>) -> TqOperation<BlockerAddition>;
    fn resolve_targets(
        &self,
        task_id: String,
        targets: Vec<String>,
    ) -> TqOperation<Vec<store::WatchWebWaitTarget>>;
    fn remove_blockers(&self, task_id: String, targets: Vec<String>) -> TqOperation<()>;
}

pub(in crate::commands::agent::watch_web) struct BlockerAddition {
    pub(super) targets: Vec<String>,
    pub(super) newly_added_targets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::commands::agent::watch_web) struct LinkedTqTask {
    pub(in crate::commands::agent::watch_web) id: String,
    pub(in crate::commands::agent::watch_web) number: u32,
}

#[derive(Clone)]
pub(in crate::commands::agent::watch_web) struct LiveTqBlockerOperations;

impl TqBlockerOperations for LiveTqBlockerOperations {
    fn find_task_for_session(
        &self,
        session_id: String,
        primary_task_id: Option<String>,
    ) -> TqOperation<Option<LinkedTqTask>> {
        Box::pin(async move {
            let client =
                TqClient::detect().ok_or_else(|| anyhow::anyhow!("tq CLI is unavailable"))?;
            let session_ids = std::collections::HashSet::from([session_id.clone()]);
            let sessions = fetch_session_tasks_with_parents(&client, &session_ids)
                .await
                .map_err(anyhow::Error::msg)?;
            let mut tasks_by_session = build_all_tasks_by_session(sessions, &session_ids);
            let task_ids = tasks_by_session
                .values()
                .flatten()
                .map(|task| task.task_id.clone())
                .collect::<std::collections::HashSet<_>>();
            if !task_ids.is_empty() {
                let summaries = client
                    .list_tasks(&task_ids)
                    .await
                    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
                let (_, priority_order) = task_priority_metadata(summaries);
                order_tasks_by_priority(&mut tasks_by_session, &priority_order);
            }
            Ok(select_primary_task(
                &session_id,
                primary_task_id.as_deref(),
                &tasks_by_session,
            ))
        })
    }

    fn add_blockers(&self, task_id: String, targets: Vec<String>) -> TqOperation<BlockerAddition> {
        Box::pin(async move {
            let client =
                TqClient::detect().ok_or_else(|| anyhow::anyhow!("tq CLI is unavailable"))?;
            let mut canonical_ids = HashMap::new();
            for target in &targets {
                if !is_canonical_github_blocker_url(target) {
                    let task = client
                        .task_details(target)
                        .await
                        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
                    canonical_ids.insert(target.clone(), task.id);
                }
            }
            let targets = canonical_target_references(&targets, &canonical_ids);
            let newly_added_targets = client
                .add_task_blockers_with_new(&task_id, &targets)
                .await
                .map_err(anyhow::Error::from)?;
            Ok(BlockerAddition {
                targets,
                newly_added_targets,
            })
        })
    }

    fn resolve_targets(
        &self,
        task_id: String,
        targets: Vec<String>,
    ) -> TqOperation<Vec<store::WatchWebWaitTarget>> {
        Box::pin(async move {
            let client =
                TqClient::detect().ok_or_else(|| anyhow::anyhow!("tq CLI is unavailable"))?;
            let details = client
                .task_details(&task_id)
                .await
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            Ok(resolve_wait_targets(&details, &targets))
        })
    }

    fn remove_blockers(&self, task_id: String, targets: Vec<String>) -> TqOperation<()> {
        Box::pin(async move {
            TqClient
                .remove_task_blockers(&task_id, &targets)
                .await
                .map_err(Into::into)
        })
    }
}

fn resolve_wait_targets(
    details: &TqTaskDetails,
    targets: &[String],
) -> Vec<store::WatchWebWaitTarget> {
    targets
        .iter()
        .map(|target| {
            if let Some(task) = details
                .blocked_by
                .iter()
                .find(|task| task.id == *target || task.number.to_string() == *target)
            {
                return store::WatchWebWaitTarget {
                    id: task.id.clone(),
                    kind: store::WatchWebWaitTargetKind::TqTask,
                    // The target is the task's internal ID; people know the task by its number.
                    reference: task.number.to_string(),
                    title: task.title.clone(),
                    url: None,
                    state: task_blocker_state(task.status).to_owned(),
                    condition: None,
                };
            }

            let github_blocker = details
                .github_blockers
                .iter()
                .find(|blocker| blocker.url == *target);
            let github_link = details
                .github_links
                .iter()
                .find(|link| link.url.as_deref() == Some(target.as_str()));
            let github_reference = details
                .blocked_by_github_refs
                .iter()
                .any(|blocker| blocker.url == *target);
            if github_blocker.is_some() || github_link.is_some() || github_reference {
                let url = github_blocker
                    .map(|blocker| blocker.url.as_str())
                    .or_else(|| github_link.and_then(|link| link.url.as_deref()))
                    .unwrap_or(target);
                let kind = github_blocker
                    .and_then(|blocker| blocker.kind.as_deref())
                    .or_else(|| github_link.and_then(|link| link.kind.as_deref()));
                let title = github_blocker
                    .and_then(|blocker| blocker.title.clone())
                    .or_else(|| github_link.and_then(|link| link.title.clone()));
                let state = github_blocker
                    .map(|blocker| blocker.state.as_str())
                    .or_else(|| github_link.and_then(|link| link.state.as_deref()))
                    .filter(|state| !state.is_empty())
                    .unwrap_or("unknown");
                return store::WatchWebWaitTarget {
                    id: url.to_owned(),
                    kind: github_target_kind(kind, url),
                    reference: target.to_owned(),
                    title: title
                        .filter(|title| !title.is_empty())
                        .unwrap_or_else(|| url.to_owned()),
                    url: Some(url.to_owned()),
                    state: github_blocker_state(github_target_kind(kind, url), state).to_owned(),
                    condition: merge_condition(github_target_kind(kind, url)),
                };
            }

            fallback_wait_target(target)
        })
        .collect()
}

fn fallback_wait_target(target: &str) -> store::WatchWebWaitTarget {
    if let Some(path) = target.strip_prefix("https://github.com/") {
        let kind = if path.split('/').nth(2) == Some("pull") {
            store::WatchWebWaitTargetKind::GithubPullRequest
        } else {
            store::WatchWebWaitTargetKind::GithubIssue
        };
        store::WatchWebWaitTarget {
            id: target.to_owned(),
            kind,
            reference: target.to_owned(),
            title: target.to_owned(),
            url: Some(target.to_owned()),
            state: "waiting".to_owned(),
            condition: merge_condition(kind),
        }
    } else {
        store::WatchWebWaitTarget {
            id: target.to_owned(),
            kind: store::WatchWebWaitTargetKind::TqTask,
            reference: target.to_owned(),
            title: target.to_owned(),
            url: None,
            state: "waiting".to_owned(),
            condition: None,
        }
    }
}

fn merge_condition(kind: store::WatchWebWaitTargetKind) -> Option<store::WatchWebTargetCondition> {
    store::WatchWebTargetCondition::for_merge_wait(
        kind == store::WatchWebWaitTargetKind::GithubPullRequest,
    )
}

fn task_blocker_state(status: TqTaskStatus) -> &'static str {
    match status {
        TqTaskStatus::Completed => "resolved",
        TqTaskStatus::Todo | TqTaskStatus::Other => "waiting",
    }
}

fn github_target_kind(kind: Option<&str>, url: &str) -> store::WatchWebWaitTargetKind {
    match kind {
        Some("pull") | Some("pull_request") | Some("pullRequest") => {
            store::WatchWebWaitTargetKind::GithubPullRequest
        }
        Some("issue") => store::WatchWebWaitTargetKind::GithubIssue,
        _ if url.contains("/pull/") => store::WatchWebWaitTargetKind::GithubPullRequest,
        _ => store::WatchWebWaitTargetKind::GithubIssue,
    }
}

fn github_blocker_state(kind: store::WatchWebWaitTargetKind, state: &str) -> &'static str {
    match (kind, state) {
        (store::WatchWebWaitTargetKind::GithubPullRequest, "merged")
        | (store::WatchWebWaitTargetKind::GithubIssue, "closed") => "resolved",
        (store::WatchWebWaitTargetKind::GithubPullRequest, "closed") => "failed",
        _ => "waiting",
    }
}

#[cfg(test)]
mod resolve_wait_targets_tests {
    use rstest::rstest;

    use super::resolve_wait_targets;
    use crate::commands::agent::store::{
        WatchWebTargetCondition, WatchWebWaitTarget, WatchWebWaitTargetKind,
    };
    use crate::infra::tq::TqTaskDetails;

    #[rstest]
    #[case::tq_task_by_id("fixture-blocker-task-id")]
    #[case::tq_task_by_number("42")]
    fn resolves_wait_targets_with_tq_and_github_metadata(#[case] task_target: &str) {
        let issue_url = "https://github.com/fixture-team/sample-project/issues/73";
        let pull_request_url = "https://github.com/fixture-team/sample-project/pull/91";
        let details: TqTaskDetails = serde_json::from_value(serde_json::json!({
            "id": "fixture-current-task-id",
            "number": 41,
            "blockedBy": [{
                "id": "fixture-blocker-task-id",
                "number": 42,
                "title": "Complete a fixture task",
                "status": "todo"
            }],
            "blockedByGithubRefs": [{
                "owner": "fixture-team",
                "repo": "sample-project",
                "number": 73,
                "url": issue_url
            }],
            "githubBlockers": [
                {
                    "url": issue_url,
                    "state": "open",
                    "kind": "issue",
                    "title": "Resolve a fixture issue"
                },
                {
                    "url": pull_request_url,
                    "state": "merged",
                    "kind": "pull_request",
                    "title": "Merge a fixture change"
                }
            ]
        }))
        .unwrap();

        assert_eq!(
            resolve_wait_targets(
                &details,
                &[
                    task_target.to_owned(),
                    issue_url.to_owned(),
                    pull_request_url.to_owned(),
                ],
            ),
            vec![
                WatchWebWaitTarget {
                    id: "fixture-blocker-task-id".to_owned(),
                    kind: WatchWebWaitTargetKind::TqTask,
                    reference: "42".to_owned(),
                    title: "Complete a fixture task".to_owned(),
                    url: None,
                    state: "waiting".to_owned(),
                    condition: None,
                },
                WatchWebWaitTarget {
                    id: issue_url.to_owned(),
                    kind: WatchWebWaitTargetKind::GithubIssue,
                    reference: issue_url.to_owned(),
                    title: "Resolve a fixture issue".to_owned(),
                    url: Some(issue_url.to_owned()),
                    state: "waiting".to_owned(),
                    condition: None,
                },
                WatchWebWaitTarget {
                    id: pull_request_url.to_owned(),
                    kind: WatchWebWaitTargetKind::GithubPullRequest,
                    reference: pull_request_url.to_owned(),
                    title: "Merge a fixture change".to_owned(),
                    url: Some(pull_request_url.to_owned()),
                    state: "resolved".to_owned(),
                    condition: Some(WatchWebTargetCondition::Merged),
                },
            ],
        );
    }
}

fn canonical_target_references(
    targets: &[String],
    canonical_ids: &HashMap<String, String>,
) -> Vec<String> {
    targets
        .iter()
        .map(|target| canonical_ids.get(target).unwrap_or(target).clone())
        .collect()
}

fn select_primary_task(
    session_id: &str,
    saved_task_id: Option<&str>,
    tasks_by_session: &std::collections::HashMap<String, Vec<SessionTask>>,
) -> Option<LinkedTqTask> {
    let tasks = tasks_by_session.get(session_id)?;
    let selected_task_id = super::super::sessions::primary_task_id(
        saved_task_id,
        tasks.iter().map(|task| task.task_id.as_str()),
    )?;
    tasks
        .iter()
        .find(|task| task.task_id == selected_task_id)
        .map(|task| LinkedTqTask {
            id: task.task_id.clone(),
            number: task.task_number,
        })
}

pub(super) fn is_until_done_target(target: &str) -> bool {
    !target.is_empty()
        && !target.contains(',')
        && (is_tq_task_number(target)
            || uuid::Uuid::parse_str(target).is_ok_and(|id| id.to_string() == target)
            || is_canonical_github_blocker_url(target))
}

fn is_tq_task_number(target: &str) -> bool {
    target
        .parse::<u32>()
        .is_ok_and(|number| number > 0 && target.bytes().all(|byte| byte.is_ascii_digit()))
}

pub(in crate::commands::agent::watch_web) fn is_canonical_github_blocker_url(target: &str) -> bool {
    let Some(path) = target.strip_prefix("https://github.com/") else {
        return false;
    };
    let segments = path.split('/').collect::<Vec<_>>();
    if segments.len() != 4 {
        return false;
    }
    let [owner, repository, kind, number] = segments.as_slice() else {
        return false;
    };
    let valid_owner = !owner.is_empty()
        && owner
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    let valid_repository = !repository.is_empty()
        && repository
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    let valid_kind = matches!(*kind, "issues" | "pull");
    let valid_number = number
        .parse::<u32>()
        .is_ok_and(|value| value > 0 && value.to_string() == *number);
    valid_owner && valid_repository && valid_kind && valid_number
}

pub(super) fn targets_contain_task(targets: &[String], task: &LinkedTqTask) -> bool {
    targets.iter().any(|target| {
        target == &task.id
            || uuid::Uuid::parse_str(target)
                .is_ok_and(|id| uuid::Uuid::parse_str(&task.id).is_ok_and(|task_id| id == task_id))
            || target
                .parse::<u32>()
                .is_ok_and(|number| number == task.number)
    })
}

pub(super) fn load_primary_task_id(
    state: &super::SessionStateStore,
    id: &str,
) -> Result<Option<String>, axum::http::StatusCode> {
    let sessions_dir = match &state.sessions_dir {
        Some(dir) => dir.clone(),
        None => store::sessions_dir().map_err(|error| {
            tracing::error!(%error, session_id = %id, "failed to resolve session storage");
            axum::http::StatusCode::INTERNAL_SERVER_ERROR
        })?,
    };
    saved_primary_task_id(&sessions_dir, id).map_err(|error| {
        tracing::error!(%error, session_id = %id, "failed to read session task state");
        axum::http::StatusCode::INTERNAL_SERVER_ERROR
    })
}

pub(in crate::commands::agent::watch_web) fn saved_primary_task_id(
    sessions_dir: &Path,
    session_id: &str,
) -> anyhow::Result<Option<String>> {
    Ok(store::watch_web_session_states_from(sessions_dir)?
        .into_iter()
        .find(|session_state| session_state.session_id == session_id)
        .and_then(|session_state| session_state.primary_task_id))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::commands::agent::tq_session_tasks::{SessionTask, order_tasks_by_priority};
    use rstest::rstest;

    use super::{LinkedTqTask, canonical_target_references, select_primary_task};

    #[test]
    fn canonicalizes_tq_numbers_and_keeps_github_urls_as_references() {
        assert_eq!(
            canonical_target_references(
                &[
                    "42".to_owned(),
                    "https://github.com/sample-org/demo-repo/issues/18".to_owned(),
                ],
                &HashMap::from([("42".to_owned(), "canonical-task-id".to_owned())]),
            ),
            vec![
                "canonical-task-id".to_owned(),
                "https://github.com/sample-org/demo-repo/issues/18".to_owned(),
            ],
        );
    }

    #[rstest]
    #[case::primary_uses_priority_order(None, "task-high", 11)]
    #[case::saved_primary_wins(Some("task-low"), "task-low", 12)]
    fn selects_the_same_task_from_priority_ordered_session_links(
        #[case] saved_task_id: Option<&str>,
        #[case] expected_task_id: &str,
        #[case] expected_task_number: u32,
    ) {
        let mut tasks_by_session = HashMap::from([(
            "session-a".to_string(),
            vec![
                SessionTask {
                    task_id: "task-low".to_string(),
                    task_number: 12,
                    task_title: "Lower priority task".to_string(),
                    parent_task_id: None,
                    is_closed: false,
                },
                SessionTask {
                    task_id: "task-high".to_string(),
                    task_number: 11,
                    task_title: "Higher priority task".to_string(),
                    parent_task_id: None,
                    is_closed: false,
                },
            ],
        )]);
        order_tasks_by_priority(
            &mut tasks_by_session,
            &HashMap::from([("task-high".to_string(), 0), ("task-low".to_string(), 1)]),
        );

        assert_eq!(
            select_primary_task("session-a", saved_task_id, &tasks_by_session),
            Some(LinkedTqTask {
                id: expected_task_id.to_string(),
                number: expected_task_number,
            }),
        );
    }
}
