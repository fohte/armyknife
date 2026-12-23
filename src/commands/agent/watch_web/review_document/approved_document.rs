//! Keeps an action from posting anything but the document the user approved.

use std::path::Path;

use crate::shared::human_in_the_loop::{
    document_hash, document_hash_for_content, save_action_document_snapshot,
};

// Must match the watch-web design (`draftChanged`) character for character.
const DRAFT_CHANGED: &str = "The draft changed after you approved it. Review the latest draft. If it isn’t open, ask the session to open it.";

pub(super) struct Refusal {
    pub(super) message: &'static str,
    pub(super) retryable: Option<bool>,
}

/// Hash of the approved document, taken from the approval itself because another
/// writer can change the file after the save.
pub(super) fn approved_document_hash(path: &Path, saved_revision: &str, body: &str) -> String {
    // The review process strips a temporary frontmatter before acknowledging the
    // finish request, which leaves exactly the body.
    if std::fs::read(path).is_ok_and(|content| content == body.as_bytes()) {
        document_hash_for_content(body.as_bytes())
    } else {
        saved_revision.to_owned()
    }
}

pub(super) fn is_at_revision(path: &Path, revision: &str) -> bool {
    document_hash(path).is_ok_and(|hash| hash == revision)
}

/// Saves the snapshot of the document an action is about to post.
pub(super) fn snapshot_approved_document(path: &Path, approved_hash: &str) -> Result<(), Refusal> {
    let snapshot_failed = |error: std::io::Error| {
        tracing::warn!(%error, "failed to save approved review document snapshot");
        Refusal {
            message: "Could not save the approved review document snapshot.",
            retryable: None,
        }
    };
    let document = std::fs::read_to_string(path).map_err(snapshot_failed)?;
    if document_hash_for_content(document.as_bytes()) != approved_hash {
        return Err(Refusal {
            message: DRAFT_CHANGED,
            retryable: Some(false),
        });
    }
    save_action_document_snapshot(path, &document).map_err(snapshot_failed)
}
