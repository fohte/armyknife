use std::path::Path;

use anyhow::Result;
use rusqlite::params;

use super::{open_connection, validate_session_id};

pub(crate) fn record_review_state(
    sessions_dir: &Path,
    session_id: &str,
    pane_id: &str,
    shown: Option<&str>,
) -> Result<()> {
    validate_session_id(session_id)?;
    let connection = open_connection(sessions_dir)?;
    connection.execute(
        "INSERT INTO agent_review_state (session_id, pane_id, has_editors, managed, shown)
         VALUES (?1, ?2, 0, ?3 IS NOT NULL, ?3)
         ON CONFLICT(session_id) DO UPDATE SET
            pane_id = excluded.pane_id,
            managed = agent_review_state.has_editors OR excluded.shown IS NOT NULL,
            shown = excluded.shown",
        params![session_id, pane_id, shown],
    )?;
    Ok(())
}

pub(crate) fn record_review_editor_state(
    sessions_dir: &Path,
    session_id: &str,
    pane_id: &str,
    has_editors: bool,
) -> Result<()> {
    validate_session_id(session_id)?;
    let connection = open_connection(sessions_dir)?;
    if has_editors {
        connection.execute(
            "INSERT INTO agent_review_state (session_id, pane_id, has_editors, managed, shown)
             VALUES (?1, ?2, 1, 1, NULL)
             ON CONFLICT(session_id) DO UPDATE SET
                pane_id = excluded.pane_id,
                has_editors = 1,
                managed = 1",
            rusqlite::params![session_id, pane_id],
        )?;
    } else {
        connection.execute(
            "INSERT INTO agent_review_state (session_id, pane_id, has_editors, managed, shown)
             VALUES (?1, ?2, 0, 0, NULL)
             ON CONFLICT(session_id) DO UPDATE SET
                pane_id = excluded.pane_id,
                has_editors = 0,
                managed = agent_review_state.shown IS NOT NULL",
            rusqlite::params![session_id, pane_id],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::{record_review_editor_state, record_review_state};
    use crate::commands::agent::store::database::open_connection;

    #[fixture]
    fn sessions_dir() -> TempDir {
        tempfile::tempdir().expect("session directory should be created")
    }

    #[rstest]
    #[case::shown(false, Some("fixture-review"))]
    #[case::hidden(true, None)]
    #[case::ended(false, None)]
    fn records_review_state(
        sessions_dir: TempDir,
        #[case] has_editors: bool,
        #[case] shown: Option<&str>,
    ) {
        let session_id = "fixture-session";
        record_review_editor_state(sessions_dir.path(), session_id, "%7", has_editors)
            .expect("editor presence should be recorded");
        record_review_state(sessions_dir.path(), session_id, "%8", shown)
            .expect("review state should be recorded");

        let connection = open_connection(sessions_dir.path()).expect("database should open");
        let actual = connection
            .query_row(
                "SELECT session_id, pane_id, has_editors, managed, shown
                 FROM agent_review_state WHERE session_id = ?1",
                [session_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, bool>(2)?,
                        row.get::<_, bool>(3)?,
                        row.get::<_, Option<String>>(4)?,
                    ))
                },
            )
            .expect("review state should be queryable");

        assert_eq!(
            actual,
            (
                session_id.to_string(),
                "%8".to_string(),
                has_editors,
                has_editors || shown.is_some(),
                shown.map(str::to_string),
            ),
        );
    }

    #[rstest]
    #[case::hidden_queue(true, None, false, false, None)]
    #[case::shown_crit(false, Some("crit"), false, true, Some("crit"))]
    #[case::registered_editor(false, None, true, true, None)]
    fn updates_editor_presence_without_changing_shown(
        sessions_dir: TempDir,
        #[case] initial_has_editors: bool,
        #[case] initial_shown: Option<&str>,
        #[case] has_editors: bool,
        #[case] expected_managed: bool,
        #[case] expected_shown: Option<&str>,
    ) {
        let session_id = "fixture-session";
        record_review_editor_state(sessions_dir.path(), session_id, "%7", initial_has_editors)
            .expect("initial editor presence should be recorded");
        record_review_state(sessions_dir.path(), session_id, "%7", initial_shown)
            .expect("initial shown state should be recorded");
        record_review_editor_state(sessions_dir.path(), session_id, "%8", has_editors)
            .expect("editor presence should be recorded");

        let connection = open_connection(sessions_dir.path()).expect("database should open");
        let actual = connection
            .query_row(
                "SELECT session_id, pane_id, has_editors, managed, shown
                 FROM agent_review_state WHERE session_id = ?1",
                [session_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, bool>(2)?,
                        row.get::<_, bool>(3)?,
                        row.get::<_, Option<String>>(4)?,
                    ))
                },
            )
            .expect("review state should be queryable");

        assert_eq!(
            actual,
            (
                session_id.to_string(),
                "%8".to_string(),
                has_editors,
                expected_managed,
                expected_shown.map(str::to_string),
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
