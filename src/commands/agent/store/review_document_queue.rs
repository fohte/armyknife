use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

use anyhow::Result;

use super::database;

pub(crate) use database::{ReviewDocumentQueueSnapshot, StoredReviewDocumentQueue};

pub(crate) fn review_document_queues_from(
    sessions_dir: &Path,
    session_ids: &[String],
) -> Result<HashMap<String, StoredReviewDocumentQueue>> {
    database::review_document_queues(sessions_dir, session_ids)
}

pub(crate) fn review_document_queue_snapshot_from(
    sessions_dir: &Path,
    session_ids: &[String],
) -> Result<database::ReviewDocumentQueueSnapshot> {
    database::review_document_queue_snapshot(sessions_dir, session_ids)
}

pub(crate) fn review_document_queue_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Option<StoredReviewDocumentQueue>> {
    database::review_document_queue(sessions_dir, session_id)
}

pub(crate) fn set_review_document_queue_from(
    sessions_dir: &Path,
    session_id: &str,
    state: &StoredReviewDocumentQueue,
) -> Result<()> {
    database::set_review_document_queue(sessions_dir, session_id, state)
}

pub(crate) fn lock_review_document_queue_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<File> {
    database::lock_review_document_queue(sessions_dir, session_id)
}
