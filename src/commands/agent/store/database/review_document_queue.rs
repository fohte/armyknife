use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::{increment_revision, open_connection, validate_session_id};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StoredReviewDocumentQueue {
    Managed(Option<String>),
    Unmanaged,
    Unavailable {
        pane_id: String,
        session_status: String,
        socket_path: Option<String>,
    },
}

pub(crate) struct ReviewDocumentQueueSnapshot {
    pub(crate) revision: i64,
    pub(crate) session_revisions: HashMap<String, i64>,
    pub(crate) queues: HashMap<String, StoredReviewDocumentQueue>,
}

pub(crate) fn review_document_queues(
    sessions_dir: &Path,
    session_ids: &[String],
) -> Result<HashMap<String, StoredReviewDocumentQueue>> {
    if !sessions_dir.exists() {
        return Ok(HashMap::new());
    }
    if session_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let connection = open_connection(sessions_dir)?;
    read_review_document_queues(&connection, session_ids)
}

pub(crate) fn review_document_queue_snapshot(
    sessions_dir: &Path,
    session_ids: &[String],
) -> Result<ReviewDocumentQueueSnapshot> {
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let revision = super::read_revision(&transaction)?;
    let mut statement = transaction.prepare("SELECT session_id, rev FROM sessions")?;
    let session_revisions = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    drop(statement);
    let queues = read_review_document_queues(&transaction, session_ids)?;
    transaction.commit()?;
    Ok(ReviewDocumentQueueSnapshot {
        revision,
        session_revisions,
        queues,
    })
}

fn read_review_document_queues(
    connection: &Connection,
    session_ids: &[String],
) -> Result<HashMap<String, StoredReviewDocumentQueue>> {
    if session_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let mut queues = HashMap::new();
    for session_ids in session_ids.chunks(500) {
        let placeholders = vec!["?"; session_ids.len()].join(", ");
        let query = format!(
            "SELECT session_id, queue_state, shown_key, pane_id, session_status, socket_path
             FROM agent_review_document_queue
             WHERE session_id IN ({placeholders})"
        );
        let mut statement = connection.prepare(&query)?;
        let rows = statement.query_map(rusqlite::params_from_iter(session_ids), |row| {
            let queue_state: String = row.get(1)?;
            let state = match queue_state.as_str() {
                "managed" => StoredReviewDocumentQueue::Managed(row.get(2)?),
                "unmanaged" => StoredReviewDocumentQueue::Unmanaged,
                "unavailable" => StoredReviewDocumentQueue::Unavailable {
                    pane_id: row.get(3)?,
                    session_status: row.get(4)?,
                    socket_path: row.get(5)?,
                },
                _ => {
                    return Err(rusqlite::Error::InvalidColumnType(
                        1,
                        "queue_state".to_string(),
                        rusqlite::types::Type::Text,
                    ));
                }
            };
            Ok((row.get::<_, String>(0)?, state))
        })?;
        queues.extend(rows.collect::<rusqlite::Result<HashMap<_, _>>>()?);
    }
    Ok(queues)
}

