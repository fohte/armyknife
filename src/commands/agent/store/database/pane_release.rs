//! Which sessions keep the shells of their panes.

use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;

use super::open_connection;

/// The sessions that have been `Paused` since before panes started to be
/// released. Triggers drop one once it leaves `Paused` or is deleted.
pub(crate) fn pane_release_exemptions(sessions_dir: &Path) -> Result<HashSet<String>> {
    if !sessions_dir.exists() {
        return Ok(HashSet::new());
    }
    let connection = open_connection(sessions_dir)?;
    let mut statement =
        connection.prepare("SELECT session_id FROM agent_pane_release_exemption")?;
    let ids = statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<HashSet<String>>>()?;
    Ok(ids)
}
