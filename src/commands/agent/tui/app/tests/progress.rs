use std::collections::HashMap;

use super::super::{App, ProgressScopeKind};
use super::{create_test_app, create_test_session_at};
use crate::commands::agent::tui::progress::{
    FetchedDelegate, FetchedProgress, PrProgressRow, ProgressFetchScope, ProgressMark, ProgressRow,
    ProgressSelectionKey, StageMarks, WorkProgressRow, build_progress_rows,
};
use crate::commands::agent::tui::progress_batches::{
    ImplementationPlan, append_submitted_pull_requests, build_implementation_plan,
    session_progress_plan,
};
use crate::commands::agent::tui::session_rows::SessionTask;
use crate::commands::agent::tui::tq_snapshot::TqSnapshot;
use crate::commands::agent::types::{Session, SessionStatus};
use crate::infra::github::{PrCiState, PrInfo, PrProgressInfo, PrState};
use crate::infra::tq::{TqChecklist, TqChecklistItem, TqGithubLink};
use crate::shared::config::AgentConfig;
use chrono::{DateTime, TimeZone, Utc};
use rstest::{fixture, rstest};

#[fixture]
fn timestamp() -> DateTime<Utc> {
    Utc.timestamp_opt(1_800_000_000, 0).single().unwrap()
}

#[fixture]
fn delegated_session(timestamp: DateTime<Utc>) -> Session {
    let mut session = create_test_session_at("delegate", timestamp);
    session.child_launch = crate::commands::agent::types::ChildLaunchPermission::Deny;
    session.ancestor_session_ids = vec!["selected".to_string()];
    session
}

#[fixture]
fn selected_task_session(timestamp: DateTime<Utc>) -> Session {
    create_test_session_at("selected", timestamp)
}

fn progress_delegate(id: &str, timestamp: DateTime<Utc>) -> Session {
    let mut session = create_test_session_at(id, timestamp);
    session.child_launch = crate::commands::agent::types::ChildLaunchPermission::Deny;
    session.ancestor_session_ids = vec!["selected".to_string()];
    session
}

fn fetched_progress_delegate(session: Session) -> FetchedDelegate {
    FetchedDelegate {
        pull_request: Some(PrProgressInfo {
            pull_request: PrInfo {
                number: 42,
                title: format!("{} change", session.session_id),
                state: PrState::Open,
                url: format!("https://example.test/pull/{}", session.session_id),
                merged_at: None,
            },
            ci_state: PrCiState::InProgress,
            head_sha: None,
            mergeable: None,
            closed_at: None,
            ready_to_merge_since: None,
        }),
        session,
        checklist_item_id: None,
        lookup_unavailable: false,
    }
}

fn unmatched_progress_plan(delegates: &[FetchedDelegate]) -> ImplementationPlan {
    build_implementation_plan(
        &TqChecklist {
            id: "checklist-test".to_string(),
            name: "Implementation".to_string(),
            items: Vec::new(),
        },
        &[],
        delegates,
        &HashMap::new(),
        false,
    )
}

#[fixture]
fn linked_checklist_plan() -> ImplementationPlan {
    let checklist = TqChecklist {
        id: "checklist-a".to_string(),
        name: "実装".to_string(),
        items: vec![TqChecklistItem {
            id: "batch-a".to_string(),
            content: "Batch 1".to_string(),
            checked_at: None,
            github_link_id: None,
            children: vec![TqChecklistItem {
                id: "item-a".to_string(),
                content: "PR 1: Placeholder change".to_string(),
                checked_at: None,
                github_link_id: Some("link-a".to_string()),
                children: Vec::new(),
            }],
        }],
    };
    let github_link = TqGithubLink {
        id: "link-a".to_string(),
        kind: Some("pull_request".to_string()),
        owner: Some("example-org".to_string()),
        repo: Some("example-project".to_string()),
        number: Some(23),
        title: Some("Placeholder change".to_string()),
        url: Some("https://example.test/pull/23".to_string()),
        state: Some("open".to_string()),
    };
    build_implementation_plan(&checklist, &[github_link], &[], &HashMap::new(), true)
}

fn created_pr_plan() -> ImplementationPlan {
    created_pr_plan_for_session("project-manager", 23)
}

fn created_pr_plan_for_session(session_id: &str, number: u64) -> ImplementationPlan {
    let url = format!("https://github.com/sample-org/sample-project/pull/{number}");
    let progress = PrProgressInfo {
        pull_request: PrInfo {
            number,
            title: "Add a sample design".to_string(),
            state: PrState::Open,
            url: url.clone(),
            merged_at: None,
        },
        ci_state: PrCiState::Unknown,
        head_sha: None,
        mergeable: None,
        closed_at: None,
        ready_to_merge_since: None,
    };
    let mut plan = session_progress_plan(&[]);
    append_submitted_pull_requests(
        &mut plan,
        session_id,
        &[url],
        &HashMap::from([(
            (
                "sample-org".to_string(),
                "sample-project".to_string(),
                number,
            ),
            Some(progress),
        )]),
        false,
    );
    plan
}

fn expected_task_created_pr_rows(session_id: &str, number: u64) -> Vec<ProgressRow> {
    let url = format!("https://github.com/sample-org/sample-project/pull/{number}");
    vec![
        expected_work_row("owner-session", "session"),
        expected_work_row("peer-session", "session"),
        ProgressRow::ImplementationHeader {
            merged_pr_count: 0,
            total_pr_count: 1,
            collapsed: false,
        },
        ProgressRow::BatchHeader {
            batch_id: format!("submitted-prs:{session_id}"),
            title: "Submitted by this session".to_string(),
            merged_pr_count: 0,
            collapsed: false,
        },
        ProgressRow::ChecklistPullRequest {
            batch_id: format!("submitted-prs:{session_id}"),
            row: PrProgressRow {
                session_id: format!(
                    "checklist-item:submitted-pr:{session_id}:sample-org:sample-project:{number}"
                ),
                repo: Some("sample-project".to_string()),
                title: "Add a sample design".to_string(),
                number: Some(number),
                url: Some(url),
                pane_id: None,
                is_ended: true,
                lookup_unavailable: false,
                stages: StageMarks {
                    implementation: ProgressMark::Done,
                    diff_review: ProgressMark::NotStarted,
                    pr_body: ProgressMark::NotStarted,
                    ci: ProgressMark::NotStarted,
                    merge: ProgressMark::NotStarted,
                },
            },
        },
    ]
}

fn expected_unavailable_checklist_rows(session_id: &str) -> Vec<ProgressRow> {
    vec![
        ProgressRow::Work(WorkProgressRow {
            session_id: session_id.to_string(),
            role: "session".to_string(),
            mark: ProgressMark::Working,
            status_label: None,
            note: None,
            pane_id: None,
        }),
        ProgressRow::ImplementationHeader {
            merged_pr_count: 0,
            total_pr_count: 1,
            collapsed: false,
        },
        ProgressRow::BatchHeader {
            batch_id: "batch-a".to_string(),
            title: "Batch 1".to_string(),
            merged_pr_count: 0,
            collapsed: false,
        },
        ProgressRow::ChecklistPullRequest {
            batch_id: "batch-a".to_string(),
            row: PrProgressRow {
                session_id: "checklist-item:item-a".to_string(),
                repo: Some("example-project".to_string()),
                title: "Placeholder change".to_string(),
                number: Some(23),
                url: Some("https://example.test/pull/23".to_string()),
                pane_id: None,
                is_ended: true,
                lookup_unavailable: true,
                stages: StageMarks {
                    implementation: ProgressMark::Done,
                    diff_review: ProgressMark::NotStarted,
                    pr_body: ProgressMark::NotStarted,
                    ci: ProgressMark::NotStarted,
                    merge: ProgressMark::NotStarted,
                },
            },
        },
    ]
}

