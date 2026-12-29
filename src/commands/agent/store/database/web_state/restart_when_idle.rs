use std::path::Path;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};

use super::super::{open_connection, validate_session_id};

pub(crate) fn pending_watch_web_restart_when_idle_session_ids(
    sessions_dir: &Path,
) -> Result<Vec<String>> {
    if !sessions_dir.exists() {
        return Ok(Vec::new());
    }
    let connection = open_connection(sessions_dir)?;
    pending_watch_web_restart_when_idle_session_ids_from_connection(&connection)
}

pub(in crate::commands::agent::store::database) fn pending_watch_web_restart_when_idle_session_ids_from_connection(
    connection: &Connection,
) -> Result<Vec<String>> {
    let mut statement = connection
        .prepare("SELECT session_id FROM watch_web_session_state WHERE restart_when_idle = 1")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

pub(crate) fn watch_web_restart_when_idle(sessions_dir: &Path, session_id: &str) -> Result<bool> {
    validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(false);
    }
    let connection = open_connection(sessions_dir)?;
    watch_web_restart_when_idle_from_connection(&connection, session_id)
}

pub(in crate::commands::agent::store::database) fn watch_web_restart_when_idle_from_connection(
    connection: &Connection,
    session_id: &str,
) -> Result<bool> {
    validate_session_id(session_id)?;
    connection
        .query_row(
            "SELECT restart_when_idle FROM watch_web_session_state WHERE session_id = ?1",
            [session_id],
            |row| row.get(0),
        )
        .optional()
        .map(|pending| pending.unwrap_or(false))
        .map_err(Into::into)
}

pub(crate) fn set_watch_web_restart_when_idle(
    sessions_dir: &Path,
    session_id: &str,
    pending: bool,
) -> Result<bool> {
    super::update_session_state(sessions_dir, session_id, |transaction| {
        transaction.execute(
            "INSERT INTO watch_web_session_state (session_id, restart_when_idle)
             VALUES (?1, ?2)
             ON CONFLICT(session_id) DO UPDATE SET restart_when_idle = excluded.restart_when_idle",
            rusqlite::params![session_id, pending],
        )?;
        Ok(())
    })
}

/// Also drops the latest-model update of a session whose restart is still reserved.
pub(crate) fn cancel_watch_web_restart_when_idle(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<bool> {
    super::update_session_state(sessions_dir, session_id, |transaction| {
        transaction.execute(
            "UPDATE watch_web_session_state
             SET latest_model_update =
                     CASE WHEN restart_when_idle THEN NULL ELSE latest_model_update END,
                 restart_when_idle = 0
             WHERE session_id = ?1",
            [session_id],
        )?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{session, temp_dir};
    use super::*;
    use crate::commands::agent::store::database::{save_session, session_store_revision};
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    #[fixture]
    fn saved_session_dir(
        temp_dir: TempDir,
        session: crate::commands::agent::types::Session,
    ) -> TempDir {
        save_session(temp_dir.path(), &session).expect("session should save");
        temp_dir
    }

    #[rstest]
    fn restart_when_idle_state_is_persisted_and_cleared(
        saved_session_dir: TempDir,
        session: crate::commands::agent::types::Session,
    ) {
        let before_revision =
            session_store_revision(saved_session_dir.path()).expect("revision should load");
        let first =
            set_watch_web_restart_when_idle(saved_session_dir.path(), &session.session_id, true)
                .expect("restart request should persist");
        let pending_sessions =
            pending_watch_web_restart_when_idle_session_ids(saved_session_dir.path())
                .expect("pending restart sessions should load");
        let pending_after_restart =
            watch_web_restart_when_idle(saved_session_dir.path(), &session.session_id)
                .expect("restart request should load");
        let cleared =
            set_watch_web_restart_when_idle(saved_session_dir.path(), &session.session_id, false)
                .expect("restart request should clear");
        let pending_sessions_after_clear =
            pending_watch_web_restart_when_idle_session_ids(saved_session_dir.path())
                .expect("cleared pending restart sessions should load");
        let pending_after_clear =
            watch_web_restart_when_idle(saved_session_dir.path(), &session.session_id)
                .expect("cleared restart request should load");

        assert_eq!(
            (
                first,
                pending_sessions,
                pending_after_restart,
                cleared,
                pending_sessions_after_clear,
                pending_after_clear,
                session_store_revision(saved_session_dir.path()).expect("revision should load"),
            ),
            (
                true,
                vec![session.session_id.clone()],
                true,
                true,
                Vec::new(),
                false,
                before_revision + 2,
            ),
        );
    }
}
