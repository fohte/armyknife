//! IDs of the GitHub Event Streams subscriptions the sweep daemon holds, kept
//! so that a later daemon can delete those left behind.

use std::path::Path;

use anyhow::Result;
use rusqlite::params;

use super::open_connection;

const KEY_PREFIX: &str = "event-subscription:";

pub(crate) fn record_event_subscription(
    sessions_dir: &Path,
    subscription_id: &str,
    pr_url: &str,
) -> Result<()> {
    open_connection(sessions_dir)?.execute(
        "INSERT OR REPLACE INTO session_store_meta (key, value) VALUES (?1, ?2)",
        params![format!("{KEY_PREFIX}{subscription_id}"), pr_url],
    )?;
    Ok(())
}

pub(crate) fn event_subscription_ids(sessions_dir: &Path) -> Result<Vec<String>> {
    let connection = open_connection(sessions_dir)?;
    let mut statement = connection.prepare(
        "SELECT substr(key, length(?1) + 1) FROM session_store_meta
         WHERE substr(key, 1, length(?1)) = ?1
         ORDER BY key",
    )?;
    let ids = statement
        .query_map([KEY_PREFIX], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(ids)
}

pub(crate) fn forget_event_subscription(sessions_dir: &Path, subscription_id: &str) -> Result<()> {
    open_connection(sessions_dir)?.execute(
        "DELETE FROM session_store_meta WHERE key = ?1",
        [format!("{KEY_PREFIX}{subscription_id}")],
    )?;
    Ok(())
}
