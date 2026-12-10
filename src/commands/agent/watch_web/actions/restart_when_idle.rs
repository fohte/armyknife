mod worker;

pub(in crate::commands::agent::watch_web) use worker::{
    RetryScheduler as RestartWhenIdleRetryScheduler, spawn_restart_when_idle,
};
pub(super) use worker::{process_pending, process_pending_with_agent_pid};

use crate::commands::agent::types::{Engine, Session, SessionStatus};

pub(super) fn should_restart_when_idle(session: &Session, codex_idle: bool) -> bool {
    should_restart_when_idle_except_codex(session)
        && (session.status == SessionStatus::Paused
            || session.engine != Engine::Codex
            || codex_idle)
}

pub(super) fn should_restart_when_idle_except_codex(session: &Session) -> bool {
    matches!(
        session.status,
        SessionStatus::Stopped | SessionStatus::Paused
    ) && !session.has_pending_bg_tasks()
        && !session.has_pending_permission_requests()
        && super::super::session_restart::can_restart(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::TmuxInfo;
    use rstest::{fixture, rstest};
    use std::collections::BTreeSet;
    use tempfile::TempDir;

    #[derive(Debug, Clone, Copy)]
    struct IdleConditions {
        status: SessionStatus,
        has_background_task: bool,
        has_subagent: bool,
        has_permission_request: bool,
        engine: Engine,
        codex_idle: bool,
    }

    #[fixture]
    fn stopped_session() -> (TempDir, Session) {
        let directory = tempfile::tempdir().unwrap();
        let session = Session {
            session_id: "fixture-session".to_string(),
            cwd: directory.path().to_path_buf(),
            tmux_info: Some(TmuxInfo {
                session_name: "fixture-session".to_string(),
                window_name: "fixture-window".to_string(),
                window_index: 0,
                pane_id: "%17".to_string(),
                socket_path: None,
            }),
            status: SessionStatus::Stopped,
            engine: Engine::Claude,
            archived_at: None,
            ..serde_json::from_value(serde_json::json!({
                "launch_id": null,
                "session_id": "fixture-session",
                "cwd": directory.path(),
                "transcript_path": null,
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-01T00:00:00Z",
                "status": "stopped",
                "last_message": null
            }))
            .unwrap()
        };
        (directory, session)
    }

    #[rstest]
    #[case::all_conditions_hold(
        IdleConditions {
            status: SessionStatus::Stopped,
            has_background_task: false,
            has_subagent: false,
            has_permission_request: false,
            engine: Engine::Claude,
            codex_idle: true,
        },
        true
    )]
    #[case::turn_has_not_ended(
        IdleConditions {
            status: SessionStatus::Running,
            has_background_task: false,
            has_subagent: false,
            has_permission_request: false,
            engine: Engine::Claude,
            codex_idle: true,
        },
        false
    )]
    #[case::background_task_is_pending(
        IdleConditions {
            status: SessionStatus::Stopped,
            has_background_task: true,
            has_subagent: false,
            has_permission_request: false,
            engine: Engine::Claude,
            codex_idle: true,
        },
        false
    )]
    #[case::permission_request_is_pending(
        IdleConditions {
            status: SessionStatus::Stopped,
            has_background_task: false,
            has_subagent: false,
            has_permission_request: true,
            engine: Engine::Claude,
            codex_idle: true,
        },
        false
    )]
    #[case::subagent_is_pending(
        IdleConditions {
            status: SessionStatus::Stopped,
            has_background_task: false,
            has_subagent: true,
            has_permission_request: false,
            engine: Engine::Claude,
            codex_idle: true,
        },
        false
    )]
    #[case::codex_thread_is_active(
        IdleConditions {
            status: SessionStatus::Stopped,
            has_background_task: false,
            has_subagent: false,
            has_permission_request: false,
            engine: Engine::Codex,
            codex_idle: false,
        },
        false
    )]
    fn restart_waits_until_every_idle_condition_holds(
        stopped_session: (TempDir, Session),
        #[case] conditions: IdleConditions,
        #[case] expected: bool,
    ) {
        let (_directory, mut session) = stopped_session;
        session.status = conditions.status;
        session.engine = conditions.engine;
        session.pending_bg_task_ids = if conditions.has_background_task {
            BTreeSet::from(["fixture-task".to_string()])
        } else {
            BTreeSet::new()
        };
        session.pending_agent_task_ids = if conditions.has_subagent {
            BTreeSet::from(["fixture-agent-task".to_string()])
        } else {
            BTreeSet::new()
        };
        session.pending_permission_agent_ids = if conditions.has_permission_request {
            BTreeSet::from(["fixture-agent".to_string()])
        } else {
            BTreeSet::new()
        };

        assert_eq!(
            should_restart_when_idle(&session, conditions.codex_idle),
            expected
        );
    }

    #[rstest]
    fn paused_sessions_are_idle_even_for_codex(stopped_session: (TempDir, Session)) {
        let (_directory, mut session) = stopped_session;
        session.engine = Engine::Codex;
        session.status = SessionStatus::Paused;

        assert!(should_restart_when_idle(&session, false));
    }
}