fn expected_work_row(session_id: &str, role: &str) -> ProgressRow {
    ProgressRow::Work(WorkProgressRow {
        session_id: session_id.to_string(),
        role: role.to_string(),
        mark: ProgressMark::Working,
        status_label: None,
        note: None,
        pane_id: None,
    })
}

fn expected_unlinked_delegate_row(session_id: &str) -> ProgressRow {
    ProgressRow::PullRequest(PrProgressRow {
        session_id: session_id.to_string(),
        repo: None,
        title: session_id.to_string(),
        number: None,
        url: None,
        pane_id: None,
        is_ended: false,
        lookup_unavailable: false,
        stages: StageMarks {
            implementation: ProgressMark::Working,
            diff_review: ProgressMark::NotStarted,
            pr_body: ProgressMark::NotStarted,
            ci: ProgressMark::NotStarted,
            merge: ProgressMark::NotStarted,
        },
    })
}

fn task_link(task_id: &str) -> SessionTask {
    SessionTask {
        task_id: task_id.to_string(),
        task_number: 10,
        task_title: "Example task".to_string(),
        parent_task_id: None,
        is_closed: false,
    }
}

#[rstest]
fn stale_progress_response_keeps_the_new_selection_state(timestamp: DateTime<Utc>) {
    let mut app = create_test_app(vec![
        create_test_session_at("first", timestamp),
        create_test_session_at("second", timestamp),
    ]);
    let first = app.sessions[0].clone();
    app.progress_rows = build_progress_rows(&first, &[], &AgentConfig::default());
    app.progress_session_id = Some("first".to_string());
    app.progress_error = Some("pending progress state".to_string());
    app.progress_list_state.select(Some(0));
    app.progress_table_state.select(None);
    app.list_state.select(Some(2));
    let before = (
        app.progress_session_id.clone(),
        app.progress_rows.clone(),
        app.progress_error.clone(),
        app.progress_list_state.selected(),
        app.progress_table_state.selected(),
    );

    app.apply_progress_result(
        "first",
        Ok(FetchedProgress {
            selected_session_id: "first".to_string(),
            request_scope: None,
            delegated: Vec::new(),
            implementation: None,
            github_error: None,
        }),
    );

    assert_eq!(
        (
            app.selected_session_id(),
            app.progress_session_id.as_deref(),
            app.progress_rows.clone(),
            app.progress_error.clone(),
            app.progress_list_state.selected(),
            app.progress_table_state.selected(),
        ),
        (
            Some("second"),
            before.0.as_deref(),
            before.1,
            before.2,
            before.3,
            before.4,
        ),
    );
}

#[rstest]
fn task_progress_shows_all_linked_sessions_and_their_delegate_descendants(
    timestamp: DateTime<Utc>,
) {
    let mut same_task_child = create_test_session_at("same-task-child", timestamp);
    same_task_child.ancestor_session_ids = vec!["selected".to_string()];
    let mut selected = create_test_session_at("selected", timestamp);
    selected.work_type = Some("design".to_string());
    let mut other_task_child = create_test_session_at("other-task-child", timestamp);
    other_task_child.ancestor_session_ids = vec!["selected".to_string()];
    let mut delegate = create_test_session_at("delegate", timestamp);
    delegate.child_launch = crate::commands::agent::types::ChildLaunchPermission::Deny;
    delegate.ancestor_session_ids = vec!["selected".to_string(), "same-task-child".to_string()];
    let mut nested_delegate = create_test_session_at("nested-delegate", timestamp);
    nested_delegate.child_launch = crate::commands::agent::types::ChildLaunchPermission::Deny;
    nested_delegate.ancestor_session_ids = vec![
        "selected".to_string(),
        "same-task-child".to_string(),
        "delegate".to_string(),
    ];
    let mut other_task_delegate = create_test_session_at("other-task-delegate", timestamp);
    other_task_delegate.child_launch = crate::commands::agent::types::ChildLaunchPermission::Deny;
    other_task_delegate.ancestor_session_ids =
        vec!["selected".to_string(), "other-task-child".to_string()];
    let unrelated_same_task = create_test_session_at("unrelated-same-task", timestamp);
    let mut app = create_test_app(vec![
        same_task_child,
        selected,
        other_task_child,
        delegate.clone(),
        nested_delegate.clone(),
        other_task_delegate,
        unrelated_same_task,
    ]);
    app.update_row_order(&[
        None,
        Some("same-task-child"),
        Some("selected"),
        Some("other-task-child"),
        Some("delegate"),
        Some("nested-delegate"),
        Some("other-task-delegate"),
        Some("unrelated-same-task"),
    ]);
    app.list_state.select(Some(2));
    app.set_tq_snapshot(TqSnapshot::new(HashMap::from([
        ("selected".to_string(), vec![task_link("task-a")]),
        ("delegate".to_string(), vec![task_link("task-a")]),
        (
            "same-task-child".to_string(),
            vec![task_link("task-b"), task_link("task-a")],
        ),
        ("other-task-child".to_string(), vec![task_link("task-b")]),
        ("unrelated-same-task".to_string(), vec![task_link("task-a")]),
    ])));

    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: vec![
                FetchedDelegate {
                    session: delegate,
                    checklist_item_id: None,
                    pull_request: None,
                    lookup_unavailable: false,
                },
                FetchedDelegate {
                    session: nested_delegate,
                    checklist_item_id: None,
                    pull_request: None,
                    lookup_unavailable: false,
                },
            ],
            implementation: None,
            github_error: None,
        }),
    );

    assert_eq!(
        (
            app.progress_rows.clone(),
            app.progress_list_state.selected(),
            app.progress_list_state
                .selected()
                .and_then(|index| app.progress_rows.get(index))
                .and_then(ProgressRow::selection_key),
            app.progress_table_state.selected(),
        ),
        (
            vec![
                expected_work_row("same-task-child", "session"),
                expected_work_row("selected", "design"),
                expected_work_row("delegate", "session"),
                expected_work_row("unrelated-same-task", "session"),
                expected_unlinked_delegate_row("delegate"),
                expected_unlinked_delegate_row("nested-delegate"),
            ],
            Some(1),
            Some(ProgressSelectionKey::Session("selected".to_string())),
            None,
        ),
    );
}

