use std::collections::HashMap;

use crate::commands::agent::watch_web::blockers::{SessionBlockerState, SessionBlockerView};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SessionBlockerSummary {
    pub(super) blockers: Vec<SessionBlockerView>,
    pub(super) waiting_count: Option<usize>,
    pub(super) failed_count: usize,
}

pub(super) fn summarize_task_blockers(
    task_id: Option<&str>,
    blockers_by_task: &HashMap<String, Vec<SessionBlockerView>>,
) -> SessionBlockerSummary {
    let blockers = task_id
        .and_then(|task_id| blockers_by_task.get(task_id))
        .cloned()
        .unwrap_or_default();
    let waiting_count = (!blockers.is_empty()).then(|| {
        blockers
            .iter()
            .filter(|blocker| blocker.is_waiting())
            .count()
    });
    let failed_count = blockers
        .iter()
        .filter(|blocker| blocker.state == SessionBlockerState::Failed)
        .count();

    SessionBlockerSummary {
        blockers,
        waiting_count,
        failed_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::watch_web::blockers::{SessionBlockerKind, SessionBlockerState};
    use rstest::rstest;

    #[rstest]
    #[case::waiting_and_failed_blockers(
        vec![
            SessionBlockerView {
                kind: SessionBlockerKind::TqTask,
                title: "Complete a prerequisite".to_string(),
                url: None,
                state: SessionBlockerState::Waiting,
                references: vec!["sample-task-id".to_string()],
            },
            SessionBlockerView {
                kind: SessionBlockerKind::GithubPullRequest,
                title: "https://github.com/sample-org/sample-repo/pull/12".to_string(),
                url: Some("https://github.com/sample-org/sample-repo/pull/12".to_string()),
                state: SessionBlockerState::Failed,
                references: vec!["https://github.com/sample-org/sample-repo/pull/12".to_string()],
            },
        ],
        Some(1),
        1,
    )]
    #[case::all_resolved_blockers(
        vec![SessionBlockerView {
            kind: SessionBlockerKind::GithubIssue,
            title: "A sample issue".to_string(),
            url: Some("https://github.com/sample-org/sample-repo/issues/17".to_string()),
            state: SessionBlockerState::Resolved,
            references: vec!["https://github.com/sample-org/sample-repo/issues/17".to_string()],
        }],
        Some(0),
        0,
    )]
    fn summarizes_the_selected_task_blockers(
        #[case] blockers: Vec<SessionBlockerView>,
        #[case] expected_waiting_count: Option<usize>,
        #[case] expected_failed_count: usize,
    ) {
        let actual = summarize_task_blockers(
            Some("task-primary"),
            &HashMap::from([("task-primary".to_string(), blockers.clone())]),
        );

        assert_eq!(
            actual,
            SessionBlockerSummary {
                blockers,
                waiting_count: expected_waiting_count,
                failed_count: expected_failed_count,
            },
        );
    }
}
