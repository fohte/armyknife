use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use rusqlite::params_from_iter;

use super::{open_connection, open_usage_connection};
use crate::commands::agent::types::Session;
use crate::commands::agent::usage::model::{EngineQuota, SessionUsage};

mod connection_slot;
mod session_cache;
use connection_slot::ConnectionSlot;
use session_cache::SessionListCache;

pub(crate) type SessionListWithRevisions = (Vec<Arc<Session>>, HashMap<String, i64>);

#[derive(Clone)]
pub(crate) struct WatchWebReadStore {
    connection: ConnectionSlot,
    session_list_connection: ConnectionSlot,
    session_list_cache: Arc<Mutex<SessionListCache>>,
    usage_connection: ConnectionSlot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IncompleteAgentTodo {
    pub(crate) session_id: String,
    pub(crate) seq: i64,
    pub(crate) title: String,
    pub(crate) detail: Option<String>,
    pub(crate) folded: bool,
    pub(crate) added_folded: bool,
    pub(crate) created_at: DateTime<Utc>,
}

/// Session ID, seq, body, and creation time.
pub(crate) type UnansweredProposalRow = (String, i64, String, DateTime<Utc>);

fn created_at_column(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(&row.get::<_, String>(index)?)
        .map(|created_at| created_at.with_timezone(&Utc))
        .map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                index,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })
}

fn unanswered_proposal_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<UnansweredProposalRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        created_at_column(row, 3)?,
    ))
}

fn incomplete_agent_todo_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<IncompleteAgentTodo> {
    Ok(IncompleteAgentTodo {
        session_id: row.get(0)?,
        seq: row.get(1)?,
        title: row.get(2)?,
        detail: row.get(3)?,
        folded: row.get(4)?,
        added_folded: row.get(5)?,
        created_at: created_at_column(row, 6)?,
    })
}

fn agent_response_timestamps_from_rows(
    mut rows: rusqlite::Rows<'_>,
) -> Result<HashMap<String, DateTime<Utc>>> {
    let mut timestamps = HashMap::new();
    while let Some(row) = rows.next()? {
        let session_id: String = row.get(0)?;
        let timestamp_micros: i64 = row.get(1)?;
        let responded_at = DateTime::from_timestamp_micros(timestamp_micros)
            .ok_or_else(|| anyhow!("invalid agent response timestamp for session {session_id}"))?;
        timestamps.insert(session_id, responded_at);
    }
    Ok(timestamps)
}

impl WatchWebReadStore {
    pub(crate) fn open(sessions_dir: &Path) -> Self {
        Self {
            connection: ConnectionSlot::new(sessions_dir, open_connection),
            session_list_connection: ConnectionSlot::new(sessions_dir, open_connection),
            session_list_cache: Arc::default(),
            usage_connection: ConnectionSlot::new(sessions_dir, open_usage_connection),
        }
    }

    pub(crate) fn list_all_sessions(&self) -> Result<Vec<Arc<Session>>> {
        self.session_list_connection
            .with_generation(|connection, generation| {
                self.session_list_cache
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .list_all_sessions(connection, generation)
            })
    }

    pub(crate) fn list_all_sessions_with_revisions(&self) -> Result<SessionListWithRevisions> {
        self.session_list_connection
            .with_generation(|connection, generation| {
                let mut cache = self
                    .session_list_cache
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let sessions = cache.list_all_sessions(connection, generation)?;
                Ok((sessions, cache.revisions_by_session()))
            })
    }

    pub(crate) fn list_sessions_with_web_ui_registrations(&self) -> Result<Vec<Arc<Session>>> {
        Ok(self
            .list_all_sessions()?
            .into_iter()
            .filter(|session| session.is_living() && !session.web_uis.is_empty())
            .collect())
    }

    pub(crate) fn load_session(&self, session_id: &str) -> Result<Option<Session>> {
        self.connection.with(|connection| {
            super::validate_session_id(session_id)?;
            super::read_session_skipping_undecodable(connection, session_id)
        })
    }

    pub(crate) fn session_store_revision(&self) -> Result<i64> {
        self.connection.with(super::read_revision)
    }

    #[cfg(test)]
    pub(crate) fn session_revisions_by_session(&self) -> Result<HashMap<String, i64>> {
        self.connection.with(|connection| {
            let mut statement = connection.prepare("SELECT session_id, rev FROM sessions")?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<rusqlite::Result<HashMap<_, _>>>()
                .map_err(Into::into)
        })
    }

    #[cfg(test)]
    pub(crate) fn agent_response_timestamps(&self) -> Result<HashMap<String, DateTime<Utc>>> {
        self.connection.with(|connection| {
            let mut statement = connection
                .prepare("SELECT session_id, last_responded_at FROM agent_session_activity")?;
            agent_response_timestamps_from_rows(statement.query([])?)
        })
    }

