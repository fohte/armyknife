use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
#[cfg(test)]
use tempfile::TempDir;

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, params_from_iter};

use super::{decode_session, open_connection, read_revision, read_session_skipping_undecodable};
use crate::commands::agent::types::Session;
use crate::commands::agent::usage::model::{EngineQuota, SessionUsage};

#[derive(Clone)]
pub(crate) struct WatchWebReadConnection {
    connection: Arc<Mutex<Connection>>,
    #[cfg(test)]
    _sessions_dir: Option<Arc<TempDir>>,
}

impl WatchWebReadConnection {
    pub(crate) fn open(sessions_dir: &Path) -> Result<Self> {
        Ok(Self {
            connection: Arc::new(Mutex::new(open_connection(sessions_dir)?)),
            #[cfg(test)]
            _sessions_dir: None,
        })
    }

    #[cfg(test)]
    pub(crate) fn open_temporary() -> Result<Self> {
        let sessions_dir = Arc::new(tempfile::tempdir()?);
        let mut connection = Self::open(sessions_dir.path())?;
        connection._sessions_dir = Some(sessions_dir);
        Ok(connection)
    }

    pub(crate) fn all_unreplaced_sessions(&self) -> Result<Vec<Session>> {
        let connection = self.lock()?;
        let mut statement = connection.prepare(
            "SELECT sessions.session_id, sessions.data
             FROM sessions
             WHERE NOT EXISTS (
                 SELECT 1 FROM session_replacement
                 WHERE session_replacement.session_id = sessions.session_id
             )",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut sessions = Vec::new();
        for row in rows {
            let (session_id, data) = row?;
            if let Some(session) = decode_session(&session_id, &data) {
                sessions.push(session);
            }
        }
        Ok(sessions)
    }

    pub(crate) fn load_session(&self, session_id: &str) -> Result<Option<Session>> {
        let connection = self.lock()?;
        super::validate_session_id(session_id)?;
        read_session_skipping_undecodable(&connection, session_id)
    }

    pub(crate) fn session_store_revision(&self) -> Result<i64> {
        let connection = self.lock()?;
        read_revision(&connection)
    }

    pub(crate) fn session_revisions_by_session(&self) -> Result<HashMap<String, i64>> {
        let connection = self.lock()?;
        let mut statement = connection.prepare("SELECT session_id, rev FROM sessions")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<rusqlite::Result<HashMap<_, _>>>()
            .map_err(Into::into)
    }

    pub(crate) fn agent_response_timestamps(&self) -> Result<HashMap<String, DateTime<Utc>>> {
        let connection = self.lock()?;
        let mut statement = connection
            .prepare("SELECT session_id, last_responded_at FROM agent_session_activity")?;
        let mut rows = statement.query([])?;
        let mut timestamps = HashMap::new();
        while let Some(row) = rows.next()? {
            let session_id: String = row.get(0)?;
            let timestamp_micros: i64 = row.get(1)?;
            let responded_at =
                DateTime::from_timestamp_micros(timestamp_micros).ok_or_else(|| {
                    anyhow!("invalid agent response timestamp for session {session_id}")
                })?;
            timestamps.insert(session_id, responded_at);
        }
        Ok(timestamps)
    }

    pub(crate) fn unanswered_agent_proposal_bodies(
        &self,
        session_ids: &[String],
    ) -> Result<Vec<(String, String)>> {
        if session_ids.is_empty() {
            return Ok(Vec::new());
        }
        let connection = self.lock()?;
        let placeholders = (1..=session_ids.len())
            .map(|index| format!("?{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let query = format!(
            "SELECT session_id, body FROM agent_proposal
             WHERE resolved_at IS NULL AND session_id IN ({placeholders})
             ORDER BY session_id, seq"
        );
        let mut statement = connection.prepare(&query)?;
        let rows = statement.query_map(params_from_iter(session_ids.iter()), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub(crate) fn incomplete_agent_todo_titles(
        &self,
        session_ids: &[String],
    ) -> Result<Vec<(String, String, bool)>> {
        if session_ids.is_empty() {
            return Ok(Vec::new());
        }
        let connection = self.lock()?;
        let placeholders = (1..=session_ids.len())
            .map(|index| format!("?{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let query = format!(
            "SELECT session_id, title, folded FROM agent_todo
             WHERE completed_at IS NULL AND session_id IN ({placeholders})
             ORDER BY session_id, seq"
        );
        let mut statement = connection.prepare(&query)?;
        let rows = statement.query_map(params_from_iter(session_ids.iter()), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub(crate) fn closed_session_ids(&self) -> Result<HashSet<String>> {
        let connection = self.lock()?;
        let mut statement = connection.prepare("SELECT session_id FROM agent_session_close")?;
        Ok(statement
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<HashSet<_>>>()?)
    }

    pub(crate) fn watch_web_session_states(&self) -> Result<Vec<super::WatchWebSessionState>> {
        let connection = self.lock()?;
        let mut statement = connection.prepare(
            "SELECT session_id, later_until, activity_snapshot, until_activity, is_today, is_compacting,
                    primary_task_id, blocker_later_disabled, until_done_task_id, until_done_targets
             FROM watch_web_session_state",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, bool>(4)?,
                row.get::<_, Option<bool>>(5)?.unwrap_or(false),
                row.get::<_, Option<String>>(6)?,
                row.get::<_, bool>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, Option<String>>(9)?,
            ))
        })?;
        rows.map(|row| {
            let (
                session_id,
                later_until,
                activity_snapshot,
                until_activity,
                is_today,
                is_compacting,
                primary_task_id,
                blocker_later_disabled,
                until_done_task_id,
                until_done_targets,
            ) = row?;
            Ok(super::WatchWebSessionState {
                session_id,
                later_until: parse_timestamp(later_until)?,
                activity_snapshot: parse_timestamp(activity_snapshot)?,
                until_activity,
                blocker_later_disabled,
                until_done_task_id,
                until_done_targets: until_done_targets
                    .map(|targets| serde_json::from_str(&targets))
                    .transpose()?,
                is_today,
                is_compacting,
                primary_task_id,
            })
        })
        .collect()
    }

    pub(crate) fn usage_snapshots(&self) -> Result<Vec<SessionUsage>> {
        let connection = self.lock()?;
        let mut statement =
            connection.prepare("SELECT data FROM agent_session_usage ORDER BY session_id")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|row| serde_json::from_str(&row?).context("deserializing session usage"))
            .collect()
    }

    pub(crate) fn engine_quotas(&self) -> Result<Vec<EngineQuota>> {
        let connection = self.lock()?;
        let mut statement =
            connection.prepare("SELECT data FROM agent_engine_quota ORDER BY engine")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|row| serde_json::from_str(&row?).context("deserializing engine quota"))
            .collect()
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>> {
        self.connection
            .lock()
            .map_err(|_| anyhow!("watch-web database connection lock was poisoned"))
    }
}

fn parse_timestamp(value: Option<String>) -> Result<Option<DateTime<Utc>>> {
    value
        .map(|value| DateTime::parse_from_rfc3339(&value).map(|value| value.with_timezone(&Utc)))
        .transpose()
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use crate::commands::agent::store::record_usage_from;
    use crate::commands::agent::types::Engine;

    #[fixture]
    fn sessions_dir() -> TempDir {
        tempfile::tempdir().expect("temporary sessions directory should exist")
    }

    #[rstest]
    fn reads_committed_usage_from_the_same_long_lived_connection(sessions_dir: TempDir) {
        let reader = WatchWebReadConnection::open(sessions_dir.path())
            .expect("watch-web reader should open");
        let usage = SessionUsage {
            session_id: "fixture-session-cedar".to_owned(),
            engine: Engine::Claude,
            model: Some("fixture-model-amber".to_owned()),
            effort: None,
            context: None,
            rate_limits: Default::default(),
            version: None,
            observed_at: DateTime::from_timestamp(1_800_000_000, 0)
                .expect("fixture timestamp should be valid"),
        };
        record_usage_from(sessions_dir.path(), &usage).expect("usage should be recorded");

        assert_eq!(
            (
                reader
                    .usage_snapshots()
                    .expect("committed usage should be visible through the persistent reader"),
                reader
                    .engine_quotas()
                    .expect("engine quotas should be visible through the persistent reader"),
            ),
            (vec![usage], Vec::new()),
        );
    }
}