#[rstest]
fn task_linked_delegate_stays_visible_when_its_parent_is_absent(timestamp: DateTime<Utc>) {
    let selected = create_test_session_at("selected", timestamp);
    let mut delegate = create_test_session_at("orphan-delegate", timestamp);
    delegate.child_launch = crate::commands::agent::types::ChildLaunchPermission::Deny;
    delegate.ancestor_session_ids = vec!["closed-parent".to_string()];
    let mut app = create_test_app(vec![selected, delegate]);
    app.update_row_order(&[None, Some("selected"), Some("orphan-delegate")]);
    app.list_state.select(Some(1));
    app.set_tq_snapshot(TqSnapshot::new(HashMap::from([
        ("selected".to_string(), vec![task_link("task-a")]),
        ("orphan-delegate".to_string(), vec![task_link("task-a")]),
    ])));

    app.begin_progress_refresh("selected");

    assert_eq!(
        app.progress_rows,
        vec![
            expected_work_row("selected", "session"),
            expected_work_row("orphan-delegate", "session"),
        ],
    );
}

#[rstest]
fn task_linked_delegate_without_work_rows_stays_in_the_checklist(timestamp: DateTime<Utc>) {
    let mut delegate = create_test_session_at("orphan-delegate", timestamp);
    delegate.child_launch = crate::commands::agent::types::ChildLaunchPermission::Deny;
    delegate.ancestor_session_ids = vec!["closed-parent".to_string()];
    let mut app = create_test_app(vec![delegate.clone()]);
    app.update_row_order(&[None, Some("orphan-delegate")]);
    app.list_state.select(Some(1));
    app.set_tq_snapshot(TqSnapshot::new(HashMap::from([(
        "orphan-delegate".to_string(),
        vec![task_link("task-a")],
    )])));
    let fetched_delegate = FetchedDelegate {
        session: delegate,
        checklist_item_id: None,
        pull_request: None,
        lookup_unavailable: false,
    };
    let plan = build_implementation_plan(
        &TqChecklist {
            id: "checklist-a".to_string(),
            name: "実装".to_string(),
            items: Vec::new(),
        },
        &[],
        std::slice::from_ref(&fetched_delegate),
        &HashMap::new(),
        false,
    );

    app.apply_progress_result(
        "orphan-delegate",
        Ok(FetchedProgress {
            selected_session_id: "orphan-delegate".to_string(),
            request_scope: None,
            delegated: vec![fetched_delegate],
            implementation: Some(plan),
            github_error: None,
        }),
    );

    assert_eq!(
        app.progress_rows,
        vec![
            expected_work_row("orphan-delegate", "session"),
            ProgressRow::ImplementationHeader {
                merged_pr_count: 0,
                total_pr_count: 0,
                collapsed: false,
            },
            ProgressRow::UnmatchedDelegatesHeader { collapsed: false },
            expected_unlinked_delegate_row("orphan-delegate"),
        ],
    );
}

#[rstest]
fn task_progress_applies_fetched_delegates_missing_from_the_live_scope(timestamp: DateTime<Utc>) {
    let selected = create_test_session_at("selected", timestamp);
    let mut live_delegate = create_test_session_at("live-delegate", timestamp);
    live_delegate.child_launch = crate::commands::agent::types::ChildLaunchPermission::Deny;
    live_delegate.ancestor_session_ids = vec!["selected".to_string()];
    let mut fetched_delegate = create_test_session_at("fetched-delegate", timestamp);
    fetched_delegate.child_launch = crate::commands::agent::types::ChildLaunchPermission::Deny;
    fetched_delegate.ancestor_session_ids = vec!["selected".to_string()];
    let mut app = create_test_app(vec![selected, live_delegate.clone()]);
    app.update_row_order(&[None, Some("selected"), Some("live-delegate")]);
    app.list_state.select(Some(1));
    app.set_tq_snapshot(TqSnapshot::new(HashMap::from([(
        "selected".to_string(),
        vec![task_link("task-a")],
    )])));
    let fetched_delegates = vec![
        FetchedDelegate {
            session: live_delegate,
            checklist_item_id: None,
            pull_request: None,
            lookup_unavailable: false,
        },
        FetchedDelegate {
            session: fetched_delegate,
            checklist_item_id: None,
            pull_request: None,
            lookup_unavailable: false,
        },
    ];
    let plan = build_implementation_plan(
        &TqChecklist {
            id: "checklist-a".to_string(),
            name: "実装".to_string(),
            items: Vec::new(),
        },
        &[],
        &fetched_delegates,
        &HashMap::new(),
        false,
    );

    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: Some(ProgressFetchScope {
                task_id: Some("task-a".to_string()),
                session_ids: Some(vec!["selected".to_string()]),
                other_task_session_ids: vec![],
            }),
            delegated: fetched_delegates,
            implementation: Some(plan),
            github_error: None,
        }),
    );

    assert_eq!(
        app.progress_rows,
        vec![
            expected_work_row("selected", "session"),
            ProgressRow::ImplementationHeader {
                merged_pr_count: 0,
                total_pr_count: 0,
                collapsed: false,
            },
            ProgressRow::UnmatchedDelegatesHeader { collapsed: false },
            expected_unlinked_delegate_row("live-delegate"),
            expected_unlinked_delegate_row("fetched-delegate"),
        ],
    );
}

#[rstest]
fn task_progress_keeps_the_checklist_after_all_work_rows(
    timestamp: DateTime<Utc>,
    linked_checklist_plan: ImplementationPlan,
) {
    let selected = create_test_session_at("selected", timestamp);
    let mut same_task = create_test_session_at("same-task", timestamp);
    same_task.ancestor_session_ids = vec!["selected".to_string()];
    let mut app = create_test_app(vec![selected, same_task]);
    app.update_row_order(&[None, Some("selected"), Some("same-task")]);
    app.list_state.select(Some(1));
    app.set_tq_snapshot(TqSnapshot::new(HashMap::from([
        ("selected".to_string(), vec![task_link("task-a")]),
        ("same-task".to_string(), vec![task_link("task-a")]),
    ])));

    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: Vec::new(),
            implementation: Some(linked_checklist_plan),
            github_error: None,
        }),
    );

    assert_eq!(
        (
            app.progress_rows.clone(),
            app.progress_list_state.selected(),
            app.progress_table_state.selected(),
        ),
        (
            vec![
                expected_work_row("selected", "session"),
                expected_work_row("same-task", "session"),
                ProgressRow::ImplementationHeader {
                    merged_pr_count: 0,
                    total_pr_count: 1,
                    collapsed: false,
                },
                expected_unavailable_checklist_rows("selected")[2].clone(),
                expected_unavailable_checklist_rows("selected")[3].clone(),
            ],
            Some(0),
            None,
        ),
    );
}

