use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::shared::human_in_the_loop::{
    DiscardedEditor, LockGuard, ReviewDocumentOperationLock, ReviewFinishAcknowledgement,
    UnsavedInput, finish_ack_fifo_path, finish_request_fifo_path, open_fifo_reader,
    signal_review_finish_and_wait,
};

use super::{
    ReviewDocumentEditRequest, SessionLoader, UnsavedInputCheck, find_review_document,
    review_document_revision,
};

/// Ends the review once the document is written.
pub(super) struct FinishReview {
    pub(super) signal: u8,
    pub(super) unsaved_input: UnsavedInputCheck,
}

#[derive(Debug)]
pub(super) enum ReviewDocumentSaveError {
    Status(StatusCode),
    RevisionConflict,
    UnsavedEditorInput,
    UnresponsiveEditor,
}

impl IntoResponse for ReviewDocumentSaveError {
    fn into_response(self) -> Response {
        match self {
            Self::Status(status) => status.into_response(),
            Self::RevisionConflict => (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "code": "review_document_changed",
                    "error": "This draft changed after it was opened. Refresh the draft and try the action again."
                })),
            )
                .into_response(),
            Self::UnsavedEditorInput => (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "code": "review_editor_unsaved",
                    "error": "The editor in tmux has unsaved input. Save or discard it in tmux, then try the action again."
                })),
            )
                .into_response(),
            Self::UnresponsiveEditor => (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "code": "review_editor_unresponsive",
                    "error": "The editor in tmux is not responding and may have unsaved input. Try again, or discard that input to continue."
                })),
            )
                .into_response(),
        }
    }
}

impl From<StatusCode> for ReviewDocumentSaveError {
    fn from(status: StatusCode) -> Self {
        Self::Status(status)
    }
}

