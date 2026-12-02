use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::Result;
use chrono::{DateTime, Utc};

use super::database::{self, WatchWebSessionState};
use crate::commands::agent::types::Session;
use crate::commands::agent::usage::model::{EngineQuota, SessionUsage};

#[derive(Clone)]
pub(crate) struct WatchWebReadStore(database::WatchWebReadConnection);

impl WatchWebReadStore {
    pub(crate) fn open(sessions_dir: &Path) -> Result<Self> {
        Ok(Self(database::WatchWebReadConnection::open(sessions_dir)?))
    }

    pub(crate) fn list_all_sessions(&self) -> Result<Vec<Session>> {
        Ok(sort_and_filter_all_sessions(
            self.0.all_unreplaced_sessions()?,
        ))
    }

    pub(crate) fn list_sessions_with_web_ui_registrations(&self) -> Result<Vec<Session>> {
        let mut sessions = self.0.sessions_with_web_ui_registrations()?;
        super::sort_sessions(&mut sessions);
        Ok(sessions)
    }

    pub(crate) fn load_session(&self, session_id: &str) -> Result<Option<Session>> {
        self.0.load_session(session_id)
    }

    pub(crate) fn session_store_revision(&self) -> Result<i64> {
        self.0.session_store_revision()
    }

    pub(crate) fn session_revisions_by_session(&self) -> Result<HashMap<String, i64>> {
        self.0.session_revisions_by_session()
    }

    pub(crate) fn agent_response_timestamps(&self) -> Result<HashMap<String, DateTime<Utc>>> {
        self.0.agent_response_timestamps()
    }

    pub(crate) fn unanswered_agent_proposal_bodies(
        &self,
        session_ids: &[String],
    ) -> Result<Vec<(String, String)>> {
        self.0.unanswered_agent_proposal_bodies(session_ids)
    }

    pub(crate) fn incomplete_agent_todo_titles(
        &self,
        session_ids: &[String],
    ) -> Result<Vec<(String, String, bool)>> {
        self.0.incomplete_agent_todo_titles(session_ids)
    }

    pub(crate) fn closed_session_ids(&self) -> Result<HashSet<String>> {
        self.0.closed_session_ids()
    }

    pub(crate) fn watch_web_session_states(&self) -> Result<Vec<WatchWebSessionState>> {
        self.0.watch_web_session_states()
    }

    pub(crate) fn usage_snapshots(&self) -> Result<Vec<SessionUsage>> {
        self.0.usage_snapshots()
    }

    pub(crate) fn engine_quotas(&self) -> Result<Vec<EngineQuota>> {
        self.0.engine_quotas()
    }
}

pub(super) fn sort_and_filter_all_sessions(mut sessions: Vec<Session>) -> Vec<Session> {
    sessions.retain(|session| session.archived_at.is_none());
    super::sort_sessions(&mut sessions);
    sessions
}
