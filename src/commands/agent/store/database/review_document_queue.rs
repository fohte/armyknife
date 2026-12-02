use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use rusqlite::{OptionalExtension, TransactionBehavior, params};

use super::{increment_revision, open_connection, validate_session_id};

pub(crate) fn review_document_queues(
    sessions_dir: &Path,
) -> Result<HashMap<String, Option<String>>> {
    if !sessions_dir.exists() {
        return Ok(HashMap::new());
    }

    let connection = open_connection(sessions_dir)?;
    let mut statement =
        connection.prepare("SELECT session_id, shown_key FROM agent_review_document_queue")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
    })?;

    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn review_document_queue(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Option<Option<String>>> {
    if !sessions_dir.exists() {
        return Ok(None);
    }

    let connection = open_connection(sessions_dir)?;
    Ok(connection
        .query_row(
            "SELECT shown_key FROM agent_review_document_queue WHERE session_id = ?1",
            [session_id],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn set_review_document_queue(
    sessions_dir: &Path,
    session_id: &str,
    managed: bool,
    shown_key: Option<&str>,
) -> Result<()> {
    validate_session_id(session_id)?;
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

    if managed {
        transaction.execute(
            "INSERT INTO agent_review_document_queue (session_id, shown_key)
             VALUES (?1, ?2)
             ON CONFLICT(session_id) DO UPDATE SET shown_key = excluded.shown_key",
            params![session_id, shown_key],
        )?;
    } else {
        transaction.execute(
            "DELETE FROM agent_review_document_queue WHERE session_id = ?1",
            [session_id],
        )?;
    }

    increment_revision(&transaction)?;
    transaction.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::{review_document_queue, review_document_queues, set_review_document_queue};

    #[fixture]
    fn sessions_dir() -> TempDir {
        TempDir::new().expect("sessions directory should be created")
    }

    #[rstest]
    #[case::shown(Some("fixture-review"), Some("fixture-review"))]
    #[case::hidden(None, None)]
    fn set_review_document_queue_records_managed_state(
        sessions_dir: TempDir,
        #[case] shown_key: Option<&str>,
        #[case] expected_shown_key: Option<&str>,
    ) {
        set_review_document_queue(sessions_dir.path(), "fixture-session", true, shown_key)
            .expect("managed review queue should be stored");

        assert_eq!(
            (
                review_document_queues(sessions_dir.path()).expect("review queues should load"),
                review_document_queue(sessions_dir.path(), "fixture-session")
                    .expect("review queue should load"),
            ),
            (
                HashMap::from([(
                    "fixture-session".to_string(),
                    expected_shown_key.map(str::to_string),
                )]),
                Some(expected_shown_key.map(str::to_string)),
            ),
        );
    }

    #[rstest]
    fn unset_review_document_queue_removes_managed_state(sessions_dir: TempDir) {
        set_review_document_queue(
            sessions_dir.path(),
            "fixture-session",
            true,
            Some("fixture-review"),
        )
        .expect("managed review queue should be stored");

        set_review_document_queue(sessions_dir.path(), "fixture-session", false, None)
            .expect("unmanaged review queue should be cleared");

        assert_eq!(
            (
                review_document_queues(sessions_dir.path()).expect("review queues should load"),
                review_document_queue(sessions_dir.path(), "fixture-session")
                    .expect("review queue should load"),
            ),
            (HashMap::new(), None),
        );
    }
}
