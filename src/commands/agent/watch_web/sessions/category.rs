use chrono::{DateTime, Utc};

use crate::commands::agent::store;
use crate::commands::agent::types::{Session, SessionStatus};
use crate::commands::agent::user_turn::UserTurnKind;
use crate::shared::config::AgentStatusState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SessionCategory {
    NeedsAction,
    Later,
    Waiting,
    InProgress,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "PascalCase")]
pub(super) enum SessionKind {
    Question,
    Approve,
    Review,
    Error,
    Plan,
    Stopped,
    Proposal,
    Todo,
}

pub(super) fn category_for_with_later(
    session: &Session,
    turn: Option<UserTurnKind>,
    needs_action: bool,
    has_running_background_task: bool,
    agent_status_state: Option<AgentStatusState>,
    state: Option<&store::WatchWebSessionState>,
    now: DateTime<Utc>,
) -> SessionCategory {
    let still_unchanged = state.is_some_and(|state| {
        state
            .activity_snapshot
            .is_none_or(|snapshot| session.updated_at <= snapshot)
    });
    let later_is_active = still_unchanged
        && state.is_some_and(|state| {
            state.until_activity || state.later_until.is_some_and(|deadline| now < deadline)
        });
    if later_is_active {
        SessionCategory::Later
    } else {
        category_for_with_needs_action(
            session,
            turn,
            needs_action,
            has_running_background_task,
            agent_status_state,
        )
    }
}

pub(super) fn category_with_blockers(
    category: SessionCategory,
    waiting_blocker_count: usize,
    failed_blocker_count: usize,
    asks_since_until_done: bool,
    is_turn_running: bool,
) -> SessionCategory {
    let category_with_failure = category_with_failed_blockers(
        category,
        waiting_blocker_count,
        failed_blocker_count,
        is_turn_running,
    );
    if category_with_failure != category {
        return category_with_failure;
    }
    if waiting_blocker_count == 0 {
        category
    } else if asks_since_until_done {
        SessionCategory::NeedsAction
    } else {
        SessionCategory::Later
    }
}

pub(super) fn category_with_failed_blockers(
    category: SessionCategory,
    waiting_blocker_count: usize,
    failed_blocker_count: usize,
    is_turn_running: bool,
) -> SessionCategory {
    if !is_turn_running && waiting_blocker_count == 0 && failed_blocker_count > 0 {
        SessionCategory::NeedsAction
    } else {
        category
    }
}

pub(super) fn categories_with_blockers(
    category: SessionCategory,
    category_when_not_later: SessionCategory,
    blocker_summary: &super::blocker_summary::SessionBlockerSummary,
    asks_since_until_done: bool,
    watch_web_until_done: bool,
    blocker_later_disabled: bool,
    is_turn_running: bool,
) -> (SessionCategory, SessionCategory) {
    if !watch_web_until_done || blocker_later_disabled {
        return (category, category_when_not_later);
    }
    let waiting_count = blocker_summary.waiting_count.unwrap_or_default();
    (
        category_with_blockers(
            category,
            waiting_count,
            blocker_summary.failed_count,
            asks_since_until_done,
            is_turn_running,
        ),
        category_with_failed_blockers(
            category_when_not_later,
            waiting_count,
            blocker_summary.failed_count,
            is_turn_running,
        ),
    )
}

pub(super) struct TodoLaterCategoryContext<'a> {
    pub(super) turn: Option<UserTurnKind>,
    pub(super) needs_action: bool,
    pub(super) has_folded_todo: bool,
    pub(super) has_running_background_task: bool,
    pub(super) agent_status_state: Option<AgentStatusState>,
    pub(super) state: Option<&'a store::WatchWebSessionState>,
    pub(super) now: DateTime<Utc>,
}

pub(super) fn categories_for_with_todo_later(
    session: &Session,
    context: TodoLaterCategoryContext<'_>,
) -> (SessionCategory, SessionCategory) {
    let category_when_not_later = category_for_with_needs_action(
        session,
        context.turn,
        context.needs_action,
        context.has_running_background_task,
        context.agent_status_state,
    );
    let category = category_for_with_later(
        session,
        context.turn,
        context.needs_action,
        context.has_running_background_task,
        context.agent_status_state,
        context.state,
        context.now,
    );
    let has_only_folded_todos = context.has_folded_todo
        && !context.needs_action
        && context.turn.is_none()
        && session.status == SessionStatus::Stopped
        && context.agent_status_state.is_none()
        && !session.is_current_tool_named("ExitPlanMode");

    if has_only_folded_todos {
        (
            without_default_stopped_needs_action(category),
            without_default_stopped_needs_action(category_when_not_later),
        )
    } else {
        (category, category_when_not_later)
    }
}

