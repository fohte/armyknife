//! What a session's own wait (`a agent status set --until`) is on, for the session list.

use serde::Serialize;

use crate::commands::agent::store::{WatchWebTargetCondition, WatchWebUntilDoneTarget};
use crate::commands::agent::types::{AgentWait, ObservedTarget, WaitTarget};
use crate::commands::agent::wait::Progress;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct AgentWaitView {
    /// Shaped as the targets of a wait until done, so that both can be shown alike.
    targets: Vec<WatchWebUntilDoneTarget>,
}

impl AgentWaitView {
    pub(super) fn new(wait: &AgentWait) -> Option<Self> {
        let unobserved = ObservedTarget::default();
        (!wait.targets.is_empty()).then(|| Self {
            targets: wait
                .targets
                .iter()
                .enumerate()
                .map(|(index, target)| {
                    target_view(target, wait.observed.get(index).unwrap_or(&unobserved))
                })
                .collect(),
        })
    }
}

fn target_view(target: &WaitTarget, observed: &ObservedTarget) -> WatchWebUntilDoneTarget {
    let (kind, url, condition) = match target {
        WaitTarget::PullRequest { .. } => (
            "github_pull_request",
            target.pull_request_url(),
            Some(WatchWebTargetCondition::Merged),
        ),
        WaitTarget::PullRequestApproval { .. } => (
            "github_pull_request",
            target.pull_request_url(),
            Some(WatchWebTargetCondition::Approved),
        ),
        WaitTarget::Issue {
            owner,
            repo,
            number,
        } => (
            "github_issue",
            Some(format!("https://github.com/{owner}/{repo}/issues/{number}")),
            None,
        ),
        WaitTarget::TqTask { .. } => ("tq_task", None, None),
    };
    let (id, reference) = match (target, &url) {
        (WaitTarget::TqTask { number }, _) => (
            observed
                .task_id
                .clone()
                .unwrap_or_else(|| number.to_string()),
            number.to_string(),
        ),
        (_, Some(url)) => (url.clone(), url.clone()),
        (_, None) => (target.to_string(), target.to_string()),
    };
    let (state, outcome) = match observed.progress {
        Progress::Pending | Progress::Unknown => ("waiting", condition),
        Progress::Merged => ("resolved", Some(WatchWebTargetCondition::Merged)),
        Progress::Approved => ("resolved", Some(WatchWebTargetCondition::Approved)),
        Progress::ChangesRequested => ("resolved", Some(WatchWebTargetCondition::ChangesRequested)),
        Progress::Closed | Progress::Completed => ("resolved", None),
        Progress::ClosedWithoutMerging => ("failed", condition),
        Progress::NotFound => ("failed", Some(WatchWebTargetCondition::NotFound)),
    };
    WatchWebUntilDoneTarget {
        id,
        kind: kind.to_owned(),
        reference,
        title: observed.title.clone().unwrap_or_else(|| target.to_string()),
        url,
        state: state.to_owned(),
        // Only pull requests have a condition.
        condition: condition.and(outcome),
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::commands::agent::wait::testing::merge_target;

    const PR_URL: &str = "https://github.com/example-org/sample/pull/1";
    const ISSUE_URL: &str = "https://github.com/example-org/sample/issues/2";

    fn approval_target() -> WaitTarget {
        WaitTarget::PullRequestApproval {
            owner: "example-org".to_string(),
            repo: "sample".to_string(),
            number: 1,
        }
    }

    #[rstest]
    #[case::merge_pending(
        merge_target(1),
        Progress::Pending,
        "waiting",
        Some(WatchWebTargetCondition::Merged)
    )]
    #[case::approval_pending(
        approval_target(),
        Progress::Pending,
        "waiting",
        Some(WatchWebTargetCondition::Approved)
    )]
    #[case::merged_before_approval(
        approval_target(),
        Progress::Merged,
        "resolved",
        Some(WatchWebTargetCondition::Merged)
    )]
    #[case::approved(
        approval_target(),
        Progress::Approved,
        "resolved",
        Some(WatchWebTargetCondition::Approved)
    )]
    #[case::changes_requested(
        merge_target(1),
        Progress::ChangesRequested,
        "resolved",
        Some(WatchWebTargetCondition::ChangesRequested)
    )]
    #[case::closed_without_merging(
        approval_target(),
        Progress::ClosedWithoutMerging,
        "failed",
        Some(WatchWebTargetCondition::Approved)
    )]
    #[case::missing(
        merge_target(1),
        Progress::NotFound,
        "failed",
        Some(WatchWebTargetCondition::NotFound)
    )]
    fn shows_how_far_a_pull_request_is(
        #[case] target: WaitTarget,
        #[case] progress: Progress,
        #[case] state: &str,
        #[case] condition: Option<WatchWebTargetCondition>,
    ) {
        let observed = ObservedTarget {
            progress,
            title: Some("Sample change".to_string()),
            task_id: None,
        };

        assert_eq!(
            target_view(&target, &observed),
            WatchWebUntilDoneTarget {
                id: PR_URL.to_string(),
                kind: "github_pull_request".to_string(),
                reference: PR_URL.to_string(),
                title: "Sample change".to_string(),
                url: Some(PR_URL.to_string()),
                state: state.to_string(),
                condition,
            },
        );
    }

    #[rstest]
    #[case::unobserved_issue(
        WaitTarget::Issue {
            owner: "example-org".to_string(),
            repo: "sample".to_string(),
            number: 2,
        },
        ObservedTarget::default(),
        [ISSUE_URL, "github_issue", ISSUE_URL, "example-org/sample#2", "waiting"],
        Some(ISSUE_URL)
    )]
    #[case::unobserved_task(
        WaitTarget::TqTask { number: 2 },
        ObservedTarget::default(),
        ["2", "tq_task", "2", "tq-2", "waiting"],
        None
    )]
    #[case::completed_task(
        WaitTarget::TqTask { number: 2 },
        ObservedTarget {
            progress: Progress::Completed,
            title: Some("Sample task".to_string()),
            task_id: Some("sample-task-id".to_string()),
        },
        ["sample-task-id", "tq_task", "2", "Sample task", "resolved"],
        None
    )]
    #[case::missing_task(
        WaitTarget::TqTask { number: 2 },
        ObservedTarget {
            progress: Progress::NotFound,
            ..ObservedTarget::default()
        },
        ["2", "tq_task", "2", "tq-2", "failed"],
        None
    )]
    fn shows_issues_and_tasks_without_a_condition(
        #[case] target: WaitTarget,
        #[case] observed: ObservedTarget,
        #[case] fields: [&str; 5],
        #[case] url: Option<&str>,
    ) {
        let [id, kind, reference, title, state] = fields;

        assert_eq!(
            target_view(&target, &observed),
            WatchWebUntilDoneTarget {
                id: id.to_string(),
                kind: kind.to_string(),
                reference: reference.to_string(),
                title: title.to_string(),
                url: url.map(str::to_string),
                state: state.to_string(),
                condition: None,
            },
        );
    }
}