#[rstest]
#[case::task_linked(true)]
#[case::unlinked(false)]
fn project_manager_progress_shows_only_its_work_row_regardless_of_task_link(
    #[case] task_linked: bool,
    timestamp: DateTime<Utc>,
    linked_checklist_plan: ImplementationPlan,
) {
    let mut project_manager = create_test_session_at("project-manager", timestamp);
    project_manager.work_type = Some("project-manager".to_string());
    let mut child_task = create_test_session_at("child-task", timestamp);
    child_task.ancestor_session_ids = vec!["project-manager".to_string()];
    let mut child_delegate = create_test_session_at("child-delegate", timestamp);
    child_delegate.child_launch = crate::commands::agent::types::ChildLaunchPermission::Deny;
    child_delegate.ancestor_session_ids =
        vec!["project-manager".to_string(), "child-task".to_string()];
    let mut app = create_test_app(vec![project_manager, child_task, child_delegate.clone()]);
    app.update_row_order(&[
        None,
        Some("project-manager"),
        Some("child-task"),
        Some("child-delegate"),
    ]);
    app.list_state.select(Some(1));
    if task_linked {
        app.set_tq_snapshot(TqSnapshot::new(HashMap::from([
            (
                "project-manager".to_string(),
                vec![task_link("parent-task")],
            ),
            ("child-task".to_string(), vec![task_link("parent-task")]),
        ])));
    }

    let fetch_scope = app.progress_scope_for_session("project-manager");

    app.apply_progress_result(
        "project-manager",
        Ok(FetchedProgress {
            selected_session_id: "project-manager".to_string(),
            request_scope: None,
            delegated: vec![FetchedDelegate {
                session: child_delegate,
                checklist_item_id: None,
                pull_request: None,
                lookup_unavailable: false,
            }],
            implementation: Some(linked_checklist_plan),
            github_error: None,
        }),
    );

    let expected = (
        vec![expected_work_row("project-manager", "project-manager")],
        Some(0),
        None,
    );
    let fetched_progress = (
        app.progress_rows.clone(),
        app.progress_list_state.selected(),
        app.progress_table_state.selected(),
    );

    app.refresh_progress_from_sessions("project-manager");

    assert_eq!(
        (
            fetch_scope,
            fetched_progress,
            (
                app.progress_rows.clone(),
                app.progress_list_state.selected(),
                app.progress_table_state.selected(),
            ),
        ),
        (Some(ProgressScopeKind::OwnOnly), expected.clone(), expected,),
    );
}

#[test]
fn project_manager_progress_keeps_its_created_pr_plan() {
    let timestamp = Utc.timestamp_opt(1_800_000_000, 0).single().unwrap();
    let mut project_manager = create_test_session_at("project-manager", timestamp);
    project_manager.work_type = Some("project-manager".to_string());
    let mut app = create_test_app(vec![project_manager]);
    app.update_row_order(&[None, Some("project-manager")]);
    app.list_state.select(Some(1));

    app.apply_progress_result(
        "project-manager",
        Ok(FetchedProgress {
            selected_session_id: "project-manager".to_string(),
            request_scope: Some(ProgressFetchScope {
                task_id: None,
                session_ids: Some(Vec::new()),
                other_task_session_ids: Vec::new(),
            }),
            delegated: Vec::new(),
            implementation: Some(created_pr_plan()),
            github_error: None,
        }),
    );

    assert_eq!(
        app.progress_rows,
        vec![
            expected_work_row("project-manager", "project-manager"),
            ProgressRow::ImplementationHeader {
                merged_pr_count: 0,
                total_pr_count: 1,
                collapsed: false,
            },
            ProgressRow::BatchHeader {
                batch_id: "submitted-prs:project-manager".to_string(),
                title: "Submitted by this session".to_string(),
                merged_pr_count: 0,
                collapsed: false,
            },
            ProgressRow::ChecklistPullRequest {
                batch_id: "submitted-prs:project-manager".to_string(),
                row: PrProgressRow {
                    session_id:
                        "checklist-item:submitted-pr:project-manager:sample-org:sample-project:23"
                            .to_string(),
                    repo: Some("sample-project".to_string()),
                    title: "Add a sample design".to_string(),
                    number: Some(23),
                    url: Some("https://github.com/sample-org/sample-project/pull/23".to_string()),
                    pane_id: None,
                    is_ended: true,
                    lookup_unavailable: false,
                    stages: StageMarks {
                        implementation: ProgressMark::Done,
                        diff_review: ProgressMark::NotStarted,
                        pr_body: ProgressMark::NotStarted,
                        ci: ProgressMark::NotStarted,
                        merge: ProgressMark::NotStarted,
                    },
                },
            },
        ],
    );
}

#[test]
fn project_manager_progress_uses_a_session_cache_when_task_linked() {
    let timestamp = Utc.timestamp_opt(1_800_000_000, 0).single().unwrap();
    let mut project_manager = create_test_session_at("project-manager", timestamp);
    project_manager.work_type = Some("project-manager".to_string());
    let child_task = create_test_session_at("child-task", timestamp);
    let mut app = create_test_app(vec![project_manager, child_task]);
    app.set_tq_snapshot(TqSnapshot::new(HashMap::from([
        (
            "project-manager".to_string(),
            vec![task_link("parent-task")],
        ),
        ("child-task".to_string(), vec![task_link("parent-task")]),
    ])));

    assert_eq!(
        (
            app.progress_cache_key("project-manager"),
            app.progress_cache_key("child-task"),
        ),
        (
            "session:project-manager".to_string(),
            "task:parent-task".to_string(),
        ),
    );
}

#[rstest]
fn task_progress_keeps_created_prs_private_to_their_session(timestamp: DateTime<Utc>) {
    let owner = create_test_session_at("owner-session", timestamp);
    let peer = create_test_session_at("peer-session", timestamp);
    let mut app = create_test_app(vec![owner, peer]);
    app.update_row_order(&[None, Some("owner-session"), Some("peer-session")]);
    app.list_state.select(Some(1));
    app.set_tq_snapshot(TqSnapshot::new(HashMap::from([
        ("owner-session".to_string(), vec![task_link("task-a")]),
        ("peer-session".to_string(), vec![task_link("task-a")]),
    ])));

    let owner_scope = app
        .progress_scope_for_session("owner-session")
        .unwrap()
        .fetch_scope();
    app.apply_progress_result(
        "owner-session",
        Ok(FetchedProgress {
            selected_session_id: "owner-session".to_string(),
            request_scope: Some(owner_scope),
            delegated: Vec::new(),
            implementation: Some(created_pr_plan_for_session("owner-session", 23)),
            github_error: None,
        }),
    );

    app.list_state.select(Some(2));
    app.begin_progress_refresh("peer-session");
    let peer_during_cached_refresh = app.progress_rows.clone();
    let peer_scope = app
        .progress_scope_for_session("peer-session")
        .unwrap()
        .fetch_scope();
    app.apply_progress_result(
        "peer-session",
        Ok(FetchedProgress {
            selected_session_id: "peer-session".to_string(),
            request_scope: Some(peer_scope.clone()),
            delegated: Vec::new(),
            implementation: None,
            github_error: None,
        }),
    );
    let peer_without_created_pr = app.progress_rows.clone();

    app.apply_progress_result(
        "peer-session",
        Ok(FetchedProgress {
            selected_session_id: "peer-session".to_string(),
            request_scope: Some(peer_scope),
            delegated: Vec::new(),
            implementation: Some(created_pr_plan_for_session("peer-session", 24)),
            github_error: None,
        }),
    );
    let peer_with_created_pr = app.progress_rows.clone();

    app.list_state.select(Some(1));
    app.refresh_progress_from_sessions("owner-session");

    assert_eq!(
        (
            peer_during_cached_refresh,
            peer_without_created_pr,
            peer_with_created_pr,
            app.progress_rows,
        ),
        (
            vec![
                expected_work_row("owner-session", "session"),
                expected_work_row("peer-session", "session"),
                ProgressRow::ImplementationHeader {
                    merged_pr_count: 0,
                    total_pr_count: 0,
                    collapsed: false,
                },
            ],
            vec![
                expected_work_row("owner-session", "session"),
                expected_work_row("peer-session", "session"),
                ProgressRow::ImplementationHeader {
                    merged_pr_count: 0,
                    total_pr_count: 0,
                    collapsed: false,
                },
            ],
            expected_task_created_pr_rows("peer-session", 24),
            expected_task_created_pr_rows("owner-session", 23),
        ),
    );
}

