use std::collections::BTreeSet;
use std::path::PathBuf;

use chrono::{TimeZone, Utc};
use rstest::fixture;

use super::store;
use super::types::{AgentStatus, AgentWait, Engine, Session, SessionStatus, WaitTarget};
use crate::infra::tmux::{CommandFailedError, TmuxError};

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

pub(super) fn save_paused_parent_and_delegated_child(
    sessions_dir: &std::path::Path,
    child_session_id: &str,
) -> anyhow::Result<()> {
    save_child_with_parent_state(
        sessions_dir,
        child_session_id,
        super::types::ChildLaunchPermission::Deny,
        &["parent-session"],
        Some("paused"),
    )
}

pub(super) fn save_child_with_parent_state(
    sessions_dir: &std::path::Path,
    child_session_id: &str,
    child_launch: super::types::ChildLaunchPermission,
    ancestors: &[&str],
    parent_status: Option<&str>,
) -> anyhow::Result<()> {
    if let Some(status) = parent_status {
        let parent = serde_json::from_value(serde_json::json!({
            "session_id": "parent-session",
            "cwd": "/tmp/fixture-parent",
            "status": status,
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
        }))?;
        super::store::save_session_to(sessions_dir, &parent)?;
    }
    let child = serde_json::from_value(serde_json::json!({
        "session_id": child_session_id,
        "cwd": "/tmp/fixture-worktree",
        "status": "running",
        "created_at": "2026-01-01T00:00:00Z",
        "updated_at": "2026-01-01T00:00:00Z",
        "child_launch": child_launch,
        "ancestor_session_ids": ancestors,
    }))?;
    super::store::save_session_to(sessions_dir, &child)?;
    Ok(())
}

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

/// Card state of a session seeded by [`SessionEndCardFixture`].
pub(super) fn expected_session_end_card_state(withdrawn: bool) -> AgentCardState {
    let todo_resolution = withdrawn.then_some(super::store::TodoResolution::Withdrawn);
    let proposal_resolution = withdrawn.then_some(super::store::ProposalResolution::Withdrawn);
    let withdrawal_reason = withdrawn.then_some(super::store::WithdrawalReason::SessionEnded);
    let comment = withdrawn.then(|| "Withdrawn because the session ended.".to_string());
    (
        vec![
            (1, Some(super::store::TodoResolution::Completed), None, None),
            (2, todo_resolution, withdrawal_reason, comment.clone()),
        ],
        vec![
            (1, None, true, None, None),
            (
                2,
                proposal_resolution,
                withdrawn,
                withdrawal_reason,
                comment,
            ),
        ],
    )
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

/// The error of a tmux command that found no server on its socket.
pub(super) fn stopped_server_error() -> TmuxError {
    TmuxError::CommandFailed(CommandFailedError {
        command: "tmux".to_string(),
        args: vec!["list-panes".to_string()],
        message: "command exited with non-zero status".to_string(),
        stderr: Some("no server running on /fixture/tmux.sock".to_string()),
    })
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
        status_after_permission: None,
        pending_permission_request_ids: Default::default(),
        read_at: None,
        sweep_signaled: false,
        stop_blocked_by_armyknife: false,
        prompt_id: None,
        agent_status: None,
        agent_status_clear_pending: false,
        engine: Engine::Codex,
        model: None,
        effort: None,
        persistent_skill: None,
    }
}

/// A judge that notifies for any stopped delegate after `minutes` of quiet.
pub(super) fn notify_after(
    minutes: i64,
) -> impl FnMut(&store::PendingDeferredStop) -> store::DeferredStopVerdict {
    move |record| store::DeferredStopVerdict {
        due: record.last_activity + chrono::TimeDelta::minutes(minutes),
        outcome: if record.delegate.is_some() {
            store::DeferredStopOutcome::Notify
        } else {
            store::DeferredStopOutcome::Discard
        },
    }
}

/// A status with a registered wait when `notified` is given, without one otherwise.
pub(super) fn wait_status(kind: &str, notified: Option<bool>) -> AgentStatus {
    AgentStatus {
        kind: kind.to_string(),
        note: "A fictional note.".to_string(),
        set_at: None,
        wait: notified.map(|notified| AgentWait {
            targets: vec![WaitTarget::TqTask { number: 1 }],
            observed: Vec::new(),
            notified,
        }),
    }
}
