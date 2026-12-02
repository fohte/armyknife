use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

use anyhow::Result;
use rusqlite::{OptionalExtension, TransactionBehavior, params};

use super::{increment_revision, open_connection, validate_session_id};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StoredReviewDocumentQueue {
    Managed(Option<String>),
    Unmanaged,
    Unavailable {
        pane_id: String,
        session_status: String,
    },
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
    let mut queues = HashMap::new();
    for session_ids in session_ids.chunks(500) {
        let placeholders = vec!["?"; session_ids.len()].join(", ");
        let query = format!(
            "SELECT session_id, queue_state, shown_key, pane_id, session_status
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
            "SELECT queue_state, shown_key, pane_id, session_status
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

    let (queue_state, shown_key, pane_id, session_status) = match state {
        StoredReviewDocumentQueue::Managed(shown_key) => {
            ("managed", shown_key.as_deref(), None, None)
        }
        StoredReviewDocumentQueue::Unmanaged => ("unmanaged", None, None, None),
        StoredReviewDocumentQueue::Unavailable {
            pane_id,
            session_status,
        } => (
            "unavailable",
            None,
            Some(pane_id.as_str()),
            Some(session_status.as_str()),
        ),
    };
    transaction.execute(
        "INSERT INTO agent_review_document_queue (
            session_id, queue_state, shown_key, pane_id, session_status
         ) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(session_id) DO UPDATE SET
            queue_state = excluded.queue_state,
            shown_key = excluded.shown_key,
            pane_id = excluded.pane_id,
            session_status = excluded.session_status",
        params![session_id, queue_state, shown_key, pane_id, session_status],
    )?;

    increment_revision(&transaction)?;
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
    fn updating_review_document_queue_records_latest_shown_key(sessions_dir: TempDir) {
        set_review_document_queue(
            sessions_dir.path(),
            "fixture-session",
            &StoredReviewDocumentQueue::Managed(Some("fixture-review-old".to_string())),
        )
        .expect("initial review queue should be stored");
        set_review_document_queue(
            sessions_dir.path(),
            "fixture-session",
            &StoredReviewDocumentQueue::Managed(Some("fixture-review".to_string())),
        )
        .expect("updated review queue should be stored");

        assert_eq!(
            (
                review_document_queues(sessions_dir.path(), &["fixture-session".to_string()],)
                    .expect("review queues should load"),
                review_document_queue(sessions_dir.path(), "fixture-session")
                    .expect("review queue should load"),
            ),
            (
                HashMap::from([(
                    "fixture-session".to_string(),
                    StoredReviewDocumentQueue::Managed(Some("fixture-review".to_string())),
                )]),
                Some(StoredReviewDocumentQueue::Managed(Some(
                    "fixture-review".to_string(),
                ))),
            ),
        );
    }

    #[rstest::rstest]
    fn unset_review_document_queue_records_unmanaged_state(sessions_dir: TempDir) {
        set_review_document_queue(
            sessions_dir.path(),
            "fixture-session",
            &StoredReviewDocumentQueue::Managed(Some("fixture-review".to_string())),
        )
        .expect("managed review queue should be stored");

        set_review_document_queue(
            sessions_dir.path(),
            "fixture-session",
            &StoredReviewDocumentQueue::Unmanaged,
        )
        .expect("unmanaged review queue should be stored");

        assert_eq!(
            (
                review_document_queues(sessions_dir.path(), &["fixture-session".to_string()],)
                    .expect("review queues should load"),
                review_document_queue(sessions_dir.path(), "fixture-session")
                    .expect("review queue should load"),
            ),
            (
                HashMap::from([(
                    "fixture-session".to_string(),
                    StoredReviewDocumentQueue::Unmanaged,
                )]),
                Some(StoredReviewDocumentQueue::Unmanaged),
            ),
        );
    }
}
