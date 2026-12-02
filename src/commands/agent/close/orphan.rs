use std::time::Duration;

use chrono::Utc;

use super::super::types::{Engine, Session, SessionStatus};
use super::CloseRuntime;

pub(super) fn is_orphaned_codex_session<R: CloseRuntime>(
    session: &Session,
    timeout: Duration,
    runtime: &R,
) -> bool {
    if session.engine != Engine::Codex
        || session.status != SessionStatus::Running
        || !Utc::now()
            .signed_duration_since(session.updated_at)
            .to_std()
            .is_ok_and(|elapsed| elapsed >= timeout)
    {
        return false;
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
