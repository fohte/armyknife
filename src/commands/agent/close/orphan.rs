use std::time::Duration;

use super::super::types::{Engine, Session, SessionStatus};
use super::CloseRuntime;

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
