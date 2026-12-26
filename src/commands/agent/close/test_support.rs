use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;

use anyhow::{Result, bail};
use chrono::{Duration, Utc};
use rstest::fixture;

use super::super::types::{BG_RUN_PENDING_TASK_MARKER, Engine, Session, SessionStatus, TmuxInfo};
use super::CloseRuntime;
use crate::shared::file_lock::LockedFile;

#[fixture]
pub(super) fn tmux_info() -> TmuxInfo {
    TmuxInfo {
        session_name: "test".to_string(),
        window_name: "agent".to_string(),
        window_index: 1,
        pane_id: "%42".to_string(),
        socket_path: Some("/tmp/tmux-test/socket".to_string()),
    }
}

#[fixture]
pub(super) fn session() -> Session {
    Session {
        launch_id: None,
        archived_at: None,
        pr_context: None,
        created_pr_urls: Vec::new(),
        session_id: "session-1".to_string(),
        work_type: None,
        work_type_pinned: false,
        vibe_enabled: false,
        launched_with_vibe: false,
        child_launch: Default::default(),
        crit_urls: Vec::new(),
        crit_not_waiting_urls: Default::default(),
        web_uis: Vec::new(),
        pending_human_review_ids: Default::default(),
        cwd: PathBuf::from("/tmp/test-repo"),
        transcript_path: None,
        tty: None,
        tmux_info: Some(tmux_info()),
        status: SessionStatus::Stopped,
        created_at: Utc::now(),
        updated_at: Utc::now(),
        last_prompted_at: None,
        last_message: None,
        current_tool: None,
        current_tool_name: None,
        label: None,
        ancestor_session_ids: Vec::new(),
        pending_bg_task_ids: BTreeSet::new(),
        pending_agent_task_ids: BTreeSet::new(),
        pending_permission_agent_ids: BTreeSet::new(),
        status_after_permission: None,
        pending_permission_request_ids: Default::default(),
        read_at: None,
        sweep_signaled: false,
        stop_blocked_by_armyknife: false,
        prompt_id: None,
        agent_status: None,
        agent_status_clear_pending: false,
        engine: Engine::Claude,
        model: None,
        effort: None,
        persistent_skill: None,
    }
}

#[fixture]
pub(super) fn orphaned_codex_session(mut session: Session) -> Session {
    session.tmux_info = None;
    session.status = SessionStatus::Running;
    session.updated_at = Utc::now() - Duration::hours(1);
    session.engine = Engine::Codex;
    session
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Call {
    PaneExists(Option<String>, String),
    PaneSession(Option<String>, String),
    Draft(Option<String>, String, Engine),
    ResolvePid(Option<String>, String, Engine),
    LatestTurnStatus(String),
    PendingBgRun(String),
    OrphanedCodexSession(String),
    StopBackgroundTasks(String),
    GracefulQuit(Option<String>, String, u32),
    Sigterm(u32),
    WaitForExit(u32),
    EndCodexSession(String),
    KillPane(Option<String>, String),
}

pub(super) struct FakeRuntime {
    pub(super) calls: RefCell<Vec<Call>>,
    pub(super) ended_sessions: RefCell<Vec<String>>,
    pub(super) recheck_pending_work: RefCell<Vec<bool>>,
    pub(super) delivery_lock_requests: RefCell<Vec<String>>,
    pub(super) pane_exists: Result<bool>,
    pub(super) pane_session_id: Option<String>,
    pub(super) draft: Option<bool>,
    pub(super) turn_status: std::result::Result<Option<String>, String>,
    pub(super) pending_bg_run: std::result::Result<bool, String>,
    pub(super) orphaned_codex_session: std::result::Result<bool, String>,
    pub(super) pid: Option<u32>,
    pub(super) pid_error: Option<String>,
    pub(super) stop_tasks_error: Option<String>,
    pub(super) graceful_result: io::Result<bool>,
    pub(super) signal_result: io::Result<()>,
    pub(super) wait_for_exit: bool,
}

impl Default for FakeRuntime {
    fn default() -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            ended_sessions: RefCell::new(Vec::new()),
            recheck_pending_work: RefCell::new(Vec::new()),
            delivery_lock_requests: RefCell::new(Vec::new()),
            pane_exists: Ok(true),
            pane_session_id: Some("session-1".to_string()),
            draft: Some(false),
            turn_status: Ok(None),
            pending_bg_run: Ok(false),
            orphaned_codex_session: Ok(false),
            pid: Some(42),
            pid_error: None,
            stop_tasks_error: None,
            graceful_result: Ok(true),
            signal_result: Ok(()),
            wait_for_exit: true,
        }
    }
}

impl CloseRuntime for FakeRuntime {
    fn lock_watch_web_until_done_delivery(&self, session_id: &str) -> Result<Option<LockedFile>> {
        self.delivery_lock_requests
            .borrow_mut()
            .push(session_id.to_owned());
        Ok(None)
    }

    fn pane_exists(&self, tmux_info: &TmuxInfo) -> Result<bool> {
        self.calls.borrow_mut().push(Call::PaneExists(
            tmux_info.socket_path.clone(),
            tmux_info.pane_id.clone(),
        ));
        match &self.pane_exists {
            Ok(exists) => Ok(*exists),
            Err(error) => Err(anyhow::anyhow!(error.to_string())),
        }
    }

    fn pane_session_id(&self, tmux_info: &TmuxInfo) -> Option<String> {
        self.calls.borrow_mut().push(Call::PaneSession(
            tmux_info.socket_path.clone(),
            tmux_info.pane_id.clone(),
        ));
        self.pane_session_id.clone()
    }