    pub(crate) fn agent_response_timestamps_for_sessions(
        &self,
        session_ids: &[String],
    ) -> Result<HashMap<String, DateTime<Utc>>> {
        if session_ids.is_empty() {
            return Ok(HashMap::new());
        }
        self.connection.with(|connection| {
            let placeholders = (1..=session_ids.len())
                .map(|index| format!("?{index}"))
                .collect::<Vec<_>>()
                .join(", ");
            let query = format!(
                "SELECT session_id, last_responded_at FROM agent_session_activity
                 WHERE session_id IN ({placeholders})"
            );
            let mut statement = connection.prepare(&query)?;
            agent_response_timestamps_from_rows(
                statement.query(params_from_iter(session_ids.iter()))?,
            )
        })
    }

    pub(crate) fn pending_watch_web_restart_when_idle_session_ids(&self) -> Result<Vec<String>> {
        self.connection
            .with(super::web_state::pending_watch_web_restart_when_idle_session_ids_from_connection)
    }

    pub(crate) fn pending_held_prompt_session_ids(&self) -> Result<Vec<String>> {
        self.connection
            .with(super::held_prompts::pending_session_ids_from_connection)
    }

    pub(crate) fn watch_web_restart_when_idle(&self, session_id: &str) -> Result<bool> {
        self.connection.with(|connection| {
            super::web_state::watch_web_restart_when_idle_from_connection(connection, session_id)
        })
    }

    pub(crate) fn watch_web_session_start_generation(&self, session_id: &str) -> Result<i64> {
        self.connection.with(|connection| {
            super::validate_session_id(session_id)?;
            super::web_state::watch_web_session_start_generation_in_transaction(
                connection, session_id,
            )
        })
    }

    pub(crate) fn held_prompts_awaiting_turn(&self, session_id: &str) -> Result<bool> {
        self.connection.with(|connection| {
            super::held_prompts::awaiting_turn_from_connection(connection, session_id)
        })
    }

    pub(crate) fn watch_web_queued_prompts_for_delivery(
        &self,
        session_id: &str,
    ) -> Result<Vec<super::WatchWebQueuedPrompt>> {
        self.connection.with(|connection| {
            super::queued_prompts::query_queued_prompts(connection, session_id, false)
        })
    }

    #[cfg(test)]
    pub(crate) fn unanswered_agent_proposal_bodies(
        &self,
        session_ids: &[String],
    ) -> Result<Vec<(String, String)>> {
        Ok(self
            .unanswered_agent_proposals(session_ids)?
            .into_iter()
            .map(|(session_id, _seq, body, _created_at)| (session_id, body))
            .collect())
    }