pub(super) async fn save_document_for_session(
    load_session: SessionLoader,
    session_id: String,
    request: ReviewDocumentEditRequest,
    finish: Option<FinishReview>,
) -> Result<String, ReviewDocumentSaveError> {
    tokio::task::spawn_blocking(move || {
        let session = load_session(&session_id)
            .map_err(|error| {
                tracing::warn!(%error, "failed to load session for review document edit");
                StatusCode::INTERNAL_SERVER_ERROR
            })?
            .ok_or(StatusCode::NOT_FOUND)?;
        let marker = find_review_document(&session, &request.id).ok_or(StatusCode::CONFLICT)?;
        if !LockGuard::is_locked(&marker.path) {
            return Err(StatusCode::NOT_FOUND.into());
        }
        let review_lock = ReviewDocumentOperationLock::acquire(&marker.path).map_err(|error| {
            tracing::warn!(%error, "failed to lock active review document for editing");
            if error.kind() == std::io::ErrorKind::NotFound {
                StatusCode::CONFLICT
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        })?;
        let current_session = load_session(&session_id)
            .map_err(|error| {
                tracing::warn!(%error, "failed to recheck session for review document edit");
                StatusCode::INTERNAL_SERVER_ERROR
            })?
            .ok_or(StatusCode::NOT_FOUND)?;
        let current_marker =
            find_review_document(&current_session, &request.id).ok_or(StatusCode::CONFLICT)?;
        if current_marker.path != marker.path || !review_lock.is_active(&marker.path) {
            return Err(StatusCode::CONFLICT.into());
        }
        let current_content = std::fs::read(&marker.path).map_err(|error| {
            tracing::warn!(%error, "failed to read active review document before saving");
            if error.kind() == std::io::ErrorKind::NotFound {
                StatusCode::CONFLICT
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        })?;
        if request.revision != review_document_revision(&current_content) {
            return Err(ReviewDocumentSaveError::RevisionConflict);
        }
        let fifo_path = finish_request_fifo_path(&marker.path);
        if !is_fifo(&fifo_path) {
            return Err(StatusCode::CONFLICT.into());
        }
        // Finishing kills the editor, which would drop what it has not written.
        let discards_editor = match finish
            .as_ref()
            .map(|finish| (finish.unsaved_input)(&marker.path))
        {
            None | Some(UnsavedInput::None) => false,
            Some(UnsavedInput::Present) => {
                return Err(ReviewDocumentSaveError::UnsavedEditorInput);
            }
            Some(UnsavedInput::Unresponsive) if request.discard_unresponsive_editor => true,
            Some(UnsavedInput::Unresponsive) => {
                return Err(ReviewDocumentSaveError::UnresponsiveEditor);
            }
        };
        let mut ack_reader = if finish.is_some() {
            Some(
                open_fifo_reader(&finish_ack_fifo_path(&marker.path)).map_err(|error| {
                    tracing::warn!(%error, "failed to open review finish acknowledgement FIFO");
                    StatusCode::INTERNAL_SERVER_ERROR
                })?,
            )
        } else {
            None
        };
        let content = render_review_document(&marker.path, request.frontmatter, &request.body)?;
        let revision = review_document_revision(content.as_bytes());
        overwrite_review_document(&marker.path, content.as_bytes(), &request.revision)?;
        if let Some(FinishReview { signal, .. }) = finish {
            let ack_reader = ack_reader
                .as_mut()
                .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
            // Every return without `kill` puts the record back.
            let discarded = if discards_editor {
                DiscardedEditor::discard(&marker.path).map_err(|error| {
                    tracing::warn!(%error, "failed to discard the unresponsive review editor");
                    StatusCode::INTERNAL_SERVER_ERROR
                })?
            } else {
                None
            };
            let acknowledgement =
                signal_review_finish_and_wait(review_lock, &fifo_path, ack_reader, signal)
                    .map_err(|error| {
                        tracing::warn!(%error, "review process did not acknowledge finish request");
                        if error.kind() == std::io::ErrorKind::TimedOut {
                            StatusCode::GATEWAY_TIMEOUT
                        } else {
                            StatusCode::INTERNAL_SERVER_ERROR
                        }
                    })?;
            match ReviewFinishAcknowledgement::from_signal_byte(acknowledgement) {
                Some(ReviewFinishAcknowledgement::Completed) => {
                    if let Some(discarded) = discarded {
                        discarded.kill();
                    }
                }
                Some(ReviewFinishAcknowledgement::UnsavedEditorInput) => {
                    return Err(ReviewDocumentSaveError::UnsavedEditorInput);
                }
                // The editor has ended even though the handler failed.
                Some(ReviewFinishAcknowledgement::HandlerRejected) => {
                    if let Some(discarded) = discarded {
                        discarded.kill();
                    }
                    tracing::warn!("review completion handler rejected the finish request");
                    return Err(StatusCode::INTERNAL_SERVER_ERROR.into());
                }
                None => {
                    tracing::warn!("unknown review finish acknowledgement");
                    return Err(StatusCode::INTERNAL_SERVER_ERROR.into());
                }
            }
        } else {
            drop(review_lock);
        }
        Ok(revision)
    })
    .await
    .map_err(|error| {
        tracing::error!(%error, "review document edit task failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
}

fn overwrite_review_document(
    path: &std::path::Path,
    content: &[u8],
    expected_revision: &str,
) -> Result<(), ReviewDocumentSaveError> {
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    let metadata = fs::symlink_metadata(path).map_err(|error| {
        tracing::warn!(%error, "failed to inspect active review document before saving");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    if !metadata.file_type().is_file() {
        return Err(StatusCode::CONFLICT.into());
    }

    let mut staging_name = path.as_os_str().to_os_string();
    staging_name.push(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let staging_path = std::path::PathBuf::from(staging_name);
    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options
            .write(true)
            .create_new(true)
            .mode(metadata.mode() & 0o7777)
            .custom_flags(libc::O_NOFOLLOW);
        let mut file = options.open(&staging_path).map_err(|error| {
            tracing::warn!(%error, "failed to create review document staging file");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        file.set_permissions(metadata.permissions())
            .map_err(|error| {
                tracing::warn!(%error, "failed to preserve review document permissions");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
        file.write_all(content).map_err(|error| {
            tracing::warn!(%error, "failed to write review document staging file");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        file.sync_all().map_err(|error| {
            tracing::warn!(%error, "failed to sync review document staging file");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

        let current_content = fs::read(path).map_err(|error| {
            tracing::warn!(%error, "failed to recheck active review document before saving");
            if error.kind() == std::io::ErrorKind::NotFound {
                StatusCode::CONFLICT
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        })?;
        if review_document_revision(&current_content) != expected_revision {
            return Err(ReviewDocumentSaveError::RevisionConflict);
        }

        let current_metadata = fs::symlink_metadata(path).map_err(|error| {
            tracing::warn!(%error, "failed to recheck active review document before saving");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        if !current_metadata.file_type().is_file()
            || current_metadata.dev() != metadata.dev()
            || current_metadata.ino() != metadata.ino()
        {
            return Err(StatusCode::CONFLICT.into());
        }

        fs::rename(&staging_path, path).map_err(|error| {
            tracing::warn!(%error, "failed to replace active review document");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        fs::File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| {
                tracing::warn!(%error, "failed to sync active review document directory");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(staging_path);
    }
    result
}

fn render_review_document(
    path: &std::path::Path,
    frontmatter: serde_json::Value,
    body: &str,
) -> Result<String, StatusCode> {
    let current = std::fs::read_to_string(path).map_err(|error| {
        tracing::warn!(%error, "failed to read active review document before saving");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let mut content = String::new();
    if crate::shared::yaml_frontmatter::split_frontmatter(&current).is_some()
        || !frontmatter.is_null()
    {
        let yaml = serde_yaml::to_string(&frontmatter).map_err(|error| {
            tracing::warn!(%error, "failed to serialize review document frontmatter");
            StatusCode::BAD_REQUEST
        })?;
        content.push_str("---\n");
        content.push_str(yaml.trim_start_matches("---\n").trim_end());
        content.push('\n');
        content.push_str("---");
        content.push('\n');
    }
    content.push_str(body);
    Ok(content)
}

#[cfg(unix)]
pub(super) fn is_fifo(path: &std::path::Path) -> bool {
    use std::os::unix::fs::FileTypeExt;

    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_fifo())
}

#[cfg(not(unix))]
pub(super) fn is_fifo(_path: &std::path::Path) -> bool {
    false
}