#[rstest]
fn local_progress_refresh_uses_current_delegate_state(
    timestamp: DateTime<Utc>,
    delegated_session: Session,
) {
    let selected = create_test_session_at("selected", timestamp);
    let mut app = create_test_app(vec![selected.clone(), delegated_session.clone()]);
    app.update_row_order(&[None, Some("selected"), Some("delegate")]);
    app.list_state.select(Some(1));
    app.begin_progress_refresh("selected");
    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: vec![FetchedDelegate {
                session: delegated_session,
                checklist_item_id: None,
                pull_request: Some(PrProgressInfo {
                    pull_request: PrInfo {
                        number: 42,
                        title: "Finished change".to_string(),
                        state: PrState::Open,
                        url: "https://example.test/pull/42".to_string(),
                        merged_at: None,
                    },
                    ci_state: PrCiState::InProgress,
                    head_sha: None,
                    mergeable: None,
                    closed_at: None,
                    ready_to_merge_since: None,
                }),
                lookup_unavailable: false,
            }],
            implementation: None,
            github_error: None,
        }),
    );
    app.progress_list_state.select(Some(1));
    app.progress_table_state.select(Some(0));
    let updated_delegate = app
        .sessions
        .iter_mut()
        .find(|session| session.session_id == "delegate")
        .expect("delegate session exists");
    updated_delegate.status = SessionStatus::Ended;
    updated_delegate.label = Some("Updated delegated work".to_string());

    app.refresh_progress_from_sessions("selected");

    assert_eq!(
        (
            app.progress_rows.clone(),
            app.progress_list_state.selected(),
            app.progress_table_state.selected(),
        ),
        (
            vec![
                ProgressRow::Work(WorkProgressRow {
                    session_id: "selected".to_string(),
                    role: "session".to_string(),
                    mark: ProgressMark::Working,
                    status_label: None,
                    note: None,
                    pane_id: None,
                }),
                ProgressRow::PullRequest(PrProgressRow {
                    session_id: "delegate".to_string(),
                    repo: None,
                    title: "Finished change".to_string(),
                    number: Some(42),
                    url: Some("https://example.test/pull/42".to_string()),
                    pane_id: None,
                    is_ended: true,
                    lookup_unavailable: false,
                    stages: StageMarks {
                        implementation: ProgressMark::Done,
                        diff_review: ProgressMark::Done,
                        pr_body: ProgressMark::Done,
                        ci: ProgressMark::Working,
                        merge: ProgressMark::Waiting,
                    },
                }),
            ],
            Some(1),
            Some(0),
        ),
    );
}

#[rstest]
fn initial_focus_selects_the_delegated_pr_row(
    selected_task_session: Session,
    delegated_session: Session,
) {
    let mut app = App::with_initial_selection(
        vec![selected_task_session, delegated_session],
        AgentConfig::default(),
        Some("delegate"),
        None,
    );

    app.begin_progress_refresh("selected");

    assert_eq!(
        (
            app.selected_session_id(),
            app.progress_focused,
            app.progress_list_state.selected(),
            app.progress_list_state
                .selected()
                .and_then(|index| app.progress_rows.get(index))
                .and_then(ProgressRow::selection_key),
        ),
        (
            Some("selected"),
            true,
            Some(1),
            Some(ProgressSelectionKey::Session("delegate".to_string())),
        ),
    );
}

#[rstest]
fn nested_delegate_focus_selects_the_direct_delegate_progress_row(timestamp: DateTime<Utc>) {
    let root = create_test_session_at("root", timestamp);
    let mut task = create_test_session_at("task", timestamp);
    task.ancestor_session_ids = vec![root.session_id.clone()];
    let mut intermediate_delegate = create_test_session_at("intermediate-delegate", timestamp);
    intermediate_delegate.child_launch = crate::commands::agent::types::ChildLaunchPermission::Deny;
    intermediate_delegate.ancestor_session_ids =
        vec![root.session_id.clone(), task.session_id.clone()];
    let mut delegate = create_test_session_at("delegate", timestamp);
    delegate.child_launch = crate::commands::agent::types::ChildLaunchPermission::Deny;
    delegate.ancestor_session_ids = vec![
        root.session_id.clone(),
        task.session_id.clone(),
        intermediate_delegate.session_id.clone(),
    ];
    let mut app = App::with_initial_selection(
        vec![root, task, intermediate_delegate, delegate],
        AgentConfig::default(),
        Some("delegate"),
        None,
    );

    app.begin_progress_refresh("intermediate-delegate");

    assert_eq!(
        (
            app.selected_session_id(),
            app.progress_focused,
            app.progress_list_state
                .selected()
                .and_then(|index| app.progress_rows.get(index))
                .and_then(ProgressRow::selection_key),
        ),
        (
            Some("intermediate-delegate"),
            true,
            Some(ProgressSelectionKey::Session("delegate".to_string(),)),
        ),
    );
}

#[rstest]
fn initial_focus_expands_and_selects_a_merged_checklist_pr_row(
    selected_task_session: Session,
    delegated_session: Session,
) {
    let mut app = App::with_initial_selection(
        vec![selected_task_session, delegated_session.clone()],
        AgentConfig::default(),
        Some("delegate"),
        None,
    );
    app.begin_progress_refresh("selected");
    let checklist = TqChecklist {
        id: "checklist-a".to_string(),
        name: "実装".to_string(),
        items: vec![TqChecklistItem {
            id: "batch-a".to_string(),
            content: "Batch 1".to_string(),
            checked_at: None,
            github_link_id: None,
            children: vec![TqChecklistItem {
                id: "item-a".to_string(),
                content: "PR 1: Sample change".to_string(),
                checked_at: None,
                github_link_id: Some("link-a".to_string()),
                children: Vec::new(),
            }],
        }],
    };
    let github_link = TqGithubLink {
        id: "link-a".to_string(),
        kind: Some("pull_request".to_string()),
        owner: Some("example-org".to_string()),
        repo: Some("example-project".to_string()),
        number: Some(23),
        title: Some("Sample change".to_string()),
        url: Some("https://example.test/pull/23".to_string()),
        state: Some("merged".to_string()),
    };
    let fetched_delegates = vec![FetchedDelegate {
        session: delegated_session,
        checklist_item_id: Some("item-a".to_string()),
        pull_request: None,
        lookup_unavailable: false,
    }];
    let implementation = build_implementation_plan(
        &checklist,
        &[github_link],
        &fetched_delegates,
        &HashMap::new(),
        false,
    );

    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: fetched_delegates,
            implementation: Some(implementation),
            github_error: None,
        }),
    );

    assert_eq!(
        (
            app.progress_list_state.selected(),
            app.progress_list_state
                .selected()
                .and_then(|index| app.progress_rows.get(index))
                .and_then(ProgressRow::selection_key),
            app.progress_implementation_expanded,
            app.progress_batch_expanded.get("batch-a").copied(),
        ),
        (
            Some(3),
            Some(ProgressSelectionKey::Session("delegate".to_string())),
            true,
            Some(true),
        ),
    );
}

