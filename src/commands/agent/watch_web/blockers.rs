use serde::Serialize;

use super::approvals;
use crate::commands::agent::store::WatchWebTargetCondition;
use crate::infra::tq::{TqGithubBlocker, TqTaskDetails, TqTaskStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SessionBlockerKind {
    TqTask,
    GithubIssue,
    GithubPullRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SessionBlockerState {
    Waiting,
    Resolved,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SessionBlockerView {
    pub(super) kind: SessionBlockerKind,
    pub(super) title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) url: Option<String>,
    pub(super) state: SessionBlockerState,
    /// Reported on until-done targets, not on a session's blockers.
    #[serde(skip)]
    pub(super) condition: Option<WatchWebTargetCondition>,
    #[serde(skip)]
    pub(super) references: Vec<String>,
}

impl SessionBlockerView {
    pub(super) fn is_waiting(&self) -> bool {
        self.state == SessionBlockerState::Waiting
    }
}

pub(super) fn blockers_from_task_details(details: &TqTaskDetails) -> Vec<SessionBlockerView> {
    let mut blockers = details
        .blocked_by
        .iter()
        .map(|blocker| SessionBlockerView {
            kind: SessionBlockerKind::TqTask,
            title: blocker.title.clone(),
            url: None,
            state: if blocker.status == TqTaskStatus::Completed {
                SessionBlockerState::Resolved
            } else {
                SessionBlockerState::Waiting
            },
            condition: None,
            references: vec![blocker.id.clone(), blocker.number.to_string()],
        })
        .collect::<Vec<_>>();
    blockers.extend(details.github_blockers.iter().map(github_blocker_view));
    blockers.extend(
        details
            .blocked_by_github_refs
            .iter()
            .filter(|reference| {
                !details
                    .github_blockers
                    .iter()
                    .any(|blocker| blocker.url == reference.url)
            })
            .map(|reference| SessionBlockerView {
                kind: github_kind(None, &reference.url),
                title: reference.url.clone(),
                url: Some(reference.url.clone()),
                state: SessionBlockerState::Waiting,
                condition: merge_condition(github_kind(None, &reference.url)),
                references: vec![reference.url.clone()],
            }),
    );
    blockers
}

fn github_blocker_view(blocker: &TqGithubBlocker) -> SessionBlockerView {
    let kind = github_kind(blocker.kind.as_deref(), &blocker.url);
    let state = match (kind, blocker.state.as_str()) {
        (SessionBlockerKind::GithubPullRequest, "merged")
        | (SessionBlockerKind::GithubIssue, "closed") => SessionBlockerState::Resolved,
        (SessionBlockerKind::GithubPullRequest, "closed") => SessionBlockerState::Failed,
        _ => SessionBlockerState::Waiting,
    };
    SessionBlockerView {
        kind,
        title: blocker.title.clone().unwrap_or_else(|| blocker.url.clone()),
        url: Some(blocker.url.clone()),
        state,
        condition: merge_condition(kind),
        references: vec![blocker.url.clone()],
    }
}

pub(super) fn blocker_from_target(target: &str) -> SessionBlockerView {
    let approval = approvals::parse(target);
    let url = approval.as_ref().map_or(target, |approval| approval.url);
    let is_github = url.starts_with("https://github.com/");
    let kind = if is_github {
        github_kind(None, url)
    } else {
        SessionBlockerKind::TqTask
    };
    SessionBlockerView {
        kind,
        title: url.to_string(),
        url: is_github.then(|| url.to_string()),
        state: SessionBlockerState::Waiting,
        condition: if approval.is_some() {
            Some(WatchWebTargetCondition::Approved)
        } else {
            merge_condition(kind)
        },
        references: vec![target.to_string()],
    }
}

/// The condition of a target that is not waited on for approval.
pub(super) fn merge_condition(kind: SessionBlockerKind) -> Option<WatchWebTargetCondition> {
    (kind == SessionBlockerKind::GithubPullRequest).then_some(WatchWebTargetCondition::Merged)
}

fn github_kind(kind: Option<&str>, url: &str) -> SessionBlockerKind {
    match kind {
        Some("issue") => SessionBlockerKind::GithubIssue,
        Some("pull_request") => SessionBlockerKind::GithubPullRequest,
        _ if url.contains("/pull/") => SessionBlockerKind::GithubPullRequest,
        _ => SessionBlockerKind::GithubIssue,
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::open_issue(
        "issue",
        "open",
        SessionBlockerKind::GithubIssue,
        SessionBlockerState::Waiting
    )]
    #[case::closed_issue(
        "issue",
        "closed",
        SessionBlockerKind::GithubIssue,
        SessionBlockerState::Resolved
    )]
    #[case::open_pull_request(
        "pull_request",
        "open",
        SessionBlockerKind::GithubPullRequest,
        SessionBlockerState::Waiting
    )]
    #[case::merged_pull_request(
        "pull_request",
        "merged",
        SessionBlockerKind::GithubPullRequest,
        SessionBlockerState::Resolved
    )]
    #[case::closed_unmerged_pull_request(
        "pull_request",
        "closed",
        SessionBlockerKind::GithubPullRequest,
        SessionBlockerState::Failed
    )]
    fn maps_github_blocker_state(
        #[case] kind: &str,
        #[case] state: &str,
        #[case] expected_kind: SessionBlockerKind,
        #[case] expected_state: SessionBlockerState,
    ) {
        let details = TqTaskDetails {
            id: "task-current".to_string(),
            number: 50,
            blocked_by: Vec::new(),
            blocked_by_github_refs: Vec::new(),
            github_blockers: vec![TqGithubBlocker {
                url: "https://github.com/sample-org/demo-repo/pull/18".to_string(),
                state: state.to_string(),
                kind: Some(kind.to_string()),
                title: Some("Sample blocker".to_string()),
            }],
            github_links: Vec::new(),
            subtasks: Vec::new(),
        };

        assert_eq!(
            blockers_from_task_details(&details),
            vec![SessionBlockerView {
                kind: expected_kind,
                title: "Sample blocker".to_string(),
                url: Some("https://github.com/sample-org/demo-repo/pull/18".to_string()),
                state: expected_state,
                condition: (expected_kind == SessionBlockerKind::GithubPullRequest)
                    .then_some(WatchWebTargetCondition::Merged),
                references: vec!["https://github.com/sample-org/demo-repo/pull/18".to_string()],
            }],
        );
    }

    #[rstest]
    #[case::open_tq_task(TqTaskStatus::Todo, SessionBlockerState::Waiting)]
    #[case::completed_tq_task(TqTaskStatus::Completed, SessionBlockerState::Resolved)]
    #[case::unknown_tq_task(TqTaskStatus::Other, SessionBlockerState::Waiting)]
    fn maps_tq_task_blocker_state(
        #[case] status: TqTaskStatus,
        #[case] expected_state: SessionBlockerState,
    ) {
        let details = TqTaskDetails {
            id: "task-current".to_string(),
            number: 50,
            blocked_by: vec![crate::infra::tq::TqTaskBlocker {
                id: "task-blocker".to_string(),
                number: 51,
                title: "Sample prerequisite".to_string(),
                status,
            }],
            blocked_by_github_refs: Vec::new(),
            github_blockers: Vec::new(),
            github_links: Vec::new(),
            subtasks: Vec::new(),
        };

        assert_eq!(
            blockers_from_task_details(&details),
            vec![SessionBlockerView {
                kind: SessionBlockerKind::TqTask,
                title: "Sample prerequisite".to_string(),
                url: None,
                state: expected_state,
                condition: None,
                references: vec!["task-blocker".to_string(), "51".to_string()],
            }],
        );
    }
}
