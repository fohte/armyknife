use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, ensure};
use rusqlite::Connection;

use super::super::{decode_session, read_revision};
use crate::commands::agent::types::Session;

const SESSION_REVISIONS_QUERY: &str = "SELECT sessions.rowid, sessions.session_id, sessions.rev
    FROM sessions
    WHERE NOT EXISTS (
        SELECT 1 FROM session_replacement
        WHERE session_replacement.session_id = sessions.session_id
    )";

const ALL_SESSION_ROWS_QUERY: &str = "SELECT sessions.session_id, sessions.data, sessions.rev
    FROM sessions
    WHERE NOT EXISTS (
        SELECT 1 FROM session_replacement
        WHERE session_replacement.session_id = sessions.session_id
    )
    ORDER BY sessions.rowid";

const CHANGED_SESSION_ROWS_QUERY: &str = "SELECT sessions.session_id, sessions.data, sessions.rev
    FROM sessions
    WHERE sessions.rev > ?1
      AND NOT EXISTS (
          SELECT 1 FROM session_replacement
          WHERE session_replacement.session_id = sessions.session_id
      )
    ORDER BY sessions.rev, sessions.session_id";

#[derive(Default)]
pub(super) struct SessionListCache {
    revision: Option<i64>,
    connection_generation: Option<u64>,
    session_ids: Vec<String>,
    entries: HashMap<String, CachedSession>,
}

#[derive(Clone)]
struct CachedSession {
    revision: i64,
    session: Option<Arc<Session>>,
}

impl SessionListCache {
    pub(super) fn list_all_sessions(
        &mut self,
        connection: &Connection,
        connection_generation: u64,
    ) -> Result<Vec<Arc<Session>>> {
        let transaction = connection.unchecked_transaction()?;
        let revision = read_revision(&transaction)?;

        if self.revision == Some(revision)
            && self.connection_generation == Some(connection_generation)
        {
            transaction.commit()?;
            return Ok(self.visible_sessions());
        }

        let current_revisions = session_revisions(&transaction)?;
        let full_reload = self.revision.is_none_or(|cached_revision| {
            self.connection_generation != Some(connection_generation)
                || revision < cached_revision
                || current_revisions
                    .iter()
                    .any(|(_, session_id, session_revision)| {
                        self.entries
                            .get(session_id)
                            .is_none_or(|entry| entry.revision != *session_revision)
                            && *session_revision <= cached_revision
                    })
        });

        let rows = if full_reload {
            all_session_rows(&transaction)?
        } else {
            let cached_revision = self.revision.unwrap_or_default();
            changed_session_rows(&transaction, cached_revision)?
        };

        let rows_by_id = rows
            .into_iter()
            .map(|(session_id, data, row_revision)| (session_id, (data, row_revision)))
            .collect::<HashMap<_, _>>();
        let mut next_entries = HashMap::with_capacity(current_revisions.len());
        let session_ids = current_revisions
            .iter()
            .map(|(_, session_id, _)| session_id.clone())
            .collect();

        for (_, session_id, row_revision) in current_revisions {
            let entry = if let Some((data, read_revision)) = rows_by_id.get(&session_id) {
                ensure!(
                    *read_revision == row_revision,
                    "session row revision changed inside a read transaction"
                );
                let session = decode_session(&session_id, data).map(Arc::new);
                CachedSession {
                    revision: row_revision,
                    session,
                }
            } else if let Some(entry) = self
                .entries
                .get(&session_id)
                .filter(|entry| entry.revision == row_revision)
            {
                entry.clone()
            } else {
                return Err(anyhow::anyhow!(
                    "session row data is missing for changed session {session_id}"
                ));
            };
            next_entries.insert(session_id, entry);
        }

        transaction.commit()?;
        self.revision = Some(revision);
        self.connection_generation = Some(connection_generation);
        self.session_ids = session_ids;
        self.entries = next_entries;
        Ok(self.visible_sessions())
    }