    fn has_draft(&self, tmux_info: &TmuxInfo, engine: Engine) -> Option<bool> {
        self.calls.borrow_mut().push(Call::Draft(
            tmux_info.socket_path.clone(),
            tmux_info.pane_id.clone(),
            engine,
        ));
        self.draft
    }

    fn latest_codex_turn_status(&self, thread_id: &str) -> Result<Option<String>> {
        self.calls
            .borrow_mut()
            .push(Call::LatestTurnStatus(thread_id.to_string()));
        match &self.turn_status {
            Ok(status) => Ok(status.clone()),
            Err(error) => bail!(error.clone()),
        }
    }

    fn has_pending_bg_run(&self, session_id: &str) -> Result<bool> {
        self.calls
            .borrow_mut()
            .push(Call::PendingBgRun(session_id.to_string()));
        match &self.pending_bg_run {
            Ok(pending) => Ok(*pending),
            Err(error) => bail!(error.clone()),
        }
    }

    fn include_pending_status(&self, session: &mut Session) {
        if matches!(self.pending_bg_run, Ok(true)) {
            session
                .pending_bg_task_ids
                .insert(BG_RUN_PENDING_TASK_MARKER.to_string());
        }
    }

    fn is_orphaned_codex_session(&self, thread_id: &str) -> Result<bool> {
        self.calls
            .borrow_mut()
            .push(Call::OrphanedCodexSession(thread_id.to_string()));
        match &self.orphaned_codex_session {
            Ok(orphaned) => Ok(*orphaned),
            Err(error) => bail!(error.clone()),
        }
    }

    fn resolve_agent_pid(&self, tmux_info: &TmuxInfo, engine: Engine) -> Result<Option<u32>> {
        self.calls.borrow_mut().push(Call::ResolvePid(
            tmux_info.socket_path.clone(),
            tmux_info.pane_id.clone(),
            engine,
        ));
        if let Some(error) = &self.pid_error {
            return Err(anyhow::anyhow!(error.clone()));
        }
        Ok(self.pid)
    }

    fn stop_background_tasks(&self, session_id: &str) -> Result<()> {
        self.calls
            .borrow_mut()
            .push(Call::StopBackgroundTasks(session_id.to_string()));
        match &self.stop_tasks_error {
            Some(error) => bail!(error.clone()),
            None => Ok(()),
        }
    }

    fn request_graceful_quit(&self, tmux_info: &TmuxInfo, pid: u32) -> io::Result<bool> {
        self.calls.borrow_mut().push(Call::GracefulQuit(
            tmux_info.socket_path.clone(),
            tmux_info.pane_id.clone(),
            pid,
        ));
        match &self.graceful_result {
            Ok(result) => Ok(*result),
            Err(error) => Err(io::Error::new(error.kind(), error.to_string())),
        }
    }

    fn send_sigterm(&self, pid: u32) -> io::Result<()> {
        self.calls.borrow_mut().push(Call::Sigterm(pid));
        match &self.signal_result {
            Ok(()) => Ok(()),
            Err(error) => Err(io::Error::new(error.kind(), error.to_string())),
        }
    }

    fn wait_for_exit(&self, pid: u32) -> bool {
        self.calls.borrow_mut().push(Call::WaitForExit(pid));
        self.wait_for_exit
    }

    fn end_codex_session(&self, session_id: &str) -> Result<()> {
        self.calls
            .borrow_mut()
            .push(Call::EndCodexSession(session_id.to_string()));
        Ok(())
    }

    fn mark_session_ended(&self, session_id: &str) -> Result<()> {
        self.ended_sessions
            .borrow_mut()
            .push(session_id.to_string());
        Ok(())
    }

    fn mark_session_ended_if_unchanged(
        &self,
        expected_session: &Session,
        recheck_pending_work: bool,
    ) -> Result<bool> {
        self.recheck_pending_work
            .borrow_mut()
            .push(recheck_pending_work);
        self.ended_sessions
            .borrow_mut()
            .push(expected_session.session_id.clone());
        Ok(true)
    }

    fn kill_pane(&self, tmux_info: &TmuxInfo) -> Result<()> {
        self.calls.borrow_mut().push(Call::KillPane(
            tmux_info.socket_path.clone(),
            tmux_info.pane_id.clone(),
        ));
        Ok(())
    }
}

fn test_socket_path() -> Option<String> {
    Some("/tmp/tmux-test/socket".to_string())
}

pub(super) fn pane_exists_call() -> Call {
    Call::PaneExists(test_socket_path(), "%42".to_string())
}

pub(super) fn resolve_pid_call(engine: Engine) -> Call {
    Call::ResolvePid(test_socket_path(), "%42".to_string(), engine)
}

pub(super) fn pane_session_call() -> Call {
    Call::PaneSession(test_socket_path(), "%42".to_string())
}

pub(super) fn draft_call(engine: Engine) -> Call {
    Call::Draft(test_socket_path(), "%42".to_string(), engine)
}

pub(super) fn stop_tasks_call() -> Call {
    Call::StopBackgroundTasks("session-1".to_string())
}

pub(super) fn graceful_quit_call(pid: u32) -> Call {
    Call::GracefulQuit(test_socket_path(), "%42".to_string(), pid)
}

pub(super) fn kill_pane_call() -> Call {
    Call::KillPane(test_socket_path(), "%42".to_string())
}
