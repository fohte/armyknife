use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, ensure};
use rusqlite::Connection;

use super::super::{decode_session, read_revision};
use crate::commands::agent::types::Session;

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
                    .any(|(session_id, session_revision)| {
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
            .map(|(session_id, _)| session_id.clone())
            .collect();

        for (session_id, row_revision) in current_revisions {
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

    pub(super) fn revisions_by_session(&self) -> HashMap<String, i64> {
        self.session_ids
            .iter()
            .filter_map(|session_id| {
                self.entries
                    .get(session_id)
                    .map(|entry| (session_id.clone(), entry.revision))
            })
            .collect()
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

fn session_revisions(connection: &Connection) -> Result<Vec<(String, i64)>> {
    let mut statement = connection.prepare(
        "SELECT sessions.session_id, sessions.rev
         FROM sessions
         WHERE NOT EXISTS (
             SELECT 1 FROM session_replacement
             WHERE session_replacement.session_id = sessions.session_id
         )
         ORDER BY sessions.rowid",
    )?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

fn all_session_rows(connection: &Connection) -> Result<Vec<(String, String, i64)>> {
    let mut statement = connection.prepare(
        "SELECT sessions.session_id, sessions.data, sessions.rev
         FROM sessions
         WHERE NOT EXISTS (
             SELECT 1 FROM session_replacement
             WHERE session_replacement.session_id = sessions.session_id
         )
         ORDER BY sessions.rowid",
    )?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

fn changed_session_rows(
    connection: &Connection,
    cached_revision: i64,
) -> Result<Vec<(String, String, i64)>> {
    let mut statement = connection.prepare(
        "SELECT sessions.session_id, sessions.data, sessions.rev
         FROM sessions
         WHERE sessions.rev > ?1
           AND NOT EXISTS (
               SELECT 1 FROM session_replacement
               WHERE session_replacement.session_id = sessions.session_id
           )
         ORDER BY sessions.rev, sessions.session_id",
    )?;
    let rows = statement.query_map([cached_revision], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}