#[rstest]
fn shows_only_the_work_row_when_the_selected_session_has_no_delegates(timestamp: DateTime<Utc>) {
    let mut app = create_test_app(vec![create_test_session_at("selected", timestamp)]);

    app.begin_progress_refresh("selected");

    assert_eq!(
        (
            app.progress_session_id.clone(),
            app.progress_rows.clone(),
            app.progress_error.clone(),
        ),
        (
            Some("selected".to_string()),
            vec![ProgressRow::Work(WorkProgressRow {
                session_id: "selected".to_string(),
                role: "session".to_string(),
                mark: ProgressMark::Working,
                status_label: None,
                note: None,
                pane_id: None,
            })],
            None,
        ),
    );
}

#[rstest]
fn shows_local_delegates_before_pr_status_is_fetched(
    timestamp: DateTime<Utc>,
    mut delegated_session: Session,
) {
    let selected = create_test_session_at("selected", timestamp);
    delegated_session.label = Some("Local delegate".to_string());
    let mut app = create_test_app(vec![selected, delegated_session]);
    app.update_row_order(&[None, Some("selected"), Some("delegate")]);
    app.list_state.select(Some(1));

    app.begin_progress_refresh("selected");

    assert_eq!(
        app.progress_rows.clone(),
        vec![
            ProgressRow::Work(WorkProgressRow {
                session_id: "selected".to_string(),
                role: "session".to_string(),
                mark: ProgressMark::Working,
                status_label: None,
                note: None,
                pane_id: None,
            }),
            ProgressRow::PullRequest(PrProgressRow {
                session_id: "delegate".to_string(),
                repo: None,
                title: "Local delegate".to_string(),
                number: None,
                url: None,
                pane_id: None,
                is_ended: false,
                lookup_unavailable: false,
                stages: StageMarks {
                    implementation: ProgressMark::Working,
                    diff_review: ProgressMark::NotStarted,
                    pr_body: ProgressMark::NotStarted,
                    ci: ProgressMark::NotStarted,
                    merge: ProgressMark::NotStarted,
                },
            }),
        ],
    );
}

#[rstest]
fn reuses_cached_progress_when_returning_to_a_session(
    timestamp: DateTime<Utc>,
    delegated_session: Session,
) {
    let selected = create_test_session_at("selected", timestamp);
    let mut app = create_test_app(vec![
        selected,
        delegated_session.clone(),
        create_test_session_at("other", timestamp),
    ]);
    app.update_row_order(&[None, Some("selected"), Some("other"), Some("delegate")]);
    app.list_state.select(Some(1));
    app.begin_progress_refresh("selected");

    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: vec![FetchedDelegate {
                session: delegated_session,
                checklist_item_id: None,
                pull_request: Some(PrProgressInfo {
                    pull_request: PrInfo {
                        number: 17,
                        title: "Example change".to_string(),
                        state: PrState::Open,
                        url: "https://example.test/pull/17".to_string(),
                        merged_at: None,
                    },
                    ci_state: PrCiState::Successful,
                    head_sha: None,
                    mergeable: None,
                    closed_at: None,
                    ready_to_merge_since: None,
                }),
                lookup_unavailable: false,
            }],
            implementation: None,
            github_error: None,
        }),
    );

    app.list_state.select(Some(2));
    app.begin_progress_refresh("other");
    app.list_state.select(Some(1));
    app.begin_progress_refresh("selected");

    assert_eq!(
        (
            app.progress_session_id.as_deref(),
            app.progress_rows.clone(),
            app.progress_error.clone(),
            app.progress_list_state.selected(),
            app.progress_table_state.selected(),
        ),
        (
            Some("selected"),
            vec![
                ProgressRow::Work(WorkProgressRow {
                    session_id: "selected".to_string(),
                    role: "session".to_string(),
                    mark: ProgressMark::Working,
                    status_label: None,
                    note: None,
                    pane_id: None,
                }),
                ProgressRow::PullRequest(PrProgressRow {
                    session_id: "delegate".to_string(),
                    repo: None,
                    title: "Example change".to_string(),
                    number: Some(17),
                    url: Some("https://example.test/pull/17".to_string()),
                    pane_id: None,
                    is_ended: false,
                    lookup_unavailable: false,
                    stages: StageMarks {
                        implementation: ProgressMark::Done,
                        diff_review: ProgressMark::Done,
                        pr_body: ProgressMark::Done,
                        ci: ProgressMark::Done,
                        merge: ProgressMark::User,
                    },
                }),
            ],
            None,
            Some(0),
            None,
        ),
    );
}

#[rstest]
fn keeps_fetched_progress_for_ended_delegates_after_local_refresh(
    timestamp: DateTime<Utc>,
    mut delegated_session: Session,
) {
    let selected = create_test_session_at("selected", timestamp);
    delegated_session.status = SessionStatus::Ended;
    let mut app = create_test_app(vec![selected]);
    app.begin_progress_refresh("selected");
    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: vec![FetchedDelegate {
                session: delegated_session,
                checklist_item_id: None,
                pull_request: Some(PrProgressInfo {
                    pull_request: PrInfo {
                        number: 42,
                        title: "Finished change".to_string(),
                        state: PrState::Open,
                        url: "https://example.test/pull/42".to_string(),
                        merged_at: None,
                    },
                    ci_state: PrCiState::InProgress,
                    head_sha: None,
                    mergeable: None,
                    closed_at: None,
                    ready_to_merge_since: None,
                }),
                lookup_unavailable: false,
            }],
            implementation: None,
            github_error: None,
        }),
    );

    app.refresh_progress_from_sessions("selected");

    assert_eq!(
        (
            app.progress_rows.clone(),
            app.progress_error.clone(),
            app.progress_session_id.as_deref(),
        ),
        (
            vec![
                ProgressRow::Work(WorkProgressRow {
                    session_id: "selected".to_string(),
                    role: "session".to_string(),
                    mark: ProgressMark::Working,
                    status_label: None,
                    note: None,
                    pane_id: None,
                }),
                ProgressRow::PullRequest(PrProgressRow {
                    session_id: "delegate".to_string(),
                    repo: None,
                    title: "Finished change".to_string(),
                    number: Some(42),
                    url: Some("https://example.test/pull/42".to_string()),
                    pane_id: None,
                    is_ended: true,
                    lookup_unavailable: false,
                    stages: StageMarks {
                        implementation: ProgressMark::Done,
                        diff_review: ProgressMark::Done,
                        pr_body: ProgressMark::Done,
                        ci: ProgressMark::Working,
                        merge: ProgressMark::Waiting,
                    },
                }),
            ],
            None,
            Some("selected"),
        ),
    );
}

