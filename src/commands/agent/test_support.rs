use std::collections::BTreeSet;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Result, anyhow};
use chrono::{TimeZone, Utc};
use rstest::fixture;

use super::review_queue::{ReviewQueueStateReader, ReviewQueueTmux};
use super::types::{Engine, Session, SessionStatus};
use crate::infra::tmux;

#[derive(Default)]
pub(super) struct FakeReviewQueueTmux {
    calls: AtomicUsize,
    options: Mutex<HashMap<(String, String), String>>,
    pane_alive: Mutex<Option<std::result::Result<bool, String>>>,
    editor_sessions: Mutex<HashSet<String>>,
    displayed: Mutex<HashMap<String, String>>,
}

impl FakeReviewQueueTmux {
    pub(super) fn call_count(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }

    pub(super) fn set_option_value(&self, pane_id: &str, option: &str, value: &str) {
        self.options
            .lock()
            .expect("options should lock")
            .insert((pane_id.to_string(), option.to_string()), value.to_string());
    }

    pub(super) fn set_pane_alive(&self, alive: std::result::Result<bool, String>) {
        *self.pane_alive.lock().expect("pane status should lock") = Some(alive);
    }

    pub(super) fn set_editor_alive(&self, session: &str, alive: bool) {
        let mut sessions = self
            .editor_sessions
            .lock()
            .expect("editor session status should lock");
        if alive {
            sessions.insert(session.to_string());
        } else {
            sessions.remove(session);
        }
    }

    pub(super) fn set_displayed(&self, parent: &str, pane: &str) {
        self.displayed
            .lock()
            .expect("displayed pane state should lock")
            .insert(parent.to_string(), pane.to_string());
    }

    pub(super) fn option(&self, pane_id: &str, option: &str) -> Option<String> {
        self.options
            .lock()
            .expect("options should lock")
            .get(&(pane_id.to_string(), option.to_string()))
            .cloned()
    }

    fn record_call(&self) {
        self.calls.fetch_add(1, Ordering::Relaxed);
    }
}

impl ReviewQueueStateReader for FakeReviewQueueTmux {
    fn get_pane_option(&self, pane_id: &str, option: &str) -> Option<String> {
        self.record_call();
        self.option(pane_id, option)
    }

    fn get_pane_option_for_socket(
        &self,
        _socket_path: Option<&str>,
        pane_id: &str,
        option: &str,
    ) -> Option<String> {
        self.record_call();
        self.option(pane_id, option)
    }

    fn is_pane_alive_for_socket(&self, _socket_path: Option<&str>, _pane_id: &str) -> Result<bool> {
        self.record_call();
        match self
            .pane_alive
            .lock()
            .expect("pane status should lock")
            .clone()
            .unwrap_or(Ok(false))
        {
            Ok(alive) => Ok(alive),
            Err(message) => Err(anyhow!(message)),
        }
    }
}

impl ReviewQueueTmux for FakeReviewQueueTmux {
    fn set_pane_option(&self, pane_id: &str, option: &str, value: &str) -> Result<()> {
        self.record_call();
        self.set_option_value(pane_id, option, value);
        Ok(())
    }

    fn run_tmux(&self, args: &[&str]) -> Result<()> {
        self.record_call();
        if args.get(2) == Some(&"-u")
            && let (Some(pane_id), Some(option)) = (args.get(4), args.get(5))
        {
            self.options
                .lock()
                .expect("options should lock")
                .remove(&(pane_id.to_string(), option.to_string()));
        }
        Ok(())
    }

    fn find_crit_panes_for_parent(&self, _parent: &str) -> Result<Vec<String>> {
        self.record_call();
        Ok(Vec::new())
    }

    fn find_editor_panes_for_parent(&self, parent: &str) -> Result<Vec<String>> {
        self.record_call();
        Ok(self
            .displayed
            .lock()
            .expect("displayed pane state should lock")
            .get(parent)
            .cloned()
            .into_iter()
            .collect())
    }

    fn editor_alive(&self, session: &str) -> Result<bool> {
        self.record_call();
        Ok(self
            .editor_sessions
            .lock()
            .expect("editor session status should lock")
            .contains(session))
    }

    fn close_crit_pane(&self, _pane_id: &str) -> Result<()> {
        self.record_call();
        Ok(())
    }

    fn kill_pane(&self, pane_id: &str) -> Result<()> {
        self.record_call();
        self.displayed
            .lock()
            .expect("displayed pane state should lock")
            .retain(|_, displayed| displayed != pane_id);
        Ok(())
    }

