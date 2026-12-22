use std::path::Path;

use anyhow::Result;
use chrono::{DateTime, Utc};

use super::super::types::{Session, SessionStatus};
use super::store;

// Leave room for wall-clock corrections shortly after process startup.
const PROCESS_START_TIME_GRACE_SECONDS: i64 = 60;

pub(super) enum PendingTaskProcess {
    Missing,
    Running(Option<DateTime<Utc>>),
}

pub(super) enum ClearPendingTasksOutcome {
    Unchanged,
    Cleared,
    SessionChanged,
}

pub(super) fn clear_if_stale(
    sessions_dir: &Path,
    session: &mut Session,
    process: PendingTaskProcess,
    dry_run: bool,
) -> Result<ClearPendingTasksOutcome> {
    let stale = match process {
        PendingTaskProcess::Missing => true,
        PendingTaskProcess::Running(Some(started_at)) => {
            started_at
                > session.updated_at + chrono::TimeDelta::seconds(PROCESS_START_TIME_GRACE_SECONDS)
        }
        PendingTaskProcess::Running(None) => false,
    };
    if !stale {
        return Ok(ClearPendingTasksOutcome::Unchanged);
    }

    tracing::info!(
        event = "agent.sweep.stale_pending_tasks_cleared",
        session = %session.session_id,
        pending_bg_tasks = session.pending_bg_task_ids.len(),
        pending_agent_tasks = session.pending_agent_task_ids.len(),
    );
    if dry_run {
        session.pending_bg_task_ids.clear();
        session.pending_agent_task_ids.clear();
        return Ok(ClearPendingTasksOutcome::Cleared);
    }

    let expected_updated_at = session.updated_at;
    let expected_pending_bg_task_ids = session.pending_bg_task_ids.clone();
    let expected_pending_agent_task_ids = session.pending_agent_task_ids.clone();
    let mut updated_session = None;
    store::update_session_in(sessions_dir, &session.session_id, |current| {
        if current.status != SessionStatus::Stopped
            || current.updated_at != expected_updated_at
            || current.pending_bg_task_ids != expected_pending_bg_task_ids
            || current.pending_agent_task_ids != expected_pending_agent_task_ids
        {
            return false;
        }
        current.pending_bg_task_ids.clear();
        current.pending_agent_task_ids.clear();
        updated_session = Some(current.clone());
        true
    })?;
    let Some(updated_session) = updated_session else {
        return Ok(ClearPendingTasksOutcome::SessionChanged);
    };
    *session = updated_session;
    Ok(ClearPendingTasksOutcome::Cleared)
}