#[rstest]
fn keeps_fetched_checklist_rows_while_a_session_reload_is_incomplete(
    timestamp: DateTime<Utc>,
    delegated_session: Session,
) {
    let selected = create_test_session_at("selected", timestamp);
    let fetched_delegate = FetchedDelegate {
        session: delegated_session.clone(),
        checklist_item_id: None,
        pull_request: None,
        lookup_unavailable: true,
    };
    let plan = build_implementation_plan(
        &TqChecklist {
            id: "checklist-a".to_string(),
            name: "実装".to_string(),
            items: Vec::new(),
        },
        &[],
        std::slice::from_ref(&fetched_delegate),
        &HashMap::new(),
        false,
    );
    let mut app = create_test_app(vec![selected, delegated_session]);
    app.update_row_order(&[None, Some("selected"), Some("delegate")]);
    app.list_state.select(Some(1));
    app.begin_progress_refresh("selected");
    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: vec![fetched_delegate],
            implementation: Some(plan),
            github_error: None,
        }),
    );
    let before = (
        app.progress_rows.clone(),
        app.progress_list_state.selected(),
        app.progress_table_state.selected(),
    );

    app.sessions
        .retain(|session| session.session_id == "selected");
    app.refresh_progress_from_sessions("selected");

    assert_eq!(
        (
            app.progress_rows,
            app.progress_list_state.selected(),
            app.progress_table_state.selected(),
        ),
        before,
    );
}

#[rstest]
fn reopening_unmatched_delegates_keeps_cached_rows_after_session_reload_is_incomplete(
    timestamp: DateTime<Utc>,
) {
    let selected = create_test_session_at("selected", timestamp);
    let alpha = progress_delegate("alpha", timestamp);
    let bravo = progress_delegate("bravo", timestamp);
    let charlie = progress_delegate("charlie", timestamp);
    let fetched = vec![
        fetched_progress_delegate(alpha.clone()),
        fetched_progress_delegate(bravo.clone()),
        fetched_progress_delegate(charlie.clone()),
    ];
    let plan = unmatched_progress_plan(&fetched);
    let mut app = create_test_app(vec![selected, alpha, bravo, charlie]);
    app.update_row_order(&[
        None,
        Some("selected"),
        Some("alpha"),
        Some("bravo"),
        Some("charlie"),
    ]);
    app.list_state.select(Some(1));
    app.begin_progress_refresh("selected");
    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: fetched,
            implementation: Some(plan),
            github_error: None,
        }),
    );
    app.sessions
        .retain(|session| session.session_id == "selected" || session.session_id == "alpha");
    app.refresh_progress_from_sessions("selected");
    let header_index = app
        .progress_rows
        .iter()
        .position(|row| matches!(row, ProgressRow::UnmatchedDelegatesHeader { .. }))
        .unwrap();
    app.progress_list_state.select(Some(header_index));

    app.set_progress_batch_collapsed(true);
    app.toggle_selected_progress_heading();

    let delegate_ids = app
        .progress_rows
        .iter()
        .filter_map(|row| match row {
            ProgressRow::PullRequest(row) => Some(row.session_id.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(delegate_ids, vec!["alpha", "bravo", "charlie"]);
}

#[rstest]
fn progress_refresh_keeps_cached_delegate_order_and_uses_current_session_state(
    timestamp: DateTime<Utc>,
) {
    let selected = create_test_session_at("selected", timestamp);
    let alpha = progress_delegate("alpha", timestamp);
    let bravo = progress_delegate("bravo", timestamp);
    let charlie = progress_delegate("charlie", timestamp);
    let delta = progress_delegate("delta", timestamp);
    let initial = vec![
        fetched_progress_delegate(alpha.clone()),
        fetched_progress_delegate(bravo.clone()),
        fetched_progress_delegate(charlie.clone()),
    ];
    let initial_plan = unmatched_progress_plan(&initial);
    let mut app = create_test_app(vec![
        selected,
        alpha.clone(),
        bravo.clone(),
        charlie.clone(),
        delta.clone(),
    ]);
    app.update_row_order(&[
        None,
        Some("selected"),
        Some("alpha"),
        Some("bravo"),
        Some("charlie"),
        Some("delta"),
    ]);
    app.list_state.select(Some(1));
    app.begin_progress_refresh("selected");
    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: initial,
            implementation: Some(initial_plan),
            github_error: None,
        }),
    );
    app.sessions
        .iter_mut()
        .find(|session| session.session_id == "alpha")
        .unwrap()
        .status = SessionStatus::Ended;
    let refreshed = vec![
        fetched_progress_delegate(charlie),
        fetched_progress_delegate(alpha),
        fetched_progress_delegate(bravo),
        fetched_progress_delegate(delta),
    ];
    let refreshed_plan = unmatched_progress_plan(&refreshed);

    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: refreshed,
            implementation: Some(refreshed_plan),
            github_error: None,
        }),
    );

    let rows = app
        .progress_rows
        .iter()
        .filter_map(|row| match row {
            ProgressRow::PullRequest(row) => Some((row.session_id.as_str(), row.is_ended)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        vec![
            ("alpha", true),
            ("bravo", false),
            ("charlie", false),
            ("delta", false),
        ],
    );
}

#[rstest]
#[case::task_id_changed("task-b", false, vec!["delegate", "selected"])]
#[case::task_membership_changed("task-a", true, vec!["delegate", "selected"])]
fn ignores_progress_results_from_an_outdated_task_scope(
    timestamp: DateTime<Utc>,
    delegated_session: Session,
    #[case] stale_task_id: &str,
    #[case] add_linked_session: bool,
    #[case] stale_session_ids: Vec<&str>,
) {
    let selected = create_test_session_at("selected", timestamp);
    let linked_later = create_test_session_at("linked-later", timestamp);
    let mut app = create_test_app(vec![selected, delegated_session, linked_later]);
    app.update_row_order(&[
        None,
        Some("selected"),
        Some("delegate"),
        Some("linked-later"),
    ]);
    app.list_state.select(Some(1));
    app.set_tq_snapshot(TqSnapshot::new(HashMap::from([
        ("selected".to_string(), vec![task_link("task-a")]),
        ("delegate".to_string(), vec![task_link("task-a")]),
    ])));
    app.begin_progress_refresh("selected");
    if add_linked_session {
        app.set_tq_snapshot(TqSnapshot::new(HashMap::from([
            ("selected".to_string(), vec![task_link("task-a")]),
            ("delegate".to_string(), vec![task_link("task-a")]),
            ("linked-later".to_string(), vec![task_link("task-a")]),
        ])));
        app.refresh_progress_from_sessions("selected");
    }
    let before = app.progress_rows.clone();

    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: Some(ProgressFetchScope {
                task_id: Some(stale_task_id.to_string()),
                session_ids: Some(
                    stale_session_ids
                        .iter()
                        .map(|session_id| session_id.to_string())
                        .collect(),
                ),
                other_task_session_ids: vec![],
            }),
            delegated: Vec::new(),
            implementation: None,
            github_error: None,
        }),
    );

    assert_eq!(app.progress_rows, before);
}