    fn visible_sessions(&self) -> Vec<Arc<Session>> {
        let mut sessions = self
            .session_ids
            .iter()
            .filter_map(|session_id| self.entries.get(session_id))
            .filter_map(|entry| entry.session.as_ref())
            .filter(|session| session.archived_at.is_none())
            .cloned()
            .collect::<Vec<_>>();
        crate::commands::agent::store::sort_shared_sessions(&mut sessions);
        sessions
    }
}

fn session_revisions(connection: &Connection) -> Result<Vec<(i64, String, i64)>> {
    let mut statement = connection.prepare(SESSION_REVISIONS_QUERY)?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    let mut revisions = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    revisions.sort_unstable_by_key(|(rowid, _, _)| *rowid);
    Ok(revisions)
}

fn all_session_rows(connection: &Connection) -> Result<Vec<(String, String, i64)>> {
    let mut statement = connection.prepare(ALL_SESSION_ROWS_QUERY)?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

fn changed_session_rows(
    connection: &Connection,
    cached_revision: i64,
) -> Result<Vec<(String, String, i64)>> {
    let mut statement = connection.prepare(CHANGED_SESSION_ROWS_QUERY)?;
    let rows = statement.query_map([cached_revision], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use rstest::{fixture, rstest};
    use rusqlite::Connection;

    use super::{CHANGED_SESSION_ROWS_QUERY, SESSION_REVISIONS_QUERY, session_access_plan};

    #[fixture]
    fn session_connection() -> Connection {
        let connection = Connection::open_in_memory().expect("in-memory database should open");
        connection
            .execute_batch(
                "CREATE TABLE sessions (
                    session_id TEXT PRIMARY KEY,
                    data TEXT NOT NULL,
                    rev INTEGER NOT NULL
                );
                CREATE TABLE session_replacement (
                    session_id TEXT PRIMARY KEY,
                    replaced_by_session_id TEXT NOT NULL
                );
                CREATE INDEX sessions_rev_session_id ON sessions (rev, session_id);",
            )
            .expect("session schema should be created");
        connection
    }

    #[rstest]
    fn session_revision_queries_use_the_revision_index_without_reading_session_data(
        session_connection: Connection,
    ) {
        for revision in 0..16 {
            session_connection
                .execute(
                    "INSERT INTO sessions (session_id, data, rev) VALUES (?1, ?2, ?3)",
                    (
                        format!("fixture-session-{revision}"),
                        "fixture session payload",
                        revision,
                    ),
                )
                .expect("fixture session should be inserted");
        }

        let actual = (
            session_access_plan(&session_connection, SESSION_REVISIONS_QUERY, None)
                .expect("session revision plan should be available"),
            session_access_plan(&session_connection, CHANGED_SESSION_ROWS_QUERY, Some(7))
                .expect("changed session plan should be available"),
        );

        assert_eq!(
            actual,
            (
                vec!["SCAN sessions USING COVERING INDEX sessions_rev_session_id".to_owned()],
                vec!["SEARCH sessions USING INDEX sessions_rev_session_id (rev>?)".to_owned()],
            ),
        );
    }

    fn session_access_plan(
        connection: &Connection,
        query: &str,
        cached_revision: Option<i64>,
    ) -> anyhow::Result<Vec<String>> {
        let mut statement = connection.prepare(&format!("EXPLAIN QUERY PLAN {query}"))?;
        let details = match cached_revision {
            Some(revision) => statement
                .query_map([revision], |row| row.get::<_, String>(3))?
                .collect::<rusqlite::Result<Vec<_>>>()?,
            None => statement
                .query_map([], |row| row.get::<_, String>(3))?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        };
        Ok(details
            .into_iter()
            .filter(|detail| {
                detail.starts_with("SCAN sessions") || detail.starts_with("SEARCH sessions")
            })
            .collect())
    }
}
