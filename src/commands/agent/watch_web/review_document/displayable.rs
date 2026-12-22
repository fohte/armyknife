//! What watch-web shows leaves out reviews whose document is gone. Saving and
//! actions look a review up by ID among all of them instead, so that a missing
//! document stays a conflict there rather than becoming not found.

use axum::http::StatusCode;

use super::review_document_markers;
use crate::commands::agent::types::Session;
use crate::shared::human_in_the_loop::ReviewDocumentMarker;

pub(super) fn displayable_markers(session: &Session) -> Vec<ReviewDocumentMarker> {
    let mut markers = review_document_markers(session);
    markers.retain(|marker| !marker.is_document_missing());
    markers
}

/// A document can be gone by the time it is read.
pub(super) fn load_error_status(error: &anyhow::Error) -> StatusCode {
    match error.downcast_ref::<std::io::Error>() {
        Some(error) if error.kind() == std::io::ErrorKind::NotFound => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}