fn without_default_stopped_needs_action(category: SessionCategory) -> SessionCategory {
    if category == SessionCategory::NeedsAction {
        SessionCategory::Done
    } else {
        category
    }
}

pub(super) fn category_for_with_needs_action(
    session: &Session,
    turn: Option<UserTurnKind>,
    needs_action: bool,
    has_running_background_task: bool,
    agent_status_state: Option<AgentStatusState>,
) -> SessionCategory {
    if needs_action {
        SessionCategory::NeedsAction
    } else {
        category_for(
            session,
            turn,
            has_running_background_task,
            agent_status_state,
        )
    }
}

pub(super) fn category_for(
    session: &Session,
    turn: Option<UserTurnKind>,
    has_running_background_task: bool,
    agent_status_state: Option<AgentStatusState>,
) -> SessionCategory {
    if (turn.is_some()
        && !(matches!(
            session.status,
            SessionStatus::Stopped | SessionStatus::Paused | SessionStatus::Ended
        ) && turn == Some(UserTurnKind::AgentStatus)))
        || session.is_current_tool_named("ExitPlanMode")
    {
        SessionCategory::NeedsAction
    } else if session.has_turn_ended() {
        match agent_status_state {
            Some(AgentStatusState::User) => SessionCategory::NeedsAction,
            Some(AgentStatusState::Waiting) => SessionCategory::Waiting,
            Some(AgentStatusState::Done) | None if session.status == SessionStatus::Paused => {
                SessionCategory::Done
            }
            Some(AgentStatusState::Done) if !has_running_background_task => SessionCategory::Done,
            Some(AgentStatusState::Done) | None if has_running_background_task => {
                SessionCategory::Waiting
            }
            Some(AgentStatusState::Done) | None => SessionCategory::NeedsAction,
        }
    } else if session.status == SessionStatus::Running {
        SessionCategory::InProgress
    } else {
        SessionCategory::Done
    }
}

#[cfg(test)]
fn kind_for(
    session: &Session,
    turn: Option<UserTurnKind>,
    has_unanswered_proposal: bool,
    has_running_background_task: bool,
) -> Option<SessionKind> {
    kind_for_with_todo(
        session,
        turn,
        has_unanswered_proposal,
        false,
        false,
        has_running_background_task,
    )
}

