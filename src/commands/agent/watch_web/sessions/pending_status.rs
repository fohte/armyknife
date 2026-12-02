use std::collections::{HashMap, HashSet};

use crate::commands::agent::session_status;
use crate::commands::agent::types::Session;

pub(super) fn load_session_lists(
    pending_session_ids: &HashSet<String>,
    watcher_available: bool,
    load_active_sessions: impl FnOnce() -> anyhow::Result<Vec<Session>>,
    load_all_sessions: impl FnOnce() -> anyhow::Result<Vec<Session>>,
    load_sessions_with_registry_status: impl FnOnce() -> anyhow::Result<Vec<Session>>,
) -> anyhow::Result<(Vec<Session>, Vec<Session>)> {
    if watcher_available {
        let sessions = load_active_sessions()?;
        let all_sessions = load_all_sessions()?;
        Ok(sessions_with_pending_status(
            sessions,
            all_sessions,
            pending_session_ids,
        ))
    } else {
        let sessions = load_sessions_with_registry_status()?;
        let all_sessions = load_all_sessions()?;
        Ok(sessions_with_registry_status(sessions, all_sessions))
    }
}

fn sessions_with_pending_status(
    mut sessions: Vec<Session>,
    mut all_sessions: Vec<Session>,
    pending_session_ids: &HashSet<String>,
) -> (Vec<Session>, Vec<Session>) {
    for session in &mut sessions {
        session_status::include_pending_status_from_ids(session, pending_session_ids);
    }
    let sessions_by_id = sessions
        .iter()
        .map(|session| (session.session_id.as_str(), session))
        .collect::<HashMap<_, _>>();
    for session in &mut all_sessions {
        if let Some(active_session) = sessions_by_id.get(session.session_id.as_str()) {
            *session = (*active_session).clone();
        } else {
            session_status::include_pending_status_from_ids(session, pending_session_ids);
        }
    }
    (sessions, all_sessions)
}

fn sessions_with_registry_status(
    sessions: Vec<Session>,
    mut all_sessions: Vec<Session>,
) -> (Vec<Session>, Vec<Session>) {
    let sessions_by_id = sessions
        .iter()
        .map(|session| (session.session_id.as_str(), session))
        .collect::<HashMap<_, _>>();
    for session in &mut all_sessions {
        if let Some(active_session) = sessions_by_id.get(session.session_id.as_str()) {
            *session = (*active_session).clone();
        } else {
            session_status::include_pending_status(session);
        }
    }
    (sessions, all_sessions)
}
