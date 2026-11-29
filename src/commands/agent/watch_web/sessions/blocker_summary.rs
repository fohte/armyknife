use std::collections::{HashMap, HashSet};

use crate::commands::agent::store::WatchWebSessionState;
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
    summarize_blocker_views(blockers)
}

pub(super) fn summarize_target_blockers(
    blockers: &[SessionBlockerView],
    targets: &[String],
) -> SessionBlockerSummary {
    let blockers = blockers
        .iter()
        .filter(|blocker| {
            blocker
                .references
                .iter()
                .any(|reference| targets.iter().any(|target| target == reference))
        })
        .cloned()
        .collect();
    summarize_blocker_views(blockers)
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ResolvedUntilDoneWait {
    pub(super) session_id: String,
    pub(super) task_id: String,
    pub(super) targets: Vec<String>,
}

pub(super) fn resolved_until_done_waits(
    states: &[WatchWebSessionState],
    blockers_by_task: &HashMap<String, Vec<SessionBlockerView>>,
    fresh_blocker_task_ids: &HashSet<String>,
) -> Vec<ResolvedUntilDoneWait> {
    states
        .iter()
        .filter_map(|state| {
            let task_id = state.until_done_task_id.as_ref()?;
            let targets = state.until_done_targets.as_ref()?;
            if !fresh_blocker_task_ids.contains(task_id) {
                return None;
            }
            let task_blockers = blockers_by_task.get(task_id)?;
            let all_targets_match = targets.iter().all(|target| {
                task_blockers.iter().any(|blocker| {
                    blocker
                        .references
                        .iter()
                        .any(|reference| reference == target)
                })
            });
            if !all_targets_match {
                return None;
            }
            let target_blockers = summarize_target_blockers(task_blockers, targets);
            (!target_blockers.blockers.is_empty()
                && target_blockers
                    .blockers
                    .iter()
                    .all(|blocker| blocker.state == SessionBlockerState::Resolved))
            .then(|| ResolvedUntilDoneWait {
                session_id: state.session_id.clone(),
                task_id: task_id.clone(),
                targets: targets.clone(),
            })
        })
        .collect()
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

    #[fixture]
    fn blocker_catalog() -> Vec<SessionBlockerView> {
        vec![
            SessionBlockerView {
                kind: SessionBlockerKind::TqTask,
                title: "Selected task prerequisite".to_string(),
                url: None,
                state: SessionBlockerState::Waiting,
                references: vec!["selected-task-id".to_string(), "51".to_string()],
            },
            SessionBlockerView {
                kind: SessionBlockerKind::TqTask,
                title: "Unrelated task prerequisite".to_string(),
                url: None,
                state: SessionBlockerState::Failed,
                references: vec!["other-task-id".to_string(), "52".to_string()],
            },
            SessionBlockerView {
                kind: SessionBlockerKind::GithubPullRequest,
                title: "Selected change".to_string(),
                url: Some("https://github.com/sample-org/sample-repo/pull/12".to_string()),
                state: SessionBlockerState::Resolved,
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
                references: vec!["https://github.com/sample-org/sample-repo/pull/12".to_string()],
            }],
            waiting_count: Some(0),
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
            is_today: false,
            is_compacting: false,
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

    #[fixture]
    fn until_done_state() -> WatchWebSessionState {
        WatchWebSessionState {
            session_id: "session-a".to_string(),
            later_until: None,
            activity_snapshot: None,
            until_activity: false,
            blocker_later_disabled: false,
            until_done_task_id: Some("shared-task".to_string()),
            until_done_targets: Some(vec!["selected-task-id".to_string()]),
            is_today: false,
            is_compacting: false,
            primary_task_id: None,
        }
    }

    #[rstest]
    #[case::target_resolved(Some(SessionBlockerState::Resolved), true, true, false, true)]
    #[case::stale_resolved_target(Some(SessionBlockerState::Resolved), false, true, false, false)]
    #[case::target_waiting(Some(SessionBlockerState::Waiting), true, true, false, false)]
    #[case::target_failed(Some(SessionBlockerState::Failed), true, true, false, false)]
    #[case::target_removed(None, true, true, false, false)]
    #[case::unrelated_resolved_blocker_does_not_clear_wait(
        Some(SessionBlockerState::Resolved),
        true,
        false,
        false,
        false
    )]
    #[case::one_resolved_match_and_one_missing_target_keeps_wait(
        Some(SessionBlockerState::Resolved),
        true,
        true,
        true,
        false
    )]
    fn resolved_targets_release_the_saved_wait(
        until_done_state: WatchWebSessionState,
        blocker_catalog: Vec<SessionBlockerView>,
        #[case] target_state: Option<SessionBlockerState>,
        #[case] blocker_data_is_fresh: bool,
        #[case] blocker_matches_target: bool,
        #[case] additional_target_is_missing: bool,
        #[case] should_clear: bool,
    ) {
        let mut until_done_state = until_done_state;
        if additional_target_is_missing {
            until_done_state
                .until_done_targets
                .as_mut()
                .expect("fixture should have until-done targets")
                .push("missing-target".to_string());
        }
        let target_blockers = target_state
            .map(|state| {
                let mut target = blocker_catalog[usize::from(!blocker_matches_target)].clone();
                target.state = state;
                vec![target]
            })
            .unwrap_or_default();
        let blockers = HashMap::from([("shared-task".to_string(), target_blockers)]);
        let expected = if should_clear {
            vec![ResolvedUntilDoneWait {
                session_id: "session-a".to_string(),
                task_id: "shared-task".to_string(),
                targets: vec!["selected-task-id".to_string()],
            }]
        } else {
            Vec::new()
        };
        let fresh_task_ids = if blocker_data_is_fresh {
            HashSet::from(["shared-task".to_string()])
        } else {
            HashSet::new()
        };

        assert_eq!(
            resolved_until_done_waits(&[until_done_state], &blockers, &fresh_task_ids),
            expected
        );
    }
}
