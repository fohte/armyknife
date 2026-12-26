use std::fs;
use std::path::PathBuf;

use chrono::{TimeDelta, Utc};
use rstest::fixture;
use tempfile::TempDir;

use crate::commands::agent::types::{Engine, Session, SessionStatus, TmuxInfo};

pub(super) struct TestSessionDir {
    pub(super) temp_dir: TempDir,
    pub(super) sessions_dir: PathBuf,
}

pub(super) struct IncompleteTodoSession {
    pub(super) test_session_dir: TestSessionDir,
    pub(super) now: chrono::DateTime<Utc>,
    pub(super) session_id: String,
    pub(super) todo_seq: i64,
}

#[fixture]
pub(super) fn test_session_dir() -> TestSessionDir {
    let temp_dir = TempDir::new().expect("temp directory creation should succeed");
    let sessions_dir = temp_dir.path().join("sessions");
    fs::create_dir_all(&sessions_dir).expect("sessions directory creation should succeed");
    TestSessionDir {
        temp_dir,
        sessions_dir,
    }
}

#[fixture]
pub(super) fn incomplete_todo_session(test_session_dir: TestSessionDir) -> IncompleteTodoSession {
    use super::database::add_agent_todo;

    let now = Utc::now();
    let session_id = "session-with-todo".to_string();
    let mut session = make_session(&session_id, Engine::Codex);
    session.status = SessionStatus::Ended;
    session.updated_at = now - TimeDelta::days(super::ENDED_SESSION_RETENTION_DAYS + 1);
    super::save_session_to(&test_session_dir.sessions_dir, &session)
        .expect("session save should succeed");
    let todo_seq = add_agent_todo(
        &test_session_dir.sessions_dir,
        &session_id,
        "Finish task",
        None,
        false,
    )
    .expect("todo should be created");

    IncompleteTodoSession {
        test_session_dir,
        now,
        session_id,
        todo_seq,
    }
}

pub(super) fn make_session(session_id: &str, engine: Engine) -> Session {
    Session {
        launch_id: None,
        archived_at: None,
        pr_context: None,
        created_pr_urls: Vec::new(),
        session_id: session_id.to_string(),
        crit_urls: Vec::new(),
        crit_not_waiting_urls: Default::default(),
        web_uis: Vec::new(),
        pending_human_review_ids: Default::default(),
        cwd: PathBuf::from("/tmp/example-worktree"),
        transcript_path: None,
        tty: None,
        tmux_info: Some(TmuxInfo {
            session_name: "example".to_string(),
            window_name: "example".to_string(),
            window_index: 0,
            pane_id: "%1".to_string(),
            socket_path: None,
        }),
        status: SessionStatus::Stopped,
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_prompted_at: None,
        last_message: None,
        current_tool: None,
        current_tool_name: None,
        label: None,
        work_type: None,
        work_type_pinned: false,
        vibe_enabled: false,
        launched_with_vibe: false,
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
        agent_status: None,
        agent_status_clear_pending: false,
        engine,
        model: None,
        effort: None,
        persistent_skill: None,
    }
}