    pub(crate) fn unanswered_agent_proposals(
        &self,
        session_ids: &[String],
    ) -> Result<Vec<UnansweredProposalRow>> {
        if session_ids.is_empty() {
            return Ok(Vec::new());
        }
        self.connection.with(|connection| {
            let placeholders = (1..=session_ids.len())
                .map(|index| format!("?{index}"))
                .collect::<Vec<_>>()
                .join(", ");
            let query = format!(
                "SELECT session_id, seq, body, created_at FROM agent_proposal
                 WHERE resolved_at IS NULL AND session_id IN ({placeholders})
                 ORDER BY session_id, seq"
            );
            let mut statement = connection.prepare(&query)?;
            let rows = statement.query_map(
                params_from_iter(session_ids.iter()),
                unanswered_proposal_row,
            )?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    pub(crate) fn all_unanswered_agent_proposals(&self) -> Result<Vec<UnansweredProposalRow>> {
        self.connection.with(|connection| {
            let mut statement = connection.prepare(
                "SELECT session_id, seq, body, created_at FROM agent_proposal
                 INDEXED BY agent_proposal_unresolved_session_id
                 WHERE resolved_at IS NULL
                 ORDER BY session_id, seq",
            )?;
            let rows = statement.query_map([], unanswered_proposal_row)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    #[cfg(test)]
    pub(crate) fn incomplete_agent_todo_titles(
        &self,
        session_ids: &[String],
    ) -> Result<Vec<(String, String, bool)>> {
        Ok(self
            .incomplete_agent_todos(session_ids)?
            .into_iter()
            .map(|todo| (todo.session_id, todo.title, todo.folded))
            .collect())
    }

    pub(crate) fn incomplete_agent_todos(
        &self,
        session_ids: &[String],
    ) -> Result<Vec<IncompleteAgentTodo>> {
        if session_ids.is_empty() {
            return Ok(Vec::new());
        }
        self.connection.with(|connection| {
            let placeholders = (1..=session_ids.len())
                .map(|index| format!("?{index}"))
                .collect::<Vec<_>>()
                .join(", ");
            let query = format!(
                "SELECT session_id, seq, title, detail, folded, added_folded, created_at
                 FROM agent_todo
                 WHERE completed_at IS NULL AND session_id IN ({placeholders})
                 ORDER BY session_id, seq"
            );
            let mut statement = connection.prepare(&query)?;
            let rows = statement.query_map(
                params_from_iter(session_ids.iter()),
                incomplete_agent_todo_row,
            )?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    pub(crate) fn all_incomplete_agent_todos(&self) -> Result<Vec<IncompleteAgentTodo>> {
        self.connection.with(|connection| {
            let mut statement = connection.prepare(
                "SELECT session_id, seq, title, detail, folded, added_folded, created_at
                 FROM agent_todo INDEXED BY agent_todo_incomplete_session_id
                 WHERE completed_at IS NULL
                 ORDER BY session_id, seq",
            )?;
            let rows = statement.query_map([], incomplete_agent_todo_row)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    pub(crate) fn closed_session_ids(&self) -> Result<HashSet<String>> {
        self.connection.with(|connection| {
            let mut statement = connection.prepare("SELECT session_id FROM agent_session_close")?;
            Ok(statement
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<HashSet<_>>>()?)
        })
    }

    pub(crate) fn watch_web_session_states(&self) -> Result<Vec<super::WatchWebSessionState>> {
        self.connection
            .with(super::web_state::watch_web_session_states_from_connection)
    }

    pub(crate) fn watch_web_until_done_waits(&self) -> Result<Vec<super::WatchWebUntilDoneWait>> {
        self.connection
            .with(super::until_done::watch_web_until_done_waits_from_connection)
    }

    pub(crate) fn watch_web_latest_until_done_results(
        &self,
        session_ids: &[String],
    ) -> Result<Vec<(String, super::WatchWebUntilDoneResult)>> {
        self.connection.with(|connection| {
            super::until_done::watch_web_until_done_results_with_latest_only_from_connection(
                connection,
                session_ids,
                true,
            )
        })
    }

    pub(crate) fn watch_web_until_done_needs_action(
        &self,
        session_ids: &[String],
    ) -> Result<Vec<String>> {
        self.connection.with(|connection| {
            super::until_done::watch_web_until_done_needs_action_from_connection(
                connection,
                session_ids,
            )
        })
    }

    /// Includes cancelled messages: the conversation hides what the transcript keeps of them.
    pub(crate) fn watch_web_queued_prompts(
        &self,
        session_id: &str,
    ) -> Result<Vec<super::WatchWebQueuedPrompt>> {
        self.connection.with(|connection| {
            super::queued_prompts::query_queued_prompts(connection, session_id, true)
        })
    }

    pub(crate) fn watch_web_peer_out_messages(
        &self,
        session_id: &str,
    ) -> Result<Vec<super::WatchWebPeerOutMessage>> {
        self.connection.with(|connection| {
            super::peer_out_messages::watch_web_peer_out_messages_from_connection(
                connection, session_id,
            )
        })
    }

    pub(crate) fn agent_proposals(&self, session_id: &str) -> Result<Vec<super::AgentProposal>> {
        self.connection.with(|connection| {
            super::proposals::agent_proposals_from_connection(connection, session_id)
        })
    }

    pub(crate) fn pending_agent_proposals_for_sessions(
        &self,
        session_ids: &[String],
    ) -> Result<Vec<super::AgentProposal>> {
        self.connection.with(|connection| {
            super::proposals::pending_agent_proposals_for_sessions_from_connection(
                connection,
                session_ids,
            )
        })
    }

    pub(crate) fn agent_todos(&self, session_id: &str) -> Result<Vec<super::AgentTodo>> {
        self.connection
            .with(|connection| super::todos::agent_todos_from_connection(connection, session_id))
    }

    pub(crate) fn pending_agent_todos_for_sessions(
        &self,
        session_ids: &[String],
    ) -> Result<Vec<super::AgentTodo>> {
        self.connection.with(|connection| {
            super::todos::pending_agent_todos_for_sessions_from_connection(connection, session_ids)
        })
    }

    pub(crate) fn settled_permission_requests(
        &self,
        session_id: &str,
    ) -> Result<Vec<super::SettledPermissionRequest>> {
        self.connection.with(|connection| {
            super::permission_requests::settled_permission_requests_from_connection(
                connection, session_id,
            )
        })
    }

    pub(crate) fn permission_request_data(
        &self,
        session_id: &str,
        request_id: &str,
    ) -> Result<Option<super::PermissionRequestData>> {
        self.connection.with(|connection| {
            super::permission_requests::permission_request_data_from_connection(
                connection, session_id, request_id,
            )
        })
    }

    pub(crate) fn permission_denied_operations(
        &self,
        session_id: &str,
    ) -> Result<Vec<super::PermissionDeniedOperation>> {
        self.connection.with(|connection| {
            super::permission_denied::permission_denied_operations_from_connection(
                connection, session_id,
            )
        })
    }

    pub(crate) fn agent_files(&self, session_id: &str) -> Result<Vec<super::AgentFile>> {
        self.connection.with(|connection| {
            super::agent_files::agent_files_from_connection(connection, session_id)
        })
    }

    pub(crate) fn watch_web_user_marker(&self, session_id: &str) -> Result<Option<String>> {
        self.connection.with(|connection| {
            super::web_state::watch_web_user_marker_from_connection(connection, session_id)
        })
    }

    pub(crate) fn usage_snapshots(&self) -> Result<Vec<SessionUsage>> {
        self.usage_connection.with(|connection| {
            let mut statement =
                connection.prepare("SELECT data FROM agent_session_usage ORDER BY session_id")?;
            let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
            rows.map(|row| serde_json::from_str(&row?).context("deserializing session usage"))
                .collect()
        })
    }

    pub(crate) fn engine_quotas(&self) -> Result<Vec<EngineQuota>> {
        self.usage_connection.with(|connection| {
            let mut statement =
                connection.prepare("SELECT data FROM agent_engine_quota ORDER BY engine")?;
            let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
            rows.map(|row| serde_json::from_str(&row?).context("deserializing engine quota"))
                .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use chrono::DateTime;
    use rstest::{fixture, rstest};
    use serde_json::json;
    use tempfile::TempDir;

    use super::WatchWebReadStore;
    use super::session_cache::SessionListCache;
    use crate::commands::agent::store::database;
    use crate::commands::agent::store::database::TodoResolution;
    use crate::commands::agent::store::database::{
        add_agent_proposal, add_agent_todo, resolve_agent_todo_at, write_agent_proposal_answer_at,
    };
    use crate::commands::agent::store::{record_usage_from, save_session_to};
    use crate::commands::agent::types::{Engine, Session};
    use crate::commands::agent::usage::model::{
        EngineQuota, RateLimitWindow, RateLimits, SessionUsage,
    };

    #[fixture]
    fn sessions_dir() -> TempDir {
        tempfile::tempdir().expect("temporary sessions directory should exist")
    }

    #[rstest]
    fn reads_committed_usage_from_the_same_long_lived_connection(sessions_dir: TempDir) {
        let reader = WatchWebReadStore::open(sessions_dir.path());
        let before_write = (
            reader
                .usage_snapshots()
                .expect("session usage should be empty before a write"),
            reader
                .engine_quotas()
                .expect("engine quotas should be empty before a write"),
        );
        let rate_limits = RateLimits {
            five_hour: Some(RateLimitWindow {
                used_percentage: 42.5,
                resets_at: Some(1_800_000_000),
                window_seconds: 18_000,
            }),
            seven_day: None,
        };
        let observed_at =
            DateTime::from_timestamp(1_800_000_000, 0).expect("fixture timestamp should be valid");
        let usage = SessionUsage {
            session_id: "fixture-session-cedar".to_owned(),
            engine: Engine::Claude,
            model: Some("fixture-model-amber".to_owned()),
            effort: None,
            context: None,
            rate_limits: rate_limits.clone(),
            version: None,
            observed_at,
        };
        let quota = EngineQuota {
            engine: Engine::Claude,
            rate_limits,
            observed_at,
        };
        record_usage_from(sessions_dir.path(), &usage).expect("usage should be recorded");
        let after_write = (
            reader
                .usage_snapshots()
                .expect("committed usage should be visible through the persistent reader"),
            reader
                .engine_quotas()
                .expect("committed engine quota should be visible through the persistent reader"),
        );

        assert_eq!(
            (before_write, after_write),
            ((Vec::new(), Vec::new()), (vec![usage], vec![quota])),
        );
    }

    #[test]
    fn retries_open_after_the_sessions_directory_becomes_available() {
        let temp_dir = tempfile::tempdir().expect("temporary directory should be created");
        let sessions_dir = temp_dir.path().join("sessions");
        std::fs::write(&sessions_dir, "fixture file").expect("fixture file should be written");
        let reader = WatchWebReadStore::open(&sessions_dir);
        let initial_open_failed = reader.list_all_sessions().is_err();
        std::fs::remove_file(&sessions_dir).expect("fixture file should be removed");
        let actual = reader
            .list_all_sessions()
            .expect("reader should retry open");

        assert_eq!(
            (
                initial_open_failed,
                serde_json::to_value(
                    actual
                        .iter()
                        .map(|session| session.as_ref())
                        .collect::<Vec<_>>(),
                )
                .expect("sessions should serialize"),
            ),
            (true, json!([])),
        );
    }

    fn session(
        session_id: &str,
        status: &str,
        created_at: &str,
        with_web_ui: bool,
        archived_at: Option<&str>,
    ) -> Session {
        let mut value = json!({
            "session_id": session_id,
            "cwd": "/tmp/fixture-worktree",
            "transcript_path": null,
            "tmux_info": null,
            "status": status,
            "created_at": created_at,
            "updated_at": created_at,
            "last_message": null,
            "web_uis": if with_web_ui {
                json!([{
                    "name": "fixture-preview",
                    "url": "https://preview.example.test"
                }])
            } else {
                json!([])
            },
        });
        if let Some(archived_at) = archived_at {
            value["archived_at"] = json!(archived_at);
        }
        serde_json::from_value(value).expect("fixture session should deserialize")
    }

    fn save(sessions_dir: &Path, session: &Session) {
        save_session_to(sessions_dir, session).expect("fixture session should save");
    }

    #[rstest]
    fn list_rows_and_revisions_share_the_session_cache(sessions_dir: TempDir) {
        for session_id in ["fixture-session-maple", "fixture-session-cedar"] {
            save(
                sessions_dir.path(),
                &session(session_id, "stopped", "2026-01-03T00:00:00Z", false, None),
            );
        }
        let reader = WatchWebReadStore::open(sessions_dir.path());
        let (sessions, cached_revisions) = reader
            .list_all_sessions_with_revisions()
            .expect("session rows and cached revisions should load");
        let independently_read_revisions = reader
            .session_revisions_by_session()
            .expect("stored session revisions should load");
        let mut session_ids = sessions
            .iter()
            .map(|session| session.session_id.clone())
            .collect::<Vec<_>>();
        session_ids.sort();

        assert_eq!(
            (session_ids, cached_revisions),
            (
                vec![
                    "fixture-session-cedar".to_string(),
                    "fixture-session-maple".to_string(),
                ],
                independently_read_revisions,
            ),
        );
    }

    #[rstest]
    fn reads_all_unresolved_cards_across_session_ids(sessions_dir: TempDir) {
        for session_id in ["fixture-session-maple", "fixture-session-cedar"] {
            save(
                sessions_dir.path(),
                &session(session_id, "stopped", "2026-01-03T00:00:00Z", false, None),
            );
        }
        let maple_proposal = add_agent_proposal(
            sessions_dir.path(),
            "fixture-session-maple",
            "{\"title\":\"Maple proposal\"}",
        )
        .expect("proposal should be saved");
        let cedar_proposal = add_agent_proposal(
            sessions_dir.path(),
            "fixture-session-cedar",
            "{\"title\":\"Cedar proposal\"}",
        )
        .expect("proposal should be saved");
        let resolved_proposal = add_agent_proposal(
            sessions_dir.path(),
            "fixture-session-cedar",
            "{\"title\":\"Resolved proposal\"}",
        )
        .expect("proposal should be saved");
        write_agent_proposal_answer_at(
            sessions_dir.path(),
            "fixture-session-cedar",
            resolved_proposal,
            "resolved",
            chrono::DateTime::from_timestamp(1_800_000_000, 0)
                .expect("fixture timestamp should be valid"),
        )
        .expect("proposal should resolve");

        let maple_todo = add_agent_todo(
            sessions_dir.path(),
            "fixture-session-maple",
            "Maple todo",
            None,
            false,
        )
        .expect("todo should be saved");
        let cedar_todo = add_agent_todo(
            sessions_dir.path(),
            "fixture-session-cedar",
            "Cedar todo",
            None,
            true,
        )
        .expect("todo should be saved");
        let completed_todo = add_agent_todo(
            sessions_dir.path(),
            "fixture-session-cedar",
            "Completed todo",
            None,
            false,
        )
        .expect("todo should be saved");
        resolve_agent_todo_at(
            sessions_dir.path(),
            "fixture-session-cedar",
            completed_todo,
            TodoResolution::Completed,
            None,
            chrono::DateTime::from_timestamp(1_800_000_000, 0)
                .expect("fixture timestamp should be valid"),
        )
        .expect("todo should complete");

        let reader = WatchWebReadStore::open(sessions_dir.path());
        let proposals = reader
            .all_unanswered_agent_proposals()
            .expect("unanswered proposals should load")
            .into_iter()
            .map(|(session_id, seq, body, _created_at)| (session_id, seq, body))
            .collect::<Vec<_>>();
        let todos = reader
            .all_incomplete_agent_todos()
            .expect("incomplete todos should load")
            .into_iter()
            .map(|todo| {
                (
                    todo.session_id,
                    todo.seq,
                    todo.title,
                    todo.detail,
                    todo.folded,
                    todo.added_folded,
                )
            })
            .collect::<Vec<_>>();

        assert_eq!(
            (proposals, todos),
            (
                vec![
                    (
                        "fixture-session-cedar".to_owned(),
                        cedar_proposal,
                        "{\"title\":\"Cedar proposal\"}".to_owned(),
                    ),
                    (
                        "fixture-session-maple".to_owned(),
                        maple_proposal,
                        "{\"title\":\"Maple proposal\"}".to_owned(),
                    )
                ],
                vec![
                    (
                        "fixture-session-cedar".to_owned(),
                        cedar_todo,
                        "Cedar todo".to_owned(),
                        None,
                        true,
                        true,
                    ),
                    (
                        "fixture-session-maple".to_owned(),
                        maple_todo,
                        "Maple todo".to_owned(),
                        None,
                        false,
                        false,
                    ),
                ],
            ),
        );
    }

    fn owned_sessions(reader: &WatchWebReadStore) -> Vec<Session> {
        reader
            .list_all_sessions()
            .expect("cached sessions should load")
            .iter()
            .map(|session| session.as_ref().clone())
            .collect()
    }

    fn assert_cache_matches_uncached(reader: &WatchWebReadStore, sessions_dir: &Path) {
        assert_eq!(
            owned_sessions(reader),
            crate::commands::agent::store::list_all_sessions_from(sessions_dir)
                .expect("uncached sessions should load"),
        );
    }

    #[rstest]
    fn preserves_rowid_order_when_sessions_have_identical_sort_keys(sessions_dir: TempDir) {
        let sessions_dir_path = sessions_dir.path().join("sessions");
        let sessions = [
            session(
                "fixture-session-maple",
                "stopped",
                "2026-01-03T00:00:00Z",
                false,
                None,
            ),
            session(
                "fixture-session-cedar",
                "stopped",
                "2026-01-03T00:00:00Z",
                false,
                None,
            ),
            session(
                "fixture-session-river",
                "stopped",
                "2026-01-03T00:00:00Z",
                false,
                None,
            ),
        ];
        for candidate in &sessions {
            save(&sessions_dir_path, candidate);
        }
        // The revision index orders rows differently here, so this catches a missing rowid sort.
        let mut updated_first = sessions[0].clone();
        updated_first.last_message = Some("fixture updated message".to_owned());
        save(&sessions_dir_path, &updated_first);
        let reader = WatchWebReadStore::open(&sessions_dir_path);

        let actual = owned_sessions(&reader)
            .into_iter()
            .map(|candidate| candidate.session_id)
            .collect::<Vec<_>>();

        assert_eq!(
            actual,
            vec![
                "fixture-session-maple".to_owned(),
                "fixture-session-cedar".to_owned(),
                "fixture-session-river".to_owned(),
            ],
        );
    }

    #[rstest]
    fn returns_only_unreplaced_living_sessions_with_web_ui_registrations(sessions_dir: TempDir) {
        let sessions_dir_path = sessions_dir.path().join("sessions");
        let registered = session(
            "fixture-session-maple",
            "stopped",
            "2026-01-03T00:00:00Z",
            true,
            None,
        );
        let ended = session(
            "fixture-session-river",
            "ended",
            "2026-01-06T00:00:00Z",
            true,
            None,
        );
        let without_web_ui = session(
            "fixture-session-amber",
            "stopped",
            "2026-01-05T00:00:00Z",
            false,
            None,
        );
        let archived = session(
            "fixture-session-cedar",
            "stopped",
            "2026-01-04T00:00:00Z",
            true,
            Some("2026-01-04T00:00:00Z"),
        );
        let replaced = session(
            "fixture-session-lagoon",
            "stopped",
            "2026-01-07T00:00:00Z",
            true,
            None,
        );
        let replacement = session(
            "fixture-session-orchid",
            "stopped",
            "2026-01-02T00:00:00Z",
            true,
            None,
        );
        for candidate in [
            &registered,
            &ended,
            &without_web_ui,
            &archived,
            &replaced,
            &replacement,
        ] {
            save(&sessions_dir_path, candidate);
        }
        database::open_connection(&sessions_dir_path)
            .expect("session database should open")
            .execute(
                "INSERT INTO session_replacement (session_id, replaced_by_session_id)
                 VALUES (?1, ?2)",
                [&replaced.session_id, &replacement.session_id],
            )
            .expect("replacement relation should save");

        let actual = WatchWebReadStore::open(&sessions_dir_path)
            .list_sessions_with_web_ui_registrations()
            .expect("eligible sessions should load");
        let expected = vec![registered, replacement];

        assert_eq!(
            serde_json::to_value(
                actual
                    .iter()
                    .map(|session| session.as_ref())
                    .collect::<Vec<_>>(),
            )
            .expect("actual sessions should serialize"),
            serde_json::to_value(expected).expect("expected sessions should serialize"),
        );
    }

    #[derive(Clone, Copy, Debug)]
    enum CacheMutation {
        Added,
        Updated,
        Deleted,
        Replaced,
        RevisionOnly,
        RevisionRolledBack,
        Undecodable,
    }

    #[rstest]
    #[case::added(CacheMutation::Added)]
    #[case::updated(CacheMutation::Updated)]
    #[case::deleted(CacheMutation::Deleted)]
    #[case::replaced(CacheMutation::Replaced)]
    #[case::revision_only(CacheMutation::RevisionOnly)]
    #[case::revision_rolled_back(CacheMutation::RevisionRolledBack)]
    #[case::undecodable(CacheMutation::Undecodable)]
    fn cached_listing_matches_uncached_after_each_store_change(
        sessions_dir: TempDir,
        #[case] mutation: CacheMutation,
    ) {
        let sessions_dir_path = sessions_dir.path().join("sessions");
        let ended = session(
            "fixture-session-maple",
            "ended",
            "2026-01-03T00:00:00Z",
            false,
            None,
        );
        let stopped = session(
            "fixture-session-cedar",
            "stopped",
            "2026-01-03T00:00:00Z",
            false,
            None,
        );
        save(&sessions_dir_path, &ended);
        save(&sessions_dir_path, &stopped);
        let reader = WatchWebReadStore::open(&sessions_dir_path);
        let _initial = owned_sessions(&reader);
        let initial_revision = database::session_store_revision(&sessions_dir_path)
            .expect("initial revision should be readable");

        match mutation {
            CacheMutation::Added => {
                let added = session(
                    "fixture-session-river",
                    "stopped",
                    "2026-01-05T00:00:00Z",
                    false,
                    None,
                );
                save(&sessions_dir_path, &added);
            }
            CacheMutation::Updated => {
                let mut updated = stopped.clone();
                updated.last_message = Some("new fixture message".to_owned());
                save(&sessions_dir_path, &updated);
            }
            CacheMutation::Deleted => {
                assert!(
                    database::delete_session(&sessions_dir_path, &ended.session_id)
                        .expect("session should be deleted")
                );
            }
            CacheMutation::Replaced => {
                let forked = session(
                    "fixture-session-orchid",
                    "stopped",
                    "2026-01-06T00:00:00Z",
                    false,
                    None,
                );
                database::save_rewind_sessions(&sessions_dir_path, &ended, &forked)
                    .expect("replacement sessions should save");
            }
            CacheMutation::RevisionOnly => {
                database::touch_session(&sessions_dir_path, &ended.session_id)
                    .expect("session revision should advance");
            }
            CacheMutation::RevisionRolledBack => {
                let mut updated = stopped.clone();
                updated.last_message = Some("updated before rollback".to_owned());
                save(&sessions_dir_path, &updated);
                let _ = owned_sessions(&reader);
                updated.last_message = Some("updated after rollback".to_owned());
                let data = database::serialize_session(&updated)
                    .expect("updated session should serialize");
                let mut connection = database::open_connection(&sessions_dir_path)
                    .expect("session database should open");
                let transaction = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .expect("session change transaction should begin");
                transaction
                    .execute(
                        "UPDATE sessions SET data = ?1 WHERE session_id = ?2",
                        rusqlite::params![data, stopped.session_id],
                    )
                    .expect("session data should change without a row revision");
                transaction
                    .execute(
                        "UPDATE session_store_meta SET value = ?1 WHERE key = 'revision'",
                        [initial_revision],
                    )
                    .expect("session store revision should roll back");
                transaction
                    .commit()
                    .expect("session change transaction should commit");
            }
            CacheMutation::Undecodable => {
                let mut connection = database::open_connection(&sessions_dir_path)
                    .expect("session database should open");
                let next_revision = database::session_store_revision(&sessions_dir_path)
                    .expect("current revision should be readable")
                    + 1;
                let transaction = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .expect("session change transaction should begin");
                transaction
                    .execute(
                        "UPDATE session_store_meta SET value = ?1 WHERE key = 'revision'",
                        [next_revision],
                    )
                    .expect("session store revision should advance");
                transaction
                    .execute(
                        "UPDATE sessions SET data = ?1, rev = ?2 WHERE session_id = ?3",
                        rusqlite::params!["not-json", next_revision, ended.session_id],
                    )
                    .expect("session data should become undecodable");
                transaction
                    .commit()
                    .expect("session change transaction should commit");
            }
        }

        assert_cache_matches_uncached(&reader, &sessions_dir_path);
    }

    #[rstest]
    fn keeps_unchanged_ended_session_without_reading_its_data(sessions_dir: TempDir) {
        let sessions_dir_path = sessions_dir.path().join("sessions");
        let ended = session(
            "fixture-session-maple",
            "ended",
            "2026-01-03T00:00:00Z",
            false,
            None,
        );
        let mut stopped = session(
            "fixture-session-cedar",
            "stopped",
            "2026-01-04T00:00:00Z",
            false,
            None,
        );
        save(&sessions_dir_path, &ended);
        save(&sessions_dir_path, &stopped);
        let reader = WatchWebReadStore::open(&sessions_dir_path);
        let cloned_reader = reader.clone();
        let before = reader
            .list_all_sessions()
            .expect("initial sessions should load");
        let clone_before = cloned_reader
            .list_all_sessions()
            .expect("cloned reader should share cached sessions");
        let unchanged_before = before
            .iter()
            .find(|session| session.session_id == ended.session_id)
            .expect("ended session should be in the initial list");

        // Corrupted without bumping `rev`, so any reload of this row fails the whole listing.
        database::open_connection(&sessions_dir_path)
            .expect("session database should open")
            .execute(
                "UPDATE sessions SET data = X'00' WHERE session_id = ?1",
                [ended.session_id.as_str()],
            )
            .expect("unchanged session data should become undecodable");
        stopped.last_message = Some("changed fixture message".to_owned());
        save(&sessions_dir_path, &stopped);

        let after = cloned_reader
            .list_all_sessions()
            .expect("changed sessions should load");
        let unchanged_after = after
            .iter()
            .find(|session| session.session_id == ended.session_id)
            .expect("unchanged ended session should stay cached");
        let changed_after = after
            .iter()
            .find(|session| session.session_id == stopped.session_id)
            .expect("changed session should be present");

        assert_eq!(
            (
                Arc::ptr_eq(unchanged_before, unchanged_after),
                Arc::ptr_eq(
                    before
                        .iter()
                        .find(|session| session.session_id == ended.session_id)
                        .expect("session should be in the initial list"),
                    clone_before
                        .iter()
                        .find(|session| session.session_id == ended.session_id)
                        .expect("session should be in the cloned reader list"),
                ),
                Arc::ptr_eq(
                    before
                        .iter()
                        .find(|session| session.session_id == stopped.session_id)
                        .expect("session should be in the initial list"),
                    changed_after,
                ),
                changed_after.last_message.clone(),
            ),
            (
                true,
                true,
                false,
                Some("changed fixture message".to_owned())
            ),
        );
    }

    #[rstest]
    fn reloads_cached_sessions_when_the_connection_generation_changes(sessions_dir: TempDir) {
        let sessions_dir_path = sessions_dir.path().join("sessions");
        let initial = session(
            "fixture-session-maple",
            "stopped",
            "2026-01-03T00:00:00Z",
            false,
            None,
        );
        save(&sessions_dir_path, &initial);
        let connection =
            database::open_connection(&sessions_dir_path).expect("session database should open");
        let mut cache = SessionListCache::default();
        let _ = cache
            .list_all_sessions(&connection, 1)
            .expect("initial sessions should load");

        let mut updated = initial.clone();
        updated.last_message = Some("updated fixture message".to_owned());
        let data = database::serialize_session(&updated).expect("updated session should serialize");
        database::open_connection(&sessions_dir_path)
            .expect("session database should open")
            .execute(
                "UPDATE sessions SET data = ?1 WHERE session_id = ?2",
                rusqlite::params![data, initial.session_id],
            )
            .expect("session data should change without a revision update");

        let actual = cache
            .list_all_sessions(&connection, 2)
            .expect("reopened connection should reload sessions")
            .into_iter()
            .map(|session| session.as_ref().clone())
            .collect::<Vec<_>>();

        assert_eq!(actual, vec![updated]);
    }

    #[rstest]
    fn reloads_an_undecodable_session_after_the_connection_generation_changes(
        sessions_dir: TempDir,
    ) {
        let sessions_dir_path = sessions_dir.path().join("sessions");
        let initial = session(
            "fixture-session-maple",
            "stopped",
            "2026-01-03T00:00:00Z",
            false,
            None,
        );
        save(&sessions_dir_path, &initial);
        let connection =
            database::open_connection(&sessions_dir_path).expect("session database should open");
        connection
            .execute(
                "UPDATE sessions SET data = ?1 WHERE session_id = ?2",
                rusqlite::params!["not-json", initial.session_id],
            )
            .expect("session data should become undecodable without a revision update");
        let mut cache = SessionListCache::default();
        let initially_visible = cache
            .list_all_sessions(&connection, 1)
            .expect("undecodable session should be excluded");

        let data = database::serialize_session(&initial).expect("session should serialize");
        connection
            .execute(
                "UPDATE sessions SET data = ?1 WHERE session_id = ?2",
                rusqlite::params![data, initial.session_id],
            )
            .expect("session data should be repaired without a revision update");

        let actual = cache
            .list_all_sessions(&connection, 2)
            .expect("connection generation change should reload all sessions")
            .into_iter()
            .map(|session| session.as_ref().clone())
            .collect::<Vec<_>>();

        assert_eq!(
            (initially_visible, actual),
            (Vec::<Arc<Session>>::new(), vec![initial]),
        );
    }
}
