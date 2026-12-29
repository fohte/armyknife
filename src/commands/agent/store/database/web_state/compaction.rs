use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};

use super::parse_timestamp;

const RECENT_COMPACTIONS: i64 = 20;
const MIN_RECORDED_DURATION_SECONDS: i64 = 5;

pub(super) fn start_watch_web_compaction_in_transaction(
    connection: &Connection,
    session_id: &str,
    started_at: DateTime<Utc>,
) -> anyhow::Result<bool> {
    let exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE session_id = ?1)",
        [session_id],
        |row| row.get(0),
    )?;
    if !exists {
        return Ok(false);
    }

    connection.execute(
        "INSERT INTO watch_web_session_state
            (session_id, is_compacting, compacting_started_at)
         VALUES (?1, 1, ?2)
         ON CONFLICT(session_id) DO UPDATE SET
            is_compacting = 1,
            compacting_started_at = excluded.compacting_started_at",
        params![session_id, started_at.to_rfc3339()],
    )?;
    Ok(true)
}

pub(super) fn complete_watch_web_compaction_in_transaction(
    connection: &Connection,
    session_id: &str,
    completed_at: DateTime<Utc>,
) -> anyhow::Result<bool> {
    let state: Option<(Option<bool>, Option<String>)> = connection
        .query_row(
            "SELECT is_compacting, compacting_started_at
             FROM watch_web_session_state WHERE session_id = ?1",
            [session_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((is_compacting, started_at)) = state else {
        return Ok(false);
    };

    let started_at = parse_timestamp(started_at)?;
    if let Some(started_at) = started_at {
        let elapsed = completed_at.signed_duration_since(started_at);
        if elapsed.num_seconds() >= MIN_RECORDED_DURATION_SECONDS {
            connection.execute(
                "INSERT INTO watch_web_compaction_history (duration_seconds) VALUES (?1)",
                [elapsed.num_seconds()],
            )?;
            connection.execute(
                "DELETE FROM watch_web_compaction_history
                 WHERE id NOT IN (
                    SELECT id FROM watch_web_compaction_history ORDER BY id DESC LIMIT ?1
                 )",
                [RECENT_COMPACTIONS],
            )?;
        }
    }

    let changed = is_compacting.unwrap_or(false) || started_at.is_some();
    if changed {
        connection.execute(
            "UPDATE watch_web_session_state
             SET is_compacting = 0, compacting_started_at = NULL
             WHERE session_id = ?1",
            [session_id],
        )?;
    }
    Ok(changed)
}

pub(super) fn clear_watch_web_compaction_in_transaction(
    connection: &Connection,
    session_id: &str,
) -> anyhow::Result<bool> {
    let state: Option<(Option<bool>, Option<String>)> = connection
        .query_row(
            "SELECT is_compacting, compacting_started_at
             FROM watch_web_session_state WHERE session_id = ?1",
            [session_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((is_compacting, started_at)) = state else {
        return Ok(false);
    };
    if !is_compacting.unwrap_or(false) && started_at.is_none() {
        return Ok(false);
    }

    connection.execute(
        "UPDATE watch_web_session_state
         SET is_compacting = 0, compacting_started_at = NULL
         WHERE session_id = ?1",
        [session_id],
    )?;
    Ok(true)
}

pub(super) fn compaction_estimate_seconds_from_connection(
    connection: &Connection,
) -> anyhow::Result<Option<u64>> {
    let mut statement = connection.prepare(
        "SELECT duration_seconds FROM watch_web_compaction_history
         ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = statement.query_map([RECENT_COMPACTIONS], |row| row.get::<_, i64>(0))?;
    let durations = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut durations = durations
        .into_iter()
        .map(u64::try_from)
        .collect::<anyhow::Result<Vec<_>>>()?;
    if durations.is_empty() {
        return Ok(None);
    }

    durations.sort_unstable();
    let middle = durations.len() / 2;
    let median = if durations.len() % 2 == 1 {
        durations[middle]
    } else {
        durations[middle - 1] + (durations[middle] - durations[middle - 1]) / 2
    };
    Ok(Some(median))
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use rstest::{case, rstest};
    use rusqlite::Connection;

    use super::*;

    fn connection() -> Connection {
        let connection = Connection::open_in_memory().expect("database should open");
        connection
            .execute_batch(
                "CREATE TABLE sessions (
                    session_id TEXT PRIMARY KEY,
                    data TEXT NOT NULL,
                    rev INTEGER NOT NULL
                );
                CREATE TABLE watch_web_session_state (
                    session_id TEXT PRIMARY KEY,
                    is_compacting INTEGER,
                    compacting_started_at TEXT
                );
                CREATE TABLE watch_web_compaction_history (
                    id INTEGER PRIMARY KEY,
                    duration_seconds INTEGER NOT NULL CHECK (duration_seconds >= 5)
                );
                INSERT INTO sessions (session_id, data, rev) VALUES ('fixture-session', '{}', 0);",
            )
            .expect("schema should initialize");
        connection
    }

    #[rstest]
    #[case::five_seconds(TimeDelta::seconds(5), vec![5])]
    #[case::under_five_seconds(TimeDelta::seconds(4), Vec::new())]
    #[case::stopped_before_completion(TimeDelta::seconds(-1), Vec::new())]
    fn completion_records_only_durations_at_least_five_seconds(
        #[case] elapsed: TimeDelta,
        #[case] expected_durations: Vec<i64>,
    ) {
        let connection = connection();
        let started_at = DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .expect("fixture timestamp should parse")
            .with_timezone(&Utc);
        start_watch_web_compaction_in_transaction(&connection, "fixture-session", started_at)
            .expect("compaction should start");

        complete_watch_web_compaction_in_transaction(
            &connection,
            "fixture-session",
            started_at + elapsed,
        )
        .expect("compaction should complete");

        let mut statement = connection
            .prepare("SELECT duration_seconds FROM watch_web_compaction_history ORDER BY id")
            .expect("history query should prepare");
        let actual = statement
            .query_map([], |row| row.get::<_, i64>(0))
            .expect("history should query")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("history rows should load");
        assert_eq!(actual, expected_durations);
        let state: (bool, Option<String>) = connection
            .query_row(
                "SELECT is_compacting, compacting_started_at
                 FROM watch_web_session_state WHERE session_id = 'fixture-session'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("compaction state should load");
        assert_eq!(state, (false, None));
    }

    #[rstest]
    fn clearing_compaction_does_not_record_a_duration() {
        let connection = connection();
        let started_at = DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .expect("fixture timestamp should parse")
            .with_timezone(&Utc);
        start_watch_web_compaction_in_transaction(&connection, "fixture-session", started_at)
            .expect("compaction should start");

        clear_watch_web_compaction_in_transaction(&connection, "fixture-session")
            .expect("compaction should clear");

        let actual: (i64, Option<String>) = connection
            .query_row(
                "SELECT (SELECT COUNT(*) FROM watch_web_compaction_history), compacting_started_at
                 FROM watch_web_session_state WHERE session_id = 'fixture-session'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("compaction state should load");
        assert_eq!(actual, (0, None));
    }

    #[rstest]
    fn repeated_start_replaces_the_saved_timestamp() {
        let connection = connection();
        let first_started_at = DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .expect("fixture timestamp should parse")
            .with_timezone(&Utc);
        let latest_started_at = first_started_at + TimeDelta::seconds(10);
        start_watch_web_compaction_in_transaction(&connection, "fixture-session", first_started_at)
            .expect("first compaction should start");
        start_watch_web_compaction_in_transaction(
            &connection,
            "fixture-session",
            latest_started_at,
        )
        .expect("repeated compaction should restart");

        let saved_started_at: Option<String> = connection
            .query_row(
                "SELECT compacting_started_at FROM watch_web_session_state
                 WHERE session_id = 'fixture-session'",
                [],
                |row| row.get(0),
            )
            .expect("compaction state should load");
        assert_eq!(
            parse_timestamp(saved_started_at).expect("timestamp should parse"),
            Some(latest_started_at),
        );
    }

    #[rstest]
    fn estimate_uses_the_latest_twenty_durations() {
        let connection = connection();
        for duration in 5..=25 {
            connection
                .execute(
                    "INSERT INTO watch_web_compaction_history (duration_seconds) VALUES (?1)",
                    [duration],
                )
                .expect("duration should save");
        }

        assert_eq!(
            compaction_estimate_seconds_from_connection(&connection)
                .expect("estimate should calculate"),
            Some(15),
        );
    }

    #[rstest]
    fn estimate_is_attached_only_to_active_session_states() {
        let connection = connection();
        let started_at = DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .expect("fixture timestamp should parse")
            .with_timezone(&Utc);
        connection
            .execute(
                "INSERT INTO sessions (session_id, data, rev) VALUES ('idle-fixture', '{}', 0)",
                [],
            )
            .expect("idle session should save");
        connection
            .execute(
                "INSERT INTO watch_web_session_state (session_id, is_compacting)
                 VALUES ('idle-fixture', 0)",
                [],
            )
            .expect("idle state should save");
        connection
            .execute(
                "INSERT INTO watch_web_compaction_history (duration_seconds) VALUES (12)",
                [],
            )
            .expect("duration should save");
        start_watch_web_compaction_in_transaction(&connection, "fixture-session", started_at)
            .expect("active compaction should start");

        let mut actual = super::super::watch_web_session_states_from_connection(&connection)
            .expect("session states should load")
            .into_iter()
            .map(|state| {
                (
                    state.session_id,
                    state.compacting_started_at.is_some(),
                    state.compaction_estimate_seconds,
                )
            })
            .collect::<Vec<_>>();
        actual.sort_by(|left, right| left.0.cmp(&right.0));

        assert_eq!(
            actual,
            vec![
                ("fixture-session".to_owned(), true, Some(12)),
                ("idle-fixture".to_owned(), false, None),
            ],
        );
    }
}
