use std::time::Duration;

use anyhow::Result;

use super::super::types::{Engine, Session, SessionStatus};
use super::{CloseRuntime, DraftInspection, SessionClosePlan, safety};

pub(super) fn has_pending_bg_run(session_id: &str) -> Result<bool> {
    let tasks_root = super::super::bg_tasks::tasks_dir()?;
    super::super::bg_tasks::has_pending_in(&tasks_root, session_id)
}

pub(super) fn probe_codex_thread(thread_id: &str) -> Result<bool> {
    let mut client = super::super::codex_steer::Client::connect()?;
    Ok(matches!(
        client.latest_turn_status_or_orphaned(thread_id)?,
        super::super::codex_steer::LatestTurnStatusRead::Orphaned
    ))
}

pub(super) fn prepare_session_without_tmux_info<'a, R: CloseRuntime>(
    session: &'a Session,
    force: bool,
    stop_and_close: bool,
    runtime: &R,
) -> Result<Option<SessionClosePlan<'a>>> {
    let unknown_draft_timeout = runtime.unknown_draft_timeout();
    let orphaned_codex_session = !force
        && !stop_and_close
        && is_orphaned_codex_session(session, unknown_draft_timeout, runtime);
    if orphaned_codex_session {
        safety::ensure_session_is_idle(session, SessionStatus::Ended)?;
        return Ok(Some(SessionClosePlan {
            tmux_info: None,
            agent_pid: None,
            should_end_codex_session: false,
            draft_inspection: safety::check_unknown_draft_state(session, unknown_draft_timeout)?,
        }));
    }

    let draft_inspection = if !force && !stop_and_close && session.status != SessionStatus::Paused {
        safety::validate_session_without_tmux_info(session, unknown_draft_timeout)?
    } else {
        DraftInspection::NotChecked
    };
    Ok(Some(SessionClosePlan {
        tmux_info: None,
        agent_pid: None,
        should_end_codex_session: false,
        draft_inspection,
    }))
}

pub(super) fn is_orphaned_codex_session<R: CloseRuntime>(
    session: &Session,
    timeout: Duration,
    runtime: &R,
) -> bool {
    // A newly launched Codex session can lack its rollout until the app-server creates it.
    if session.engine != Engine::Codex
        || session.status != SessionStatus::Running
        || !super::super::auto_pause::has_timeout_elapsed(
            session.updated_at,
            chrono::Utc::now(),
            timeout,
        )
    {
        return false;
    }

    match runtime.has_pending_bg_run(&session.session_id) {
        Ok(false) => {}
        Ok(true) => return false,
        Err(error) => {
            tracing::warn!(
                event = "agent.close.bg_run_registry_read_failed",
                session = %session.session_id,
                error = %error,
            );
            return false;
        }
    }

    match runtime.is_orphaned_codex_session(&session.session_id) {
        Ok(orphaned) => orphaned,
        Err(error) => {
            tracing::warn!(
                event = "agent.close.codex_orphan_check_failed",
                session = %session.session_id,
                error = %error,
            );
            false
        }
    }
}