#[rstest]
fn omits_ended_delegates_without_pull_request_info(
    timestamp: DateTime<Utc>,
    mut delegated_session: Session,
) {
    delegated_session.status = SessionStatus::Ended;
    let selected = create_test_session_at("selected", timestamp);
    let mut app = create_test_app(vec![selected, delegated_session.clone()]);
    app.update_row_order(&[None, Some("selected"), Some("delegate")]);
    app.list_state.select(Some(1));
    app.begin_progress_refresh("selected");
    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: vec![FetchedDelegate {
                session: delegated_session,
                checklist_item_id: None,
                pull_request: None,
                lookup_unavailable: true,
            }],
            implementation: None,
            github_error: None,
        }),
    );

    assert_eq!(
        app.progress_rows,
        vec![expected_work_row("selected", "session")]
    );
}

#[rstest]
fn preserves_local_delegate_rows_and_selection_when_fetch_fails(
    timestamp: DateTime<Utc>,
    delegated_session: Session,
) {
    let mut app = create_test_app(vec![
        create_test_session_at("selected", timestamp),
        delegated_session,
    ]);
    app.update_row_order(&[None, Some("selected"), Some("delegate")]);
    app.list_state.select(Some(1));
    app.begin_progress_refresh("selected");
    app.progress_list_state.select(Some(1));
    app.progress_table_state.select(Some(0));

    app.apply_progress_result("selected", Err("progress fetch failed".to_string()));

    assert_eq!(
        (
            app.selected_session_id(),
            app.progress_session_id.as_deref(),
            app.progress_rows.clone(),
            app.progress_error.clone(),
            app.progress_list_state.selected(),
            app.progress_table_state.selected(),
        ),
        (
            Some("selected"),
            Some("selected"),
            vec![
                ProgressRow::Work(WorkProgressRow {
                    session_id: "selected".to_string(),
                    role: "session".to_string(),
                    mark: ProgressMark::Working,
                    status_label: None,
                    note: None,
                    pane_id: None,
                }),
                ProgressRow::PullRequest(PrProgressRow {
                    session_id: "delegate".to_string(),
                    repo: None,
                    title: "delegate".to_string(),
                    number: None,
                    url: None,
                    pane_id: None,
                    is_ended: false,
                    lookup_unavailable: false,
                    stages: StageMarks {
                        implementation: ProgressMark::Working,
                        diff_review: ProgressMark::NotStarted,
                        pr_body: ProgressMark::NotStarted,
                        ci: ProgressMark::NotStarted,
                        merge: ProgressMark::NotStarted,
                    },
                }),
            ],
            Some("progress fetch failed".to_string()),
            Some(1),
            Some(0),
        ),
    );
}

#[rstest]
fn restores_checklist_progress_when_returning_to_a_session(
    timestamp: DateTime<Utc>,
    linked_checklist_plan: ImplementationPlan,
) {
    let mut app = create_test_app(vec![
        create_test_session_at("selected", timestamp),
        create_test_session_at("other", timestamp),
    ]);
    app.update_row_order(&[None, Some("selected"), Some("other")]);
    app.list_state.select(Some(1));
    app.begin_progress_refresh("selected");
    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: Vec::new(),
            implementation: Some(linked_checklist_plan),
            github_error: None,
        }),
    );

    app.list_state.select(Some(2));
    app.begin_progress_refresh("other");
    app.list_state.select(Some(1));
    app.begin_progress_refresh("selected");

    assert_eq!(
        app.progress_rows,
        expected_unavailable_checklist_rows("selected"),
    );
}

#[rstest]
fn resets_checklist_folds_when_selection_changes_during_refresh(
    timestamp: DateTime<Utc>,
    linked_checklist_plan: ImplementationPlan,
) {
    let mut app = create_test_app(vec![
        create_test_session_at("selected", timestamp),
        create_test_session_at("other", timestamp),
    ]);
    app.update_row_order(&[None, Some("selected"), Some("other")]);
    app.list_state.select(Some(1));
    app.begin_progress_refresh("selected");
    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: Vec::new(),
            implementation: Some(linked_checklist_plan.clone()),
            github_error: None,
        }),
    );
    app.set_progress_batch_collapsed(true);

    app.list_state.select(Some(2));
    app.refresh_progress_from_sessions("other");
    app.begin_progress_refresh("other");
    app.apply_progress_result(
        "other",
        Ok(FetchedProgress {
            selected_session_id: "other".to_string(),
            request_scope: None,
            delegated: Vec::new(),
            implementation: Some(linked_checklist_plan),
            github_error: None,
        }),
    );

    assert_eq!(
        app.progress_rows,
        expected_unavailable_checklist_rows("other"),
    );
}

#[rstest]
fn keeps_linked_pr_lookup_error_when_checklist_has_no_delegates(
    timestamp: DateTime<Utc>,
    linked_checklist_plan: ImplementationPlan,
) {
    let mut app = create_test_app(vec![create_test_session_at("selected", timestamp)]);
    app.begin_progress_refresh("selected");
    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: Vec::new(),
            implementation: Some(linked_checklist_plan),
            github_error: Some("GitHub unavailable".to_string()),
        }),
    );

    assert_eq!(
        (app.progress_rows, app.progress_error),
        (
            expected_unavailable_checklist_rows("selected"),
            Some("GitHub unavailable".to_string()),
        ),
    );
}

#[rstest]
fn preserves_fetch_error_when_no_delegate_rows_exist(timestamp: DateTime<Utc>) {
    let mut app = create_test_app(vec![create_test_session_at("selected", timestamp)]);
    app.begin_progress_refresh("selected");

    app.apply_progress_result("selected", Err("progress fetch failed".to_string()));

    assert_eq!(
        (
            app.progress_rows,
            app.progress_error,
            app.progress_session_id,
            app.progress_list_state.selected(),
            app.progress_table_state.selected(),
        ),
        (
            vec![ProgressRow::Work(WorkProgressRow {
                session_id: "selected".to_string(),
                role: "session".to_string(),
                mark: ProgressMark::Working,
                status_label: None,
                note: None,
                pane_id: None,
            })],
            Some("progress fetch failed".to_string()),
            Some("selected".to_string()),
            Some(0),
            None,
        ),
    );
}

#[rstest]
fn falls_back_to_delegate_rows_when_checklist_progress_is_unavailable(
    timestamp: DateTime<Utc>,
    delegated_session: Session,
) {
    let selected = create_test_session_at("selected", timestamp);
    let fetched_delegate = FetchedDelegate {
        session: delegated_session.clone(),
        checklist_item_id: None,
        pull_request: None,
        lookup_unavailable: false,
    };
    let expected = build_progress_rows(
        &selected,
        std::slice::from_ref(&fetched_delegate),
        &AgentConfig::default(),
    );
    let mut app = create_test_app(vec![selected, delegated_session]);
    if app.selected_session_id() != Some("selected") {
        app.select_next();
    }

    app.apply_progress_result(
        "selected",
        Ok(FetchedProgress {
            selected_session_id: "selected".to_string(),
            request_scope: None,
            delegated: vec![fetched_delegate],
            implementation: None,
            github_error: None,
        }),
    );

    assert_eq!(app.progress_rows, expected);
}
