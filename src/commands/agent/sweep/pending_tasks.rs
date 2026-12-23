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

#[derive(Debug, PartialEq, Eq)]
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
    let expected_status = session.status;
    let mut updated_session = None;
    store::update_session_in(sessions_dir, &session.session_id, |current| {
        if current.status != expected_status
            || !matches!(
                current.status,
                SessionStatus::Stopped | SessionStatus::Paused
            )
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

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, Utc};
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::store;

    #[fixture]
    fn sessions_dir() -> TempDir {
        TempDir::new().expect("sessions directory")
    }

    #[derive(Debug, Clone, Copy)]
    enum ProcessState {
        Missing,
        StartedAfter,
        StartedBefore,
        StartTimeUnavailable,
    }

    #[rstest]
    #[case::process_missing(ProcessState::Missing, true)]
    #[case::process_started_after_pause(ProcessState::StartedAfter, true)]
    #[case::process_may_own_task(ProcessState::StartedBefore, false)]
    #[case::process_start_time_unknown(ProcessState::StartTimeUnavailable, false)]
    fn clears_only_stale_pending_ids_for_paused_sessions(
        sessions_dir: TempDir,
        #[case] process_state: ProcessState,
        #[case] should_clear: bool,
    ) {
        let updated_at = Utc::now() - TimeDelta::minutes(10);
        let mut session = crate::commands::agent::test_support::deferred_stop_delegate();
        session.status = SessionStatus::Paused;
        session.updated_at = updated_at;
        session
            .pending_bg_task_ids
            .insert("fixture-task".to_string());
        session
            .pending_agent_task_ids
            .insert("fixture-agent-task".to_string());
        store::save_session_to(sessions_dir.path(), &session).expect("save paused session");
        let process = match process_state {
            ProcessState::Missing => PendingTaskProcess::Missing,
            ProcessState::StartedAfter => {
                PendingTaskProcess::Running(Some(Utc::now() + TimeDelta::minutes(2)))
            }
            ProcessState::StartedBefore => {
                PendingTaskProcess::Running(Some(updated_at - TimeDelta::minutes(2)))
            }
            ProcessState::StartTimeUnavailable => PendingTaskProcess::Running(None),
        };

        let outcome = clear_if_stale(sessions_dir.path(), &mut session, process, false)
            .expect("clear stale task IDs");
        let stored = store::load_session_from(sessions_dir.path(), &session.session_id)
            .expect("load session")
            .expect("session should exist");

        assert_eq!(
            (
                outcome,
                stored.pending_bg_task_ids.is_empty(),
                stored.pending_agent_task_ids.is_empty(),
            ),
            (
                if should_clear {
                    ClearPendingTasksOutcome::Cleared
                } else {
                    ClearPendingTasksOutcome::Unchanged
                },
                should_clear,
                should_clear,
            ),
        );
    }
}
