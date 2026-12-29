use std::collections::HashMap;

use crate::commands::agent::store::WatchWebSessionState;
use crate::commands::agent::watch_web::approvals;
use crate::commands::agent::watch_web::blockers::{
    SessionBlockerState, SessionBlockerView, blocker_from_target,
};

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
    summarize_blocker_views(blockers)
}

pub(super) fn summarize_target_blockers(
    blockers: &[SessionBlockerView],
    targets: &[String],
) -> SessionBlockerSummary {
    let mut matched = blockers
        .iter()
        .filter(|blocker| {
            blocker
                .references
                .iter()
                .any(|reference| targets.iter().any(|target| target == reference))
        })
        .cloned()
        .collect::<Vec<_>>();
    // Until GitHub has been asked about an approval target, it is still
    // waited for, even when every other target is done.
    let unknown = targets
        .iter()
        .filter(|target| approvals::parse(target).is_some())
        .filter(|target| {
            !blockers
                .iter()
                .any(|blocker| blocker.references.contains(target))
        })
        .map(|target| blocker_from_target(target))
        .collect::<Vec<_>>();
    matched.extend(unknown);
    summarize_blocker_views(matched)
}

fn summarize_blocker_views(blockers: Vec<SessionBlockerView>) -> SessionBlockerSummary {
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

pub(super) fn until_done_targets_for_session<'a>(
    state: Option<&'a WatchWebSessionState>,
    task_id: Option<&str>,
) -> Option<&'a [String]> {
    let task_id = task_id?;
    let state = state?;
    if state.blocker_later_disabled || state.until_done_task_id.as_deref() != Some(task_id) {
        return None;
    }
    state.until_done_targets.as_deref()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::watch_web::blockers::{SessionBlockerKind, SessionBlockerState};
    use rstest::{fixture, rstest};

    #[rstest]
    #[case::waiting_and_failed_blockers(
        vec![
            SessionBlockerView {
                kind: SessionBlockerKind::TqTask,
                title: "Complete a prerequisite".to_string(),
                url: None,
                state: SessionBlockerState::Waiting,
                condition: None,
                references: vec!["sample-task-id".to_string()],
            },
            SessionBlockerView {
                kind: SessionBlockerKind::GithubPullRequest,
                title: "https://github.com/sample-org/sample-repo/pull/12".to_string(),
                url: Some("https://github.com/sample-org/sample-repo/pull/12".to_string()),
                state: SessionBlockerState::Failed,
                condition: None,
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
            condition: None,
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

    #[fixture]
    fn blocker_catalog() -> Vec<SessionBlockerView> {
        vec![
            SessionBlockerView {
                kind: SessionBlockerKind::TqTask,
                title: "Selected task prerequisite".to_string(),
                url: None,
                state: SessionBlockerState::Waiting,
                condition: None,
                references: vec!["selected-task-id".to_string(), "51".to_string()],
            },
            SessionBlockerView {
                kind: SessionBlockerKind::TqTask,
                title: "Unrelated task prerequisite".to_string(),
                url: None,
                state: SessionBlockerState::Failed,
                condition: None,
                references: vec!["other-task-id".to_string(), "52".to_string()],
            },
            SessionBlockerView {
                kind: SessionBlockerKind::GithubPullRequest,
                title: "Selected change".to_string(),
                url: Some("https://github.com/sample-org/sample-repo/pull/12".to_string()),
                state: SessionBlockerState::Resolved,
                condition: None,
                references: vec!["https://github.com/sample-org/sample-repo/pull/12".to_string()],
            },
        ]
    }

    #[rstest]
    #[case::matches_tq_task_id(
        vec!["selected-task-id".to_string()],
        SessionBlockerSummary {
            blockers: vec![SessionBlockerView {
                kind: SessionBlockerKind::TqTask,
                title: "Selected task prerequisite".to_string(),
                url: None,
                state: SessionBlockerState::Waiting,
                condition: None,
                references: vec!["selected-task-id".to_string(), "51".to_string()],
            }],
            waiting_count: Some(1),
            failed_count: 0,
        },
    )]
    #[case::matches_tq_task_number(
        vec!["51".to_string()],
        SessionBlockerSummary {
            blockers: vec![SessionBlockerView {
                kind: SessionBlockerKind::TqTask,
                title: "Selected task prerequisite".to_string(),
                url: None,
                state: SessionBlockerState::Waiting,
                condition: None,
                references: vec!["selected-task-id".to_string(), "51".to_string()],
            }],
            waiting_count: Some(1),
            failed_count: 0,
        },
    )]
    #[case::matches_github_url(
        vec!["https://github.com/sample-org/sample-repo/pull/12".to_string()],
        SessionBlockerSummary {
            blockers: vec![SessionBlockerView {
                kind: SessionBlockerKind::GithubPullRequest,
                title: "Selected change".to_string(),
                url: Some("https://github.com/sample-org/sample-repo/pull/12".to_string()),
                state: SessionBlockerState::Resolved,
                condition: None,
                references: vec!["https://github.com/sample-org/sample-repo/pull/12".to_string()],
            }],
            waiting_count: Some(0),
            failed_count: 0,
        },
    )]
    #[case::approval_without_a_known_state(
        vec!["approved:https://github.com/sample-org/sample-repo/pull/12".to_string()],
        SessionBlockerSummary {
            blockers: vec![SessionBlockerView {
                kind: SessionBlockerKind::GithubPullRequest,
                title: "https://github.com/sample-org/sample-repo/pull/12".to_string(),
                url: Some("https://github.com/sample-org/sample-repo/pull/12".to_string()),
                state: SessionBlockerState::Waiting,
                condition: Some(crate::commands::agent::store::WatchWebTargetCondition::Approved),
                references: vec![
                    "approved:https://github.com/sample-org/sample-repo/pull/12".to_string(),
                ],
            }],
            waiting_count: Some(1),
            failed_count: 0,
        },
    )]
    #[case::unmatched_target(
        vec!["missing-target".to_string()],
        SessionBlockerSummary {
            blockers: Vec::new(),
            waiting_count: None,
            failed_count: 0,
        },
    )]
    fn summarizes_only_the_requested_blockers(
        blocker_catalog: Vec<SessionBlockerView>,
        #[case] targets: Vec<String>,
        #[case] expected: SessionBlockerSummary,
    ) {
        assert_eq!(
            summarize_target_blockers(&blocker_catalog, &targets),
            expected,
        );
    }

    #[rstest]
    fn until_done_targets_are_scoped_to_each_session() {
        let state_a = WatchWebSessionState {
            session_id: "session-a".to_string(),
            later_until: None,
            activity_snapshot: None,
            until_activity: false,
            blocker_later_disabled: false,
            until_done_task_id: Some("shared-task".to_string()),
            until_done_targets: Some(vec!["target-a".to_string()]),
            until_done_registered_at: None,
            is_today: false,
            is_compacting: false,
            compacting_started_at: None,
            compaction_estimate_seconds: None,
            restart_when_idle: false,
            primary_task_id: None,
        };
        let state_b = WatchWebSessionState {
            session_id: "session-b".to_string(),
            until_done_task_id: None,
            until_done_targets: None,
            ..state_a.clone()
        };

        let expected_targets = vec!["target-a".to_string()];
        assert_eq!(
            (
                until_done_targets_for_session(Some(&state_a), Some("shared-task")),
                until_done_targets_for_session(Some(&state_b), Some("shared-task")),
                until_done_targets_for_session(Some(&state_a), Some("new-task")),
            ),
            (Some(expected_targets.as_slice()), None, None),
        );
    }
}
