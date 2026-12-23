//! `latest_model_update` is NULL (not asked for), `requested`, or `resumed`
//! (passed to a resume that has not finished a turn yet).

use std::path::Path;

use anyhow::Result;
use rusqlite::OptionalExtension;

use super::super::{SessionLock, open_connection, validate_session_id};

pub(crate) fn request_latest_model_update(sessions_dir: &Path, session_id: &str) -> Result<bool> {
    super::update_session_state(sessions_dir, session_id, |transaction| {
        transaction.execute(
            "INSERT INTO watch_web_session_state (session_id, latest_model_update)
             VALUES (?1, 'requested')
             ON CONFLICT(session_id) DO UPDATE SET latest_model_update = 'requested'",
            [session_id],
        )?;
        Ok(())
    })
}

pub(crate) fn has_latest_model_update(sessions_dir: &Path, session_id: &str) -> Result<bool> {
    validate_session_id(session_id)?;
    let found = open_connection(sessions_dir)?
        .query_row(
            "SELECT 1 FROM watch_web_session_state
             WHERE session_id = ?1 AND latest_model_update IS NOT NULL",
            [session_id],
            |_| Ok(()),
        )
        .optional()?;
    Ok(found.is_some())
}

pub(crate) fn mark_latest_model_update_resumed(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<()> {
    validate_session_id(session_id)?;
    open_connection(sessions_dir)?.execute(
        "UPDATE watch_web_session_state SET latest_model_update = 'resumed'
         WHERE session_id = ?1 AND latest_model_update IS NOT NULL",
        [session_id],
    )?;
    Ok(())
}

impl SessionLock {
    /// Keeps a `requested` update: the finished turn started before any resume applied it.
    pub(crate) fn complete_latest_model_update(&self) -> Result<()> {
        self.ensure_transaction()?;
        self.connection.execute(
            "UPDATE watch_web_session_state SET latest_model_update = NULL
             WHERE session_id = ?1 AND latest_model_update = 'resumed'",
            [&self.session_id],
        )?;
        Ok(())
    }
}
