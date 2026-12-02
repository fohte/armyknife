use std::path::Path;

use anyhow::Result;
use rusqlite::params;

use super::{open_connection, validate_session_id};

pub(crate) fn record_review_state(
    sessions_dir: &Path,
    session_id: &str,
    pane_id: &str,
    managed: bool,
    shown: Option<&str>,
) -> Result<()> {
    validate_session_id(session_id)?;
    let connection = open_connection(sessions_dir)?;
    connection.execute(
        "INSERT INTO agent_review_state (session_id, pane_id, managed, shown)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(session_id) DO UPDATE SET
            pane_id = excluded.pane_id,
            managed = excluded.managed,
            shown = excluded.shown",
        params![session_id, pane_id, managed, shown],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::record_review_state;
    use crate::commands::agent::store::database::open_connection;

    #[fixture]
    fn sessions_dir() -> TempDir {
        tempfile::tempdir().expect("session directory should be created")
    }

    #[rstest]
    #[case::shown(true, Some("fixture-review"))]
    #[case::hidden(true, None)]
    #[case::ended(false, None)]
    fn records_review_state(
        sessions_dir: TempDir,
        #[case] managed: bool,
        #[case] shown: Option<&str>,
    ) {
        let session_id = "fixture-session";
        record_review_state(
            sessions_dir.path(),
            session_id,
            "%7",
            true,
            Some("fixture-review"),
        )
        .expect("initial review state should be recorded");
        record_review_state(sessions_dir.path(), session_id, "%8", managed, shown)
            .expect("review state should be recorded");

        let connection = open_connection(sessions_dir.path()).expect("database should open");
        let actual = connection
            .query_row(
                "SELECT session_id, pane_id, managed, shown
                 FROM agent_review_state WHERE session_id = ?1",
                [session_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, bool>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .expect("review state should be queryable");

        assert_eq!(
            actual,
            (
                session_id.to_string(),
                "%8".to_string(),
                managed,
                shown.map(str::to_string),
            ),
        );
    }

    #[rstest]
    fn deleting_a_session_removes_its_review_state(sessions_dir: TempDir) {
        let session_id = "fixture-session";
        let connection = open_connection(sessions_dir.path()).expect("database should open");
        connection
            .execute(
                "INSERT INTO sessions (session_id, data, rev) VALUES (?1, '{}', 0)",
                [session_id],
            )
            .expect("session should be inserted");
        drop(connection);

        record_review_state(
            sessions_dir.path(),
            session_id,
            "%7",
            true,
            Some("fixture-review"),
        )
        .expect("review state should be recorded");
        let connection = open_connection(sessions_dir.path()).expect("database should reopen");
        connection
            .execute("DELETE FROM sessions WHERE session_id = ?1", [session_id])
            .expect("session should be deleted");
        let actual = connection
            .query_row(
                "SELECT COUNT(*) FROM agent_review_state WHERE session_id = ?1",
                [session_id],
                |row| row.get::<_, i64>(0),
            )
            .expect("review state count should be queryable");

        assert_eq!(actual, 0);
    }
}