pub(super) fn kind_for_with_todo(
    session: &Session,
    turn: Option<UserTurnKind>,
    has_unanswered_proposal: bool,
    has_unanswered_todo: bool,
    has_folded_todo: bool,
    has_running_background_task: bool,
) -> Option<SessionKind> {
    if session.is_current_tool_named("ExitPlanMode") {
        return Some(SessionKind::Plan);
    }

    if turn == Some(UserTurnKind::Ask) {
        return Some(SessionKind::Question);
    }
    if turn == Some(UserTurnKind::Allow) {
        return Some(SessionKind::Approve);
    }
    if has_unanswered_proposal {
        return Some(SessionKind::Proposal);
    }
    if has_unanswered_todo {
        return Some(SessionKind::Todo);
    }

    let Some(turn) = turn else {
        if has_folded_todo {
            return Some(SessionKind::Todo);
        }
        return (session.status == SessionStatus::Stopped && !has_running_background_task)
            .then_some(SessionKind::Stopped);
    };

    match turn {
        UserTurnKind::Ask => Some(SessionKind::Question),
        UserTurnKind::Allow => Some(SessionKind::Approve),
        UserTurnKind::Crit | UserTurnKind::Body => Some(SessionKind::Review),
        UserTurnKind::Failed => Some(SessionKind::Error),
        UserTurnKind::AgentStatus => (session.status != SessionStatus::Ended
            && !has_running_background_task)
            .then_some(SessionKind::Stopped),
        UserTurnKind::Merge => Some(SessionKind::Review),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::{AgentStatus, Engine, TmuxInfo};
    use crate::commands::agent::user_turn::user_turns;
    use crate::shared::config::{AgentConfig, AgentStatusConfig};
    use chrono::TimeZone;
    use rstest::rstest;
    use std::path::PathBuf;

    fn session(status: SessionStatus) -> Session {
        Session {
            launch_id: None,
            session_id: "session".to_string(),
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/workspace/project"),
            transcript_path: None,
            tty: None,
            tmux_info: None::<TmuxInfo>,
            status,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc.timestamp_opt(1_000, 0).unwrap(),
            updated_at: Utc.timestamp_opt(1_000, 0).unwrap(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: None,
            vibe_enabled: false,
            launched_with_vibe: false,
            work_type_pinned: false,
            child_launch: Default::default(),
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: Default::default(),
            pending_agent_task_ids: Default::default(),
            pending_permission_agent_ids: Default::default(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[rstest]
    #[case::waiting_tool(UserTurnKind::Ask, Some(SessionKind::Question))]
    #[case::permission(UserTurnKind::Allow, Some(SessionKind::Approve))]
    #[case::crit_review(UserTurnKind::Crit, Some(SessionKind::Review))]
    #[case::draft_review(UserTurnKind::Body, Some(SessionKind::Review))]
    #[case::failure(UserTurnKind::Failed, Some(SessionKind::Error))]
    #[case::merge(UserTurnKind::Merge, Some(SessionKind::Review))]
    fn maps_user_turn_kinds_to_web_kinds(
        #[case] turn: UserTurnKind,
        #[case] expected: Option<SessionKind>,
    ) {
        assert_eq!(
            kind_for(
                &session(SessionStatus::WaitingInput),
                Some(turn),
                false,
                false,
            ),
            expected
        );
    }

    #[test]
    fn maps_exit_plan_mode_to_plan_kind() {
        let mut session = session(SessionStatus::WaitingInput);
        session.current_tool = Some("ExitPlanMode(fixture details)".to_string());
        session.current_tool_name = Some("ExitPlanMode".to_string());

        assert_eq!(
            kind_for(&session, Some(UserTurnKind::Ask), true, false),
            Some(SessionKind::Plan)
        );
    }

    #[test]
    fn legacy_exit_plan_mode_display_name_keeps_plan_classification() {
        let mut session = session(SessionStatus::WaitingInput);
        session.current_tool = Some("ExitPlanMode".to_string());

        assert_eq!(
            (
                kind_for(&session, Some(UserTurnKind::Ask), true, false),
                category_for(&session, None, false, None),
            ),
            (Some(SessionKind::Plan), SessionCategory::NeedsAction,),
        );
    }

    #[rstest]
    #[case::question(Some(UserTurnKind::Ask), SessionKind::Question)]
    #[case::approval(Some(UserTurnKind::Allow), SessionKind::Approve)]
    fn pending_question_and_approval_kinds_precede_proposals(
        #[case] turn: Option<UserTurnKind>,
        #[case] expected: SessionKind,
    ) {
        assert_eq!(
            kind_for(&session(SessionStatus::WaitingInput), turn, true, false),
            Some(expected),
        );
    }

    #[rstest]
    #[case::todo(None, SessionKind::Todo)]
    #[case::question(Some(UserTurnKind::Ask), SessionKind::Question)]
    #[case::approval(Some(UserTurnKind::Allow), SessionKind::Approve)]
    fn pending_todos_follow_questions_and_approvals(
        #[case] turn: Option<UserTurnKind>,
        #[case] expected: SessionKind,
    ) {
        assert_eq!(
            kind_for_with_todo(
                &session(SessionStatus::WaitingInput),
                turn,
                false,
                true,
                false,
                false,
            ),
            Some(expected),
        );
    }

    #[test]
    fn exit_plan_mode_needs_action() {
        let mut session = session(SessionStatus::WaitingInput);
        session.current_tool = Some("ExitPlanMode(fixture details)".to_string());
        session.current_tool_name = Some("ExitPlanMode".to_string());

        assert_eq!(
            category_for(&session, None, false, None),
            SessionCategory::NeedsAction
        );
    }

    #[test]
    fn stopped_without_a_user_turn_has_stopped_kind() {
        assert_eq!(
            kind_for(&session(SessionStatus::Stopped), None, false, false),
            Some(SessionKind::Stopped)
        );
    }

    #[rstest]
    #[case::stopped(SessionStatus::Stopped, None, SessionCategory::NeedsAction)]
    #[case::user_turn(
        SessionStatus::WaitingInput,
        Some(UserTurnKind::Ask),
        SessionCategory::NeedsAction
    )]
    #[case::running(SessionStatus::Running, None, SessionCategory::InProgress)]
    #[case::paused(SessionStatus::Paused, None, SessionCategory::Done)]
    #[case::ended(SessionStatus::Ended, None, SessionCategory::Done)]
    fn maps_sessions_to_inbox_categories(
        #[case] status: SessionStatus,
        #[case] turn: Option<UserTurnKind>,
        #[case] expected: SessionCategory,
    ) {
        assert_eq!(category_for(&session(status), turn, false, None), expected);
    }

    #[rstest]
    #[case::paused_waiting(
        SessionStatus::Paused,
        Some(AgentStatusState::Waiting),
        None,
        false,
        SessionCategory::Waiting
    )]
    #[case::paused_waiting_with_background_task(
        SessionStatus::Paused,
        Some(AgentStatusState::Waiting),
        None,
        true,
        SessionCategory::Waiting
    )]
    #[case::paused_user(
        SessionStatus::Paused,
        Some(AgentStatusState::User),
        Some(UserTurnKind::AgentStatus),
        false,
        SessionCategory::NeedsAction
    )]
    #[case::paused_done(
        SessionStatus::Paused,
        Some(AgentStatusState::Done),
        None,
        false,
        SessionCategory::Done
    )]
    #[case::paused_without_status(SessionStatus::Paused, None, None, false, SessionCategory::Done)]
    #[case::ended_waiting(
        SessionStatus::Ended,
        Some(AgentStatusState::Waiting),
        None,
        false,
        SessionCategory::Done
    )]
    #[case::ended_user_status(
        SessionStatus::Ended,
        Some(AgentStatusState::User),
        Some(UserTurnKind::AgentStatus),
        false,
        SessionCategory::Done
    )]
    fn paused_and_ended_sessions_follow_agent_status_rules(
        #[case] status: SessionStatus,
        #[case] agent_status_state: Option<AgentStatusState>,
        #[case] turn: Option<UserTurnKind>,
        #[case] has_running_background_task: bool,
        #[case] expected: SessionCategory,
    ) {
        let session = session(status);

        assert_eq!(
            category_for(
                &session,
                turn,
                has_running_background_task,
                agent_status_state
            ),
            expected
        );
    }

    #[rstest]
    #[case::configured_user(
        "fixture_user_status",
        AgentStatusState::User,
        Some(UserTurnKind::AgentStatus),
        false,
        SessionCategory::NeedsAction,
        Some(SessionKind::Stopped)
    )]
    #[case::configured_user_with_background_task(
        "fixture_user_status",
        AgentStatusState::User,
        Some(UserTurnKind::AgentStatus),
        true,
        SessionCategory::NeedsAction,
        None
    )]
    #[case::configured_waiting(
        "fixture_waiting_status",
        AgentStatusState::Waiting,
        None,
        false,
        SessionCategory::Waiting,
        Some(SessionKind::Stopped)
    )]
    #[case::configured_waiting_with_background_task(
        "fixture_waiting_status",
        AgentStatusState::Waiting,
        None,
        true,
        SessionCategory::Waiting,
        None
    )]
    #[case::configured_done(
        "fixture_done_status",
        AgentStatusState::Done,
        None,
        false,
        SessionCategory::Done,
        Some(SessionKind::Stopped)
    )]
    #[case::configured_done_with_background_task(
        "fixture_done_status",
        AgentStatusState::Done,
        None,
        true,
        SessionCategory::Waiting,
        None
    )]
    fn stopped_agent_statuses_follow_configured_state(
        #[case] status_kind: &str,
        #[case] state: AgentStatusState,
        #[case] expected_turn: Option<UserTurnKind>,
        #[case] has_running_background_task: bool,
        #[case] expected_category: SessionCategory,
        #[case] expected_kind: Option<SessionKind>,
    ) {
        let mut session = session(SessionStatus::Stopped);
        session.agent_status = Some(AgentStatus {
            kind: status_kind.to_string(),
            note: "Waiting for a task result.".to_string(),
            set_at: None,
            wait: None,
        });
        let mut agent_config = AgentConfig::default();
        agent_config
            .statuses
            .insert(status_kind.to_string(), AgentStatusConfig { state });
        let turn = user_turns([&session], &agent_config)
            .first()
            .map(|turn| turn.kind);

        assert_eq!(
            (
                turn,
                category_for(&session, turn, has_running_background_task, Some(state)),
                kind_for_with_todo(
                    &session,
                    turn,
                    false,
                    false,
                    false,
                    has_running_background_task,
                ),
            ),
            (expected_turn, expected_category, expected_kind),
        );
    }
    #[rstest]
    #[case::without_background_task(false)]
    #[case::with_background_task(true)]
    fn running_session_returns_to_in_progress_while_waiting_status_is_set(
        #[case] has_running_background_task: bool,
    ) {
        let mut session = session(SessionStatus::Running);
        session.agent_status = Some(AgentStatus {
            kind: "fixture_waiting_status".to_string(),
            note: "Waiting for a task result.".to_string(),
            set_at: None,
            wait: None,
        });

        assert_eq!(
            category_for(
                &session,
                None,
                has_running_background_task,
                Some(AgentStatusState::Waiting)
            ),
            SessionCategory::InProgress,
        );
    }

    #[rstest]
    #[case::before_the_deadline(Some(3_000), false, 1_000, SessionCategory::Later)]
    #[case::until_activity(None, true, 1_000, SessionCategory::Later)]
    #[case::deadline_passed(Some(1_500), false, 1_000, SessionCategory::NeedsAction)]
    #[case::activity_since(Some(3_000), false, 1_800, SessionCategory::NeedsAction)]
    fn later_takes_unanswered_items_out_of_needs_action(
        #[case] later_until: Option<i64>,
        #[case] until_activity: bool,
        #[case] updated_at: i64,
        #[case] expected: SessionCategory,
    ) {
        let at = |seconds| Utc.timestamp_opt(seconds, 0).unwrap();
        let mut session = session(SessionStatus::Stopped);
        session.updated_at = at(updated_at);
        let state = store::WatchWebSessionState {
            session_id: session.session_id.clone(),
            later_until: later_until.map(at),
            activity_snapshot: Some(at(1_000)),
            until_activity,
            blocker_later_disabled: false,
            until_done_task_id: None,
            until_done_targets: None,
            until_done_registered_at: None,
            is_today: false,
            is_compacting: false,
            compacting_started_at: None,
            compaction_estimate_seconds: None,
            restart_when_idle: false,
            primary_task_id: None,
        };

        assert_eq!(
            categories_for_with_todo_later(
                &session,
                TodoLaterCategoryContext {
                    turn: None,
                    needs_action: true,
                    has_folded_todo: false,
                    has_running_background_task: false,
                    agent_status_state: None,
                    state: Some(&state),
                    now: at(2_000),
                },
            ),
            (expected, SessionCategory::NeedsAction),
        );
    }

    #[rstest]
    #[case::without_background_task(false)]
    #[case::with_background_task(true)]
    fn active_later_state_keeps_precedence_over_waiting_status(
        #[case] has_running_background_task: bool,
    ) {
        let mut session = session(SessionStatus::Stopped);
        session.agent_status = Some(AgentStatus {
            kind: "fixture_waiting_status".to_string(),
            note: "Waiting for a task result.".to_string(),
            set_at: None,
            wait: None,
        });
        let state = store::WatchWebSessionState {
            session_id: session.session_id.clone(),
            later_until: Some(Utc.timestamp_opt(3_000, 0).unwrap()),
            activity_snapshot: None,
            until_activity: false,
            blocker_later_disabled: false,
            until_done_task_id: None,
            until_done_targets: None,
            until_done_registered_at: None,
            is_today: false,
            is_compacting: false,
            compacting_started_at: None,
            compaction_estimate_seconds: None,
            restart_when_idle: false,
            primary_task_id: None,
        };

        assert_eq!(
            category_for_with_later(
                &session,
                None,
                false,
                has_running_background_task,
                Some(AgentStatusState::Waiting),
                Some(&state),
                Utc.timestamp_opt(2_000, 0).unwrap(),
            ),
            SessionCategory::Later,
        );
    }

    struct BlockerCategoryInput {
        status: SessionStatus,
        waiting_blocker_count: usize,
        failed_blocker_count: usize,
        needs_action: bool,
        watch_web_until_done: bool,
        blocker_later_disabled: bool,
    }

    #[rstest]
    #[case::watch_web_until_done_keeps_later_after_activity(
        BlockerCategoryInput {
            status: SessionStatus::Running,
            waiting_blocker_count: 1,
            failed_blocker_count: 0,
            needs_action: false,
            watch_web_until_done: true,
            blocker_later_disabled: false,
        },
        (SessionCategory::Later, SessionCategory::InProgress)
    )]
    #[case::tq_cli_blocker_does_not_force_running_session_to_later(
        BlockerCategoryInput {
            status: SessionStatus::Running,
            waiting_blocker_count: 1,
            failed_blocker_count: 0,
            needs_action: false,
            watch_web_until_done: false,
            blocker_later_disabled: false,
        },
        (SessionCategory::InProgress, SessionCategory::InProgress)
    )]
    #[case::tq_cli_blocker_does_not_force_done_session_to_needs_action(
        BlockerCategoryInput {
            status: SessionStatus::Ended,
            waiting_blocker_count: 0,
            failed_blocker_count: 1,
            needs_action: false,
            watch_web_until_done: false,
            blocker_later_disabled: false,
        },
        (SessionCategory::Done, SessionCategory::Done)
    )]
    #[case::watch_web_failure_returns_done_session_to_needs_action(
        BlockerCategoryInput {
            status: SessionStatus::Ended,
            waiting_blocker_count: 0,
            failed_blocker_count: 1,
            needs_action: false,
            watch_web_until_done: true,
            blocker_later_disabled: false,
        },
        (SessionCategory::NeedsAction, SessionCategory::NeedsAction)
    )]
    #[case::watch_web_failure_does_not_interrupt_a_running_turn(
        BlockerCategoryInput {
            status: SessionStatus::Running,
            waiting_blocker_count: 0,
            failed_blocker_count: 1,
            needs_action: false,
            watch_web_until_done: true,
            blocker_later_disabled: false,
        },
        (SessionCategory::InProgress, SessionCategory::InProgress)
    )]
    #[case::back_now_disables_waiting_blocker_later(
        BlockerCategoryInput {
            status: SessionStatus::Running,
            waiting_blocker_count: 1,
            failed_blocker_count: 0,
            needs_action: false,
            watch_web_until_done: true,
            blocker_later_disabled: true,
        },
        (SessionCategory::InProgress, SessionCategory::InProgress)
    )]
    #[case::back_now_disables_failed_blocker_needs_action(
        BlockerCategoryInput {
            status: SessionStatus::Ended,
            waiting_blocker_count: 0,
            failed_blocker_count: 1,
            needs_action: false,
            watch_web_until_done: true,
            blocker_later_disabled: true,
        },
        (SessionCategory::Done, SessionCategory::Done)
    )]
    #[case::waiting_blockers_do_not_hide_needs_action(
        BlockerCategoryInput {
            status: SessionStatus::Running,
            waiting_blocker_count: 1,
            failed_blocker_count: 0,
            needs_action: true,
            watch_web_until_done: true,
            blocker_later_disabled: false,
        },
        (SessionCategory::NeedsAction, SessionCategory::NeedsAction)
    )]
    #[case::resolved_blockers_release_later_with_until_done_state(
        BlockerCategoryInput {
            status: SessionStatus::Running,
            waiting_blocker_count: 0,
            failed_blocker_count: 0,
            needs_action: false,
            watch_web_until_done: true,
            blocker_later_disabled: false,
        },
        (SessionCategory::InProgress, SessionCategory::InProgress)
    )]
    fn blocker_state_updates_the_session_categories(
        #[case] input: BlockerCategoryInput,
        #[case] expected: (SessionCategory, SessionCategory),
    ) {
        let BlockerCategoryInput {
            status,
            waiting_blocker_count,
            failed_blocker_count,
            needs_action,
            watch_web_until_done,
            blocker_later_disabled,
        } = input;
        let mut session = session(status);
        session.updated_at = Utc.timestamp_opt(2_000, 0).unwrap();
        let state = store::WatchWebSessionState {
            session_id: session.session_id.clone(),
            later_until: None,
            activity_snapshot: Some(Utc.timestamp_opt(1_000, 0).unwrap()),
            until_activity: false,
            blocker_later_disabled,
            until_done_task_id: watch_web_until_done.then(|| "task-primary".to_string()),
            until_done_targets: watch_web_until_done.then(|| vec!["requested-target".to_string()]),
            until_done_registered_at: None,
            is_today: false,
            is_compacting: false,
            compacting_started_at: None,
            compaction_estimate_seconds: None,
            restart_when_idle: false,
            primary_task_id: None,
        };

        let category = category_for_with_later(
            &session,
            None,
            needs_action,
            false,
            None,
            Some(&state),
            Utc.timestamp_opt(2_000, 0).unwrap(),
        );

        assert_eq!(
            categories_with_blockers(
                category,
                category_for_with_needs_action(&session, None, needs_action, false, None,),
                &super::super::blocker_summary::SessionBlockerSummary {
                    blockers: Vec::new(),
                    waiting_count: Some(waiting_blocker_count),
                    failed_count: failed_blocker_count,
                },
                needs_action,
                watch_web_until_done,
                state.blocker_later_disabled,
                session.is_turn_running(),
            ),
            expected,
        );
    }
}