    fn focus_pane(&self, _pane_id: &str) -> Result<()> {
        self.record_call();
        Ok(())
    }

    fn open_editor_pane(&self, spec: tmux::EditorPaneSpec<'_>) -> Result<()> {
        self.record_call();
        self.set_displayed(
            spec.parent_pane_id,
            &format!("editor-{}", spec.shpool_session),
        );
        Ok(())
    }
}

pub(super) type AgentCardState = (
    Vec<(
        i64,
        Option<super::store::TodoResolution>,
        Option<super::store::WithdrawalReason>,
        Option<String>,
    )>,
    Vec<(
        i64,
        Option<super::store::ProposalResolution>,
        bool,
        Option<super::store::WithdrawalReason>,
        Option<String>,
    )>,
);

pub(super) fn agent_card_state(
    sessions_dir: &std::path::Path,
    session_id: &str,
) -> anyhow::Result<AgentCardState> {
    let todos = super::store::agent_todos_from(sessions_dir, session_id)?;
    let proposals = super::store::agent_proposals_from(sessions_dir, session_id)?;
    Ok((
        todos
            .into_iter()
            .map(|todo| {
                (
                    todo.seq,
                    todo.resolution,
                    todo.withdrawal_reason,
                    todo.comment,
                )
            })
            .collect(),
        proposals
            .into_iter()
            .map(|proposal| {
                (
                    proposal.seq,
                    proposal.resolution,
                    proposal.resolved_at.is_some(),
                    proposal.withdrawal_reason,
                    proposal.comment,
                )
            })
            .collect(),
    ))
}

pub(super) struct SessionEndCardFixture;

#[fixture]
pub(super) fn session_end_cards() -> SessionEndCardFixture {
    SessionEndCardFixture
}

impl SessionEndCardFixture {
    pub(super) fn add_to(&self, sessions_dir: &std::path::Path, session_id: &str) {
        let completed_todo = super::store::add_agent_todo_in(
            sessions_dir,
            session_id,
            "A finished task",
            None,
            false,
        )
        .expect("completed todo should be recorded");
        super::store::resolve_agent_todo_from(
            sessions_dir,
            session_id,
            completed_todo,
            super::store::TodoResolution::Completed,
            None,
        )
        .expect("todo should be completed");
        super::store::add_agent_todo_in(sessions_dir, session_id, "A pending task", None, false)
            .expect("pending todo should be recorded");

        let answered_proposal = super::store::add_agent_proposal_in(
            sessions_dir,
            session_id,
            "{\"title\":\"An answered choice\"}",
        )
        .expect("answered proposal should be recorded");
        super::store::write_agent_proposal_answer_at_from(
            sessions_dir,
            session_id,
            answered_proposal,
            "Selected an option.",
            Utc::now(),
        )
        .expect("proposal should be answered");
        super::store::add_agent_proposal_in(
            sessions_dir,
            session_id,
            "{\"title\":\"A pending choice\"}",
        )
        .expect("pending proposal should be recorded");
    }
}

#[fixture]
pub(super) fn deferred_stop_delegate() -> Session {
    let timestamp = Utc.with_ymd_and_hms(2026, 10, 1, 9, 0, 0).unwrap();
    Session {
        launch_id: None,
        archived_at: None,
        pr_context: None,
        created_pr_urls: Vec::new(),
        session_id: "fixture-delegate".to_string(),
        crit_urls: Vec::new(),
        crit_not_waiting_urls: Default::default(),
        web_uis: Vec::new(),
        pending_human_review_ids: Default::default(),
        cwd: PathBuf::from("/fixture/worktree"),
        transcript_path: None,
        tty: None,
        tmux_info: None,
        status: SessionStatus::Stopped,
        created_at: timestamp,
        updated_at: timestamp,
        last_prompted_at: None,
        last_message: None,
        current_tool: None,
        current_tool_name: None,
        label: None,
        work_type: None,
        work_type_pinned: false,
        vibe_enabled: false,
        launched_with_vibe: false,
        child_launch: super::types::ChildLaunchPermission::Deny,
        ancestor_session_ids: vec!["fixture-parent".to_string()],
        pending_bg_task_ids: BTreeSet::new(),
        pending_agent_task_ids: BTreeSet::new(),
        pending_permission_agent_ids: BTreeSet::new(),
        pending_permission_request_ids: Default::default(),
        read_at: None,
        sweep_signaled: false,
        stop_blocked_by_armyknife: false,
        agent_status: None,
        agent_status_clear_pending: false,
        engine: Engine::Codex,
        model: None,
        effort: None,
    }
}