pub(crate) fn review_document_queue(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Option<StoredReviewDocumentQueue>> {
    if !sessions_dir.exists() {
        return Ok(None);
    }

    let connection = open_connection(sessions_dir)?;
    Ok(connection
        .query_row(
            "SELECT queue_state, shown_key, pane_id, session_status, socket_path
             FROM agent_review_document_queue WHERE session_id = ?1",
            [session_id],
            |row| {
                let queue_state: String = row.get(0)?;
                match queue_state.as_str() {
                    "managed" => Ok(StoredReviewDocumentQueue::Managed(row.get(1)?)),
                    "unmanaged" => Ok(StoredReviewDocumentQueue::Unmanaged),
                    "unavailable" => Ok(StoredReviewDocumentQueue::Unavailable {
                        pane_id: row.get(2)?,
                        session_status: row.get(3)?,
                        socket_path: row.get(4)?,
                    }),
                    _ => Err(rusqlite::Error::InvalidColumnType(
                        0,
                        "queue_state".to_string(),
                        rusqlite::types::Type::Text,
                    )),
                }
            },
        )
        .optional()?)
}

pub(crate) fn set_review_document_queue(
    sessions_dir: &Path,
    session_id: &str,
    state: &StoredReviewDocumentQueue,
) -> Result<()> {
    validate_session_id(session_id)?;
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let (queue_state, shown_key, pane_id, session_status, socket_path) = match state {
        StoredReviewDocumentQueue::Managed(shown_key) => {
            ("managed", shown_key.as_deref(), None, None, None)
        }
        StoredReviewDocumentQueue::Unmanaged => ("unmanaged", None, None, None, None),
        StoredReviewDocumentQueue::Unavailable {
            pane_id,
            session_status,
            socket_path,
        } => (
            "unavailable",
            None,
            Some(pane_id.as_str()),
            Some(session_status.as_str()),
            socket_path.as_deref(),
        ),
    };
    let changed = transaction.execute(
        "INSERT INTO agent_review_document_queue (
            session_id, queue_state, shown_key, pane_id, session_status, socket_path
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(session_id) DO UPDATE SET
            queue_state = excluded.queue_state,
            shown_key = excluded.shown_key,
            pane_id = excluded.pane_id,
            session_status = excluded.session_status,
            socket_path = excluded.socket_path
         WHERE agent_review_document_queue.queue_state IS NOT excluded.queue_state
            OR agent_review_document_queue.shown_key IS NOT excluded.shown_key
            OR agent_review_document_queue.pane_id IS NOT excluded.pane_id
            OR agent_review_document_queue.session_status IS NOT excluded.session_status
            OR agent_review_document_queue.socket_path IS NOT excluded.socket_path",
        params![
            session_id,
            queue_state,
            shown_key,
            pane_id,
            session_status,
            socket_path
        ],
    )?;

    if changed > 0 {
        increment_revision(&transaction)?;
    }
    transaction.commit()?;
    Ok(())
}

pub(crate) fn lock_review_document_queue(sessions_dir: &Path, session_id: &str) -> Result<File> {
    validate_session_id(session_id)?;
    super::resolution_lock::lock_resolution_file(
        sessions_dir,
        "review-document-queue-locks",
        session_id,
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use rstest::fixture;
    use tempfile::TempDir;

    use super::{
        StoredReviewDocumentQueue, review_document_queue, review_document_queues,
        set_review_document_queue,
    };

    #[fixture]
    fn sessions_dir() -> TempDir {
        TempDir::new().expect("sessions directory should be created")
    }

    #[rstest::rstest]
    #[case::updates_shown_key(
        StoredReviewDocumentQueue::Managed(Some("fixture-review-old".to_string())),
        StoredReviewDocumentQueue::Managed(Some("fixture-review".to_string())),
    )]
    #[case::clears_to_unmanaged(
        StoredReviewDocumentQueue::Managed(Some("fixture-review".to_string())),
        StoredReviewDocumentQueue::Unmanaged,
    )]
    fn updates_review_document_queue(
        sessions_dir: TempDir,
        #[case] initial: StoredReviewDocumentQueue,
        #[case] expected: StoredReviewDocumentQueue,
    ) {
        set_review_document_queue(sessions_dir.path(), "fixture-session", &initial)
            .expect("initial review queue should be stored");
        set_review_document_queue(sessions_dir.path(), "fixture-session", &expected)
            .expect("updated review queue should be stored");

        assert_eq!(
            (
                review_document_queues(sessions_dir.path(), &["fixture-session".to_string()],)
                    .expect("review queues should load"),
                review_document_queue(sessions_dir.path(), "fixture-session")
                    .expect("review queue should load"),
            ),
            (
                HashMap::from([("fixture-session".to_string(), expected.clone(),)]),
                Some(expected),
            ),
        );
    }

    #[rstest::rstest]
    fn unchanged_review_document_queue_does_not_advance_revision(sessions_dir: TempDir) {
        let state = StoredReviewDocumentQueue::Managed(Some("fixture-review".to_string()));
        set_review_document_queue(sessions_dir.path(), "fixture-session", &state)
            .expect("review queue should be stored");
        let revision = super::super::session_store_revision(sessions_dir.path())
            .expect("session store revision should load");

        set_review_document_queue(sessions_dir.path(), "fixture-session", &state)
            .expect("unchanged review queue should be accepted");

        assert_eq!(
            super::super::session_store_revision(sessions_dir.path())
                .expect("session store revision should load"),
            revision,
        );
    }
}
