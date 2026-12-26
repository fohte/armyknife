mod worker;

pub(super) use worker::process_pending;
pub(in crate::commands::agent::watch_web) use worker::{
    RetryScheduler as RestartWhenIdleRetryScheduler, spawn_restart_when_idle,
};

use crate::commands::agent::types::{Engine, Session, SessionStatus};

pub(super) fn should_restart_when_idle(session: &Session, codex_idle: bool) -> bool {
    should_restart_when_idle_except_codex(session)
        && (session.status == SessionStatus::Paused
            || session.engine != Engine::Codex
            || codex_idle)
}

pub(super) fn should_restart_when_idle_except_codex(session: &Session) -> bool {
    is_idle_except_codex(session) && super::super::session_restart::can_restart(session)
}

/// Whether the app server says the thread is not running. `None` for a status that does not tell.
pub(super) fn codex_thread_status_is_idle(status: Option<&str>) -> Option<bool> {
    match status {
        // The app server stops tracking the turn and its requests once it reports `systemError`.
        Some("idle" | "systemError") => Some(true),
        Some("active") => Some(false),
        _ => None,
    }
}

/// Whether a held message may go out. Background tasks and subagents don't hold it back.
fn accepts_held_message_except_codex(session: &Session) -> bool {
    session.has_turn_ended()
        && !session.has_pending_permission_requests()
        && !session.sweep_signaled
}

/// Whether the agent has nothing left to do, so a restart loses no work.
fn is_idle_except_codex(session: &Session) -> bool {
    super::super::session_restart::has_no_work_to_lose(session) && !session.sweep_signaled
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::session_status::include_restart_blocking_status_in;
    use crate::commands::agent::types::TmuxInfo;
    use crate::shared::hex;
    use rstest::{fixture, rstest};
    use std::collections::BTreeSet;
    use std::path::Path;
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
    #[case::failed_turn(
        IdleConditions {
            status: SessionStatus::Failed,
            has_background_task: false,
            has_subagent: false,
            has_permission_request: false,
            engine: Engine::Claude,
            codex_idle: true,
        },
        true
    )]
    #[case::failed_turn_with_a_background_task(
        IdleConditions {
            status: SessionStatus::Failed,
            has_background_task: true,
            has_subagent: false,
            has_permission_request: false,
            engine: Engine::Claude,
            codex_idle: true,
        },
        false
    )]
    #[case::failed_turn_with_a_subagent(
        IdleConditions {
            status: SessionStatus::Failed,
            has_background_task: false,
            has_subagent: true,
            has_permission_request: false,
            engine: Engine::Claude,
            codex_idle: true,
        },
        false
    )]
    #[case::failed_turn_with_a_permission_request(
        IdleConditions {
            status: SessionStatus::Failed,
            has_background_task: false,
            has_subagent: false,
            has_permission_request: true,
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
    #[case::idle(Some("idle"), Some(true))]
    #[case::system_error(Some("systemError"), Some(true))]
    #[case::active(Some("active"), Some(false))]
    #[case::not_loaded(Some("notLoaded"), None)]
    #[case::missing(None, None)]
    fn reads_whether_a_codex_thread_is_idle(
        #[case] status: Option<&str>,
        #[case] expected: Option<bool>,
    ) {
        assert_eq!(codex_thread_status_is_idle(status), expected);
    }

    fn write_task_marker(tasks_root: &Path, session_id: &str, command: Option<&[&str]>) {
        let directory = tasks_root.join(hex::encode(session_id.as_bytes()));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(
            directory.join(format!("{}.pending", uuid::Uuid::new_v4())),
            serde_json::json!({
                "parent_pid": std::process::id(),
                "worker_pid": null,
                "command_pid": null,
                "command": command,
            })
            .to_string(),
        )
        .unwrap();
    }

    #[rstest]
    #[case::crit(&[Some(&["crit"][..])], &[], true)]
    #[case::crit_approval_by_path(&[Some(&["/opt/example/bin/crit-approval", "--example"][..])], &[], true)]
    #[case::other_command(&[Some(&["make", "example-check"][..])], &[], false)]
    #[case::crit_and_other_command(&[Some(&["crit"][..]), Some(&["make"][..])], &[], false)]
    #[case::crit_through_shell(&[Some(&["/bin/sh", "-c", "crit"][..])], &[], false)]
    #[case::command_not_recorded(&[None], &[], false)]
    #[case::crit_and_agent_owned_task(&[Some(&["crit"][..])], &["fixture-task"], false)]
    fn restart_does_not_wait_for_detached_crit_reviews(
        stopped_session: (TempDir, Session),
        #[case] commands: &[Option<&[&str]>],
        #[case] agent_task_ids: &[&str],
        #[case] expected: bool,
    ) {
        let (directory, mut session) = stopped_session;
        for command in commands {
            write_task_marker(directory.path(), &session.session_id, *command);
        }
        session.pending_bg_task_ids = agent_task_ids.iter().map(|id| id.to_string()).collect();

        include_restart_blocking_status_in(&mut session, directory.path());

        assert_eq!(should_restart_when_idle(&session, true), expected);
    }

    #[rstest]
    fn restart_waits_when_the_task_registry_is_unreadable(stopped_session: (TempDir, Session)) {
        let (directory, mut session) = stopped_session;
        let tasks_root = directory.path().join("not-a-directory");
        std::fs::write(&tasks_root, "").unwrap();

        include_restart_blocking_status_in(&mut session, &tasks_root);

        assert!(!should_restart_when_idle(&session, true));
    }

    #[rstest]
    fn paused_sessions_are_idle_even_for_codex(stopped_session: (TempDir, Session)) {
        let (_directory, mut session) = stopped_session;
        session.engine = Engine::Codex;
        session.status = SessionStatus::Paused;

        assert!(should_restart_when_idle(&session, false));
    }
}
