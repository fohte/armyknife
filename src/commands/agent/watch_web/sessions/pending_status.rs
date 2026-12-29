use std::collections::HashMap;
use std::sync::Arc;

use crate::commands::agent::bg_tasks;
use crate::commands::agent::session_status;
use crate::commands::agent::types::{BG_RUN_PENDING_TASK_MARKER, Session};

/// Returns the registry task counts of the sessions that have pending markers.
pub(super) fn include_pending_status_for_snapshot(
    sessions: &mut [Arc<Session>],
    tasks_root: &std::path::Path,
) -> HashMap<String, usize> {
    let session_ids = sessions
        .iter()
        .map(|session| session.session_id.as_str())
        .collect::<Vec<_>>();
    match bg_tasks::pending_marker_sessions_in(tasks_root, &session_ids) {
        Ok(pending_sessions) => sessions
            .iter_mut()
            .filter(|session| pending_sessions.contains(&session.session_id))
            .map(|session| include_pending_status_for_session(session, tasks_root))
            .collect(),
        Err(error) => {
            tracing::warn!(
                event = "agent.watch_web.pending_marker_scan_failed",
                error = %error,
                "failed to scan pending task markers; falling back to per-session checks"
            );
            sessions
                .iter_mut()
                .map(|session| include_pending_status_for_session(session, tasks_root))
                .collect()
        }
    }
}

fn include_pending_status_for_session(
    session: &mut Arc<Session>,
    tasks_root: &std::path::Path,
) -> (String, usize) {
    let session_id = session.session_id.clone();
    let count = match session_status::pending_task_count_in(&session_id, tasks_root) {
        Ok(count) => count,
        Err(error) => {
            session_status::warn_pending_status_registry_error(&session_id, &error);
            1
        }
    };
    if count > 0
        && !session
            .pending_bg_task_ids
            .contains(BG_RUN_PENDING_TASK_MARKER)
    {
        session_status::mark_pending_status(Arc::make_mut(session));
    }
    (session_id, count)
}
