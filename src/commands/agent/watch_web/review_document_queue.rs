use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;

use crate::commands::agent::review_queue::{
    self, ReviewDocumentQueue, import_review_document_queue,
};
use crate::commands::agent::store::{self, StoredReviewDocumentQueue};
use crate::commands::agent::types::Session;

pub(super) fn queues_from_store(
    sessions_dir: &Path,
    sessions: &[Session],
) -> Result<HashMap<String, StoredReviewDocumentQueue>> {
    let session_ids = sessions
        .iter()
        .filter(|session| super::review_document::has_review_document_marker(session))
        .map(|session| session.session_id.clone())
        .collect::<Vec<_>>();
    store::review_document_queues_from(sessions_dir, &session_ids)
}

pub(super) fn initialize(sessions_dir: &Path) -> Result<()> {
    let sessions = store::list_all_sessions_from(sessions_dir)?;
    let candidates = sessions
        .iter()
        .filter(|session| super::review_document::has_review_document_marker(session))
        .collect::<Vec<_>>();
    let session_ids = candidates
        .iter()
        .map(|session| session.session_id.clone())
        .collect::<Vec<_>>();
    let stored = store::review_document_queues_from(sessions_dir, &session_ids)?;

    for session in candidates {
        if stored.contains_key(&session.session_id) {
            continue;
        }

        let _lock = store::lock_review_document_queue_from(sessions_dir, &session.session_id)?;
        if store::review_document_queue_from(sessions_dir, &session.session_id)?.is_some() {
            continue;
        }

        let Some(queue) = import_review_document_queue(session) else {
            continue;
        };
        store::set_review_document_queue_from(sessions_dir, &session.session_id, &queue)?;
    }

    Ok(())
}

pub(super) fn resolve_state(
    session: &Session,
    stored: Option<&StoredReviewDocumentQueue>,
) -> ReviewDocumentQueue {
    review_queue::review_document_queue(session, stored.cloned())
}
