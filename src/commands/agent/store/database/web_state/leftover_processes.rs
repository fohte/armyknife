//! The processes that a paused session started and that still run.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use rusqlite::params;

use super::super::open_connection;
use super::update_session_state;
use crate::infra::process::SessionProcess;

/// Sessions with no such process are left out.
pub(crate) fn watch_web_leftover_processes(
    sessions_dir: &Path,
) -> Result<HashMap<String, Vec<SessionProcess>>> {
    if !sessions_dir.exists() {
        return Ok(HashMap::new());
    }
    let connection = open_connection(sessions_dir)?;
    let mut statement = connection.prepare(
        "SELECT session_id, leftover_processes FROM watch_web_session_state
         WHERE leftover_processes IS NOT NULL",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    rows.map(|row| {
        let (session_id, processes) = row?;
        Ok((session_id, serde_json::from_str(&processes)?))
    })
    .collect()
}

/// Bumps the session's revision, so call it only with a changed list.
pub(crate) fn set_watch_web_leftover_processes(
    sessions_dir: &Path,
    session_id: &str,
    processes: &[SessionProcess],
) -> Result<bool> {
    let processes = (!processes.is_empty())
        .then(|| serde_json::to_string(processes))
        .transpose()?;
    update_session_state(sessions_dir, session_id, |transaction| {
        transaction.execute(
            "INSERT INTO watch_web_session_state (session_id, leftover_processes)
             VALUES (?1, ?2)
             ON CONFLICT(session_id) DO UPDATE SET leftover_processes = excluded.leftover_processes",
            params![session_id, processes],
        )?;
        Ok(())
    })
}
