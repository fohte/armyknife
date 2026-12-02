use std::path::Path;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use super::{open_connection, validate_session_id};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ReviewState {
    pub(crate) pane_id: String,
    pub(crate) has_editors: bool,
    pub(crate) shown: Option<String>,
}

pub(crate) fn load_review_state(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Option<ReviewState>> {
    validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(None);
    }

    let connection = open_connection(sessions_dir)?;
    load_review_state_from_connection(&connection, session_id)
}

pub(crate) fn load_review_state_from_connection(
    connection: &Connection,
    session_id: &str,
) -> Result<Option<ReviewState>> {
    validate_session_id(session_id)?;
    Ok(connection
        .query_row(
            "SELECT pane_id, has_editors, shown
             FROM agent_review_state WHERE session_id = ?1",
            [session_id],
            |row| {
                Ok(ReviewState {
                    pane_id: row.get(0)?,
                    has_editors: row.get(1)?,
                    shown: row.get(2)?,
                })
            },
        )
        .optional()?)
}

pub(crate) fn record_review_state(
    sessions_dir: &Path,
    session_id: &str,
    pane_id: &str,
    shown: Option<&str>,
) -> Result<()> {
    validate_session_id(session_id)?;
    let connection = open_connection(sessions_dir)?;
    connection.execute(
        "INSERT INTO agent_review_state (session_id, pane_id, has_editors, shown)
         VALUES (?1, ?2, 0, ?3)
         ON CONFLICT(session_id) DO UPDATE SET
            pane_id = excluded.pane_id,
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
    connection.execute(
        "INSERT INTO agent_review_state (session_id, pane_id, has_editors, shown)
         VALUES (?1, ?2, ?3, NULL)
         ON CONFLICT(session_id) DO UPDATE SET
            pane_id = excluded.pane_id,
            has_editors = excluded.has_editors",
        rusqlite::params![session_id, pane_id, has_editors],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::{ReviewState, load_review_state, record_review_editor_state, record_review_state};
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
                "SELECT session_id, pane_id, has_editors, shown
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
                has_editors,
                shown.map(str::to_string),
            ),
        );
    }

    #[rstest]
    #[case::missing_state(None, None)]
    #[case::recorded_state(Some((true, Some("fixture-review"))), Some(ReviewState {
        pane_id: "%8".to_string(),
        has_editors: true,
        shown: Some("fixture-review".to_string()),
    }))]
    fn loads_review_state(
        sessions_dir: TempDir,
        #[case] initial_state: Option<(bool, Option<&str>)>,
        #[case] expected: Option<ReviewState>,
    ) {
        let session_id = "fixture-session";
        if let Some((has_editors, shown)) = initial_state {
            record_review_editor_state(sessions_dir.path(), session_id, "%8", has_editors)
                .expect("editor presence should be recorded");
            record_review_state(sessions_dir.path(), session_id, "%8", shown)
                .expect("review state should be recorded");
        }

        assert_eq!(
            load_review_state(sessions_dir.path(), session_id).expect("state should load"),
            expected
        );
    }

    #[rstest]
    fn does_not_create_a_missing_sessions_directory(sessions_dir: TempDir) {
        let missing_dir = sessions_dir.path().join("missing-sessions");

        let actual = load_review_state(&missing_dir, "fixture-session")
            .expect("missing session directory should be treated as no state");

        assert_eq!((actual, missing_dir.exists()), (None, false));
    }

    #[rstest]
    #[case::hidden_queue(true, None, false, None)]
    #[case::shown_crit(false, Some("crit"), false, Some("crit"))]
    #[case::registered_editor(false, None, true, None)]
    fn updates_editor_presence_without_changing_shown(
        sessions_dir: TempDir,
        #[case] initial_has_editors: bool,
        #[case] initial_shown: Option<&str>,
        #[case] has_editors: bool,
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
                "SELECT session_id, pane_id, has_editors, shown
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
                has_editors,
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
