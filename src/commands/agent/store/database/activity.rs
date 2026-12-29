use super::validate_session_id;
use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, params};

pub(crate) fn record_agent_response_at(
    connection: &Connection,
    session_id: &str,
    responded_at: DateTime<Utc>,
) -> Result<()> {
    validate_session_id(session_id)?;
    connection.execute(
        "INSERT INTO agent_session_activity (session_id, last_responded_at)
         VALUES (?1, ?2)
         ON CONFLICT(session_id) DO UPDATE SET
             last_responded_at = MAX(last_responded_at, excluded.last_responded_at)",
        params![session_id, responded_at.timestamp_micros()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use anyhow::Result;
    use chrono::{TimeZone, Utc};
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::record_agent_response_at;
    use crate::commands::agent::store::WatchWebReadStore;
    use crate::commands::agent::store::database::open_connection;

    #[fixture]
    fn sessions_dir() -> TempDir {
        TempDir::new().expect("temporary sessions directory should be created")
    }

    #[rstest]
    fn response_timestamp_keeps_the_latest_recorded_agent_response(
        sessions_dir: TempDir,
    ) -> Result<()> {
        let older = Utc.timestamp_opt(900, 0).single().expect("valid timestamp");
        let latest = Utc.timestamp_opt(950, 0).single().expect("valid timestamp");
        let newer_prompt = Utc.timestamp_opt(925, 0).single().expect("valid timestamp");
        let connection = open_connection(sessions_dir.path())?;
        record_agent_response_at(&connection, "fixture-session-maple", latest)?;
        record_agent_response_at(&connection, "fixture-session-maple", older)?;
        record_agent_response_at(&connection, "fixture-session-pine", newer_prompt)?;

        assert_eq!(
            WatchWebReadStore::open(sessions_dir.path()).agent_response_timestamps()?,
            HashMap::from([
                ("fixture-session-maple".to_string(), latest),
                ("fixture-session-pine".to_string(), newer_prompt),
            ]),
        );
        Ok(())
    }

    #[rstest]
    fn response_timestamps_are_limited_to_requested_sessions(sessions_dir: TempDir) -> Result<()> {
        let first = Utc.timestamp_opt(900, 0).single().expect("valid timestamp");
        let second = Utc.timestamp_opt(950, 0).single().expect("valid timestamp");
        let connection = open_connection(sessions_dir.path())?;
        record_agent_response_at(&connection, "fixture-session-maple", first)?;
        record_agent_response_at(&connection, "fixture-session-pine", second)?;

        assert_eq!(
            WatchWebReadStore::open(sessions_dir.path())
                .agent_response_timestamps_for_sessions(&["fixture-session-maple".to_string()])?,
            HashMap::from([("fixture-session-maple".to_string(), first)]),
        );
        Ok(())
    }
}
