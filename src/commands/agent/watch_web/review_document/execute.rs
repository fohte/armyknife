use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path as RoutePath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::metadata::{ReviewDocumentKind, ReviewDocumentTarget};
use super::related_issue_titles::IssueTitleLookup;
use super::{
    ReviewDocumentActionRegistry as ActionRegistry, ReviewDocumentEditLock,
    ReviewDocumentEditRequest, ReviewDocumentRoots, ReviewDocumentSummary, ReviewQueueLoader,
    SessionLoader, UnsavedInputCheck, find_review_document, save,
};
use crate::commands::agent::types::Session;
use crate::commands::ai::pr_draft::{ExpectedPullRequestTarget, ExpectedPullRequestTargetMismatch};
pub(super) use crate::shared::human_in_the_loop::ReviewDocumentAction;
use crate::shared::human_in_the_loop::{
    LockGuard, ReviewDocumentActionResult, ReviewDocumentMarker, clear_action_result,
    document_hash, save_action_document_snapshot, save_action_result,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionStatus {
    Running,
    Failed,
    NeedsReview,
    Succeeded,
}

#[derive(Debug, Clone)]
pub(super) struct ActionRecord {
    action: ReviewDocumentAction,
    expected_pr_target: Option<ExpectedPullRequestTarget>,
    path: PathBuf,
    session_cwd: PathBuf,
    summary: ReviewDocumentSummary,
    frontmatter: serde_json::Value,
    body: String,
    status: ActionStatus,
    revision: String,
    retry_started_at: Option<DateTime<Utc>>,
    document_hash: String,
}

pub(super) type ActionExecutor = Arc<
    dyn Fn(ActionRecord) -> Pin<Box<dyn Future<Output = anyhow::Result<String>> + Send>>
        + Send
        + Sync,
>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ReviewDocumentActionRequest {
    id: String,
    revision: String,
    frontmatter: serde_json::Value,
    body: String,
    action: ReviewDocumentAction,
    #[serde(default)]
    expected_pull_request_target: Option<ExpectedPullRequestTarget>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ReviewDocumentActionResponse {
    success: bool,
    revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retryable: Option<bool>,
}

#[derive(Debug)]
pub(super) enum ReviewDocumentActionError {
    Status(StatusCode),
    DraftChanged,
    EditorUnsaved,
}

impl From<StatusCode> for ReviewDocumentActionError {
    fn from(status: StatusCode) -> Self {
        Self::Status(status)
    }
}

impl From<save::ReviewDocumentSaveError> for ReviewDocumentActionError {
    fn from(error: save::ReviewDocumentSaveError) -> Self {
        match error {
            save::ReviewDocumentSaveError::Status(status) => Self::Status(status),
            save::ReviewDocumentSaveError::RevisionConflict => Self::DraftChanged,
            save::ReviewDocumentSaveError::UnsavedEditorInput => Self::EditorUnsaved,
        }
    }
}

impl IntoResponse for ReviewDocumentActionError {
    fn into_response(self) -> Response {
        match self {
            Self::DraftChanged => save::ReviewDocumentSaveError::RevisionConflict.into_response(),
            Self::EditorUnsaved => {
                save::ReviewDocumentSaveError::UnsavedEditorInput.into_response()
            }
            Self::Status(StatusCode::CONFLICT) => (
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "code": "review_action_conflict",
                    "error": "This review action conflicts with the current action state. Wait for it to finish, then retry."
                })),
            )
                .into_response(),
            Self::Status(status) => status.into_response(),
        }
    }
}

pub(super) async fn execute_review_document(
    State((load_session, _, edit_lock, roots, actions, _, _)): State<(
        SessionLoader,
        ReviewQueueLoader,
        ReviewDocumentEditLock,
        ReviewDocumentRoots,
        ActionRegistry,
        IssueTitleLookup,
        super::pull_request_number::PullRequestNumberLookup,
    )>,
    Extension(has_unsaved_input): Extension<UnsavedInputCheck>,
    RoutePath(session_id): RoutePath<String>,
    Json(request): Json<ReviewDocumentActionRequest>,
) -> Result<Json<ReviewDocumentActionResponse>, ReviewDocumentActionError> {
    let finish = save::FinishReview {
        signal: b'1',
        has_unsaved_input,
    };
    let edit_guard = edit_lock.lock().await;
    let key = (session_id.clone(), request.id.clone());
    let existing = actions.lock().await.records.get(&key).cloned();

    let (mut record, revision, retrying) = match existing {
        Some(record) => {
            if record.action != request.action {
                return Err(StatusCode::CONFLICT.into());
            }
            let starts_new_review =
                record.status == ActionStatus::NeedsReview && record.revision != request.revision;
            if record.status == ActionStatus::NeedsReview && !starts_new_review {
                return Ok(Json(ReviewDocumentActionResponse {
                    success: false,
                    revision: record.revision,
                    error: Some(
                        crate::commands::ai::pr_draft::ExpectedPullRequestTargetMismatch
                            .to_string(),
                    ),
                    retryable: Some(false),
                }));
            }
            if !starts_new_review
                && record.expected_pr_target != request.expected_pull_request_target
            {
                return Err(StatusCode::CONFLICT.into());
            }
            if !starts_new_review && !should_run_again(record.status)? {
                return Ok(Json(ReviewDocumentActionResponse {
                    success: true,
                    revision: record.revision,
                    error: None,
                    retryable: None,
                }));
            }
            if starts_new_review {
                let (session, marker) =
                    load_live_review_document(&load_session, &session_id, &request.id)?;
                // Actions read only the kind and target, so the editor ID is not needed.
                let summary = super::summary_for_editor(&marker, None, &roots, &session.cwd);
                validate_action(summary.kind, &summary.target, request.action)?;
                validate_expected_pr_target(request.action, request.expected_pull_request_target)?;
                let frontmatter =
                    approved_frontmatter(summary.kind, request.action, request.frontmatter)?;
                clear_previous_action_result(&marker.path)?;
                let saved_revision = save::save_document_for_session(
                    load_session.clone(),
                    session_id.clone(),
                    ReviewDocumentEditRequest {
                        id: request.id.clone(),
                        revision: request.revision,
                        frontmatter: frontmatter.clone(),
                        body: request.body.clone(),
                    },
                    Some(finish),
                )
                .await?;
                let document_hash = document_hash(&marker.path).map_err(|error| {
                    tracing::warn!(%error, "failed to hash approved review document");
                    StatusCode::INTERNAL_SERVER_ERROR
                })?;
                let updated = ActionRecord {
                    action: request.action,
                    expected_pr_target: request.expected_pull_request_target,
                    path: marker.path,
                    session_cwd: session.cwd.clone(),
                    summary,
                    frontmatter,
                    body: request.body,
                    status: ActionStatus::Running,
                    revision: saved_revision.clone(),
                    retry_started_at: None,
                    document_hash,
                };
                (updated, saved_revision, false)
            } else {
                let retrying = record.status == ActionStatus::Failed;
                let frontmatter =
                    approved_frontmatter(record.summary.kind, request.action, request.frontmatter)?;
                clear_previous_action_result(&record.path)?;
                if same_action_content(
                    &record.frontmatter,
                    &record.body,
                    &frontmatter,
                    &request.body,
                ) {
                    (record.clone(), record.revision.clone(), retrying)
                } else {
                    // The first attempt normally closes the editor and removes its marker, and
                    // saving alone would answer 409 for that instead of 404.
                    load_live_review_document(&load_session, &session_id, &request.id)?;
                    let saved_revision = save::save_document_for_session(
                        load_session.clone(),
                        session_id.clone(),
                        ReviewDocumentEditRequest {
                            id: request.id.clone(),
                            revision: request.revision,
                            frontmatter: frontmatter.clone(),
                            body: request.body.clone(),
                        },
                        Some(finish),
                    )
                    .await?;
                    let updated = ActionRecord {
                        frontmatter,
                        body: request.body,
                        status: ActionStatus::Running,
                        revision: saved_revision.clone(),
                        retry_started_at: None,
                        document_hash: document_hash(&record.path).map_err(|error| {
                            tracing::warn!(%error, "failed to hash approved review document");
                            StatusCode::INTERNAL_SERVER_ERROR
                        })?,
                        ..record
                    };
                    (updated, saved_revision, retrying)
                }
            }
        }
        None => {
            let (session, marker) =
                load_live_review_document(&load_session, &session_id, &request.id)?;
            let summary = super::summary_for_editor(&marker, None, &roots, &session.cwd);
            validate_action(summary.kind, &summary.target, request.action)?;
            validate_expected_pr_target(request.action, request.expected_pull_request_target)?;
            let frontmatter =
                approved_frontmatter(summary.kind, request.action, request.frontmatter)?;
            clear_previous_action_result(&marker.path)?;
            let saved_revision = save::save_document_for_session(
                load_session.clone(),
                session_id.clone(),
                ReviewDocumentEditRequest {
                    id: request.id.clone(),
                    revision: request.revision,
                    frontmatter: frontmatter.clone(),
                    body: request.body.clone(),
                },
                Some(finish),
            )
            .await?;
            let document_hash = document_hash(&marker.path).map_err(|error| {
                tracing::warn!(%error, "failed to hash approved review document");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
            let record = ActionRecord {
                action: request.action,
                expected_pr_target: request.expected_pull_request_target,
                path: marker.path,
                session_cwd: session.cwd.clone(),
                summary,
                frontmatter,
                body: request.body,
                status: ActionStatus::Running,
                revision: saved_revision.clone(),
                retry_started_at: None,
                document_hash,
            };
            (record, saved_revision, false)
        }
    };

    let snapshot_result = std::fs::read_to_string(&record.path).and_then(|approved_document| {
        save_action_document_snapshot(&record.path, &approved_document)
    });
    if let Err(error) = snapshot_result {
        tracing::warn!(%error, "failed to save approved review document snapshot");
        let message = "Could not save the approved review document snapshot.";
        let action_result = ReviewDocumentActionResult::new(
            record.action,
            false,
            message.to_owned(),
            record.document_hash.clone(),
            document_hash(&record.path).ok(),
        );
        save_action_result(&record.path, &action_result).map_err(|error| {
            tracing::error!(%error, "failed to save review document action result");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        record.status = ActionStatus::Failed;
        actions
            .lock()
            .await
            .records
            .insert(key.clone(), record.clone());
        return Ok(Json(ReviewDocumentActionResponse {
            success: false,
            revision,
            error: Some(message.to_owned()),
            retryable: None,
        }));
    }

    if retrying {
        crate::shared::human_in_the_loop::ApprovalManager::new(&record.path)
            .save()
            .map_err(|error| {
                tracing::warn!(%error, "failed to restore review document approval");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
    }
    record.status = ActionStatus::Running;
    actions
        .lock()
        .await
        .records
        .insert(key.clone(), record.clone());
    let executor = actions.lock().await.executor.clone();
    drop(edit_guard);

    let result = async {
        wait_for_review_child_exit(&record.path).await?;
        let mut action_record = record.clone();
        action_record.retry_started_at.get_or_insert_with(Utc::now);
        actions
            .lock()
            .await
            .records
            .insert(key.clone(), action_record.clone());
        executor(action_record).await
    }
    .await;
    let (succeeded, message) = match &result {
        Ok(message) => (true, message.clone()),
        Err(error) => (false, format!("{error:#}")),
    };
    let needs_review = result.as_ref().is_err_and(|error| {
        error
            .downcast_ref::<ExpectedPullRequestTargetMismatch>()
            .is_some()
    });
    let action_result = ReviewDocumentActionResult::new(
        record.action,
        succeeded,
        message.clone(),
        record.document_hash.clone(),
        document_hash(&record.path).ok(),
    );
    if let Err(error) = save_action_result(&record.path, &action_result) {
        tracing::error!(%error, "failed to save review document action result");
    }
    let mut records = actions.lock().await;
    if let Some(current) = records.records.get_mut(&key) {
        current.status = match (result.is_ok(), needs_review) {
            (true, _) => ActionStatus::Succeeded,
            (false, true) => ActionStatus::NeedsReview,
            (false, false) => ActionStatus::Failed,
        };
    }
    match result {
        Ok(_) => Ok(Json(ReviewDocumentActionResponse {
            success: true,
            revision,
            error: None,
            retryable: None,
        })),
        Err(error) => {
            tracing::warn!(%error, "review document action failed");
            Ok(Json(ReviewDocumentActionResponse {
                success: false,
                revision,
                error: Some(error.to_string()),
                retryable: needs_review.then_some(false),
            }))
        }
    }
}

/// Loads the draft an action writes to, which counts as missing once its editor has exited.
fn load_live_review_document(
    load_session: &SessionLoader,
    session_id: &str,
    document_id: &str,
) -> Result<(Session, ReviewDocumentMarker), StatusCode> {
    let session = load_session(session_id)
        .map_err(|error| {
            tracing::warn!(%error, "failed to load session for review document action");
            StatusCode::INTERNAL_SERVER_ERROR
        })?
        .ok_or(StatusCode::NOT_FOUND)?;
    let marker = find_review_document(&session, document_id)
        .filter(|marker| LockGuard::is_locked(&marker.path))
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok((session, marker))
}

fn clear_previous_action_result(document_path: &Path) -> Result<(), StatusCode> {
    clear_action_result(document_path).map_err(|error| {
        tracing::warn!(%error, "failed to clear previous review action result");
        StatusCode::INTERNAL_SERVER_ERROR
    })
}

fn same_action_content(
    saved_frontmatter: &serde_json::Value,
    saved_body: &str,
    request_frontmatter: &serde_json::Value,
    request_body: &str,
) -> bool {
    saved_frontmatter == request_frontmatter && saved_body == request_body
}

async fn wait_for_review_child_exit(path: &Path) -> anyhow::Result<()> {
    tokio::time::timeout(Duration::from_secs(5), async {
        while LockGuard::is_review_child_running(path) {
            // This polls child liveness from the lock file; a parent-directory watcher can detect its removal.
            // ast-grep-ignore: no-polling-timer
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .map_err(|_| anyhow::anyhow!("The review editor did not close in time"))
}

fn validate_action(
    kind: ReviewDocumentKind,
    target: &ReviewDocumentTarget,
    action: ReviewDocumentAction,
) -> Result<(), StatusCode> {
    let valid = matches!(
        (kind, action),
        (
            ReviewDocumentKind::IssueComment,
            ReviewDocumentAction::PostComment
        ) | (ReviewDocumentKind::PrDraft, ReviewDocumentAction::CreatePr)
            | (
                ReviewDocumentKind::ReviewReplies,
                ReviewDocumentAction::PostReplies
            )
            | (
                ReviewDocumentKind::IssueBody,
                ReviewDocumentAction::UpdateIssue
            )
    ) || matches!(
        // A draft with a repository is a new issue; other drafts are plain files.
        (kind, &target.repository, action),
        (
            ReviewDocumentKind::Draft,
            Some(_),
            ReviewDocumentAction::CreateIssue
        )
    );
    if valid {
        Ok(())
    } else {
        Err(StatusCode::BAD_REQUEST)
    }
}

fn validate_expected_pr_target(
    action: ReviewDocumentAction,
    expected_pr_target: Option<ExpectedPullRequestTarget>,
) -> Result<(), StatusCode> {
    if action != ReviewDocumentAction::CreatePr && expected_pr_target.is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(())
}

fn should_run_again(status: ActionStatus) -> Result<bool, StatusCode> {
    match status {
        ActionStatus::Running => Err(StatusCode::CONFLICT),
        ActionStatus::Failed => Ok(true),
        ActionStatus::NeedsReview => Err(StatusCode::CONFLICT),
        ActionStatus::Succeeded => Ok(false),
    }
}

fn approved_frontmatter(
    kind: ReviewDocumentKind,
    action: ReviewDocumentAction,
    mut frontmatter: serde_json::Value,
) -> Result<serde_json::Value, StatusCode> {
    if !frontmatter.is_object() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let root = frontmatter.as_object_mut().ok_or(StatusCode::BAD_REQUEST)?;
    if kind == ReviewDocumentKind::PrDraft {
        let steps = root
            .get_mut("steps")
            .and_then(serde_json::Value::as_object_mut)
            .ok_or(StatusCode::BAD_REQUEST)?;
        steps.insert("submit".to_owned(), serde_json::Value::Bool(true));
    } else if matches!(
        action,
        ReviewDocumentAction::PostComment
            | ReviewDocumentAction::PostReplies
            | ReviewDocumentAction::UpdateIssue
            | ReviewDocumentAction::CreateIssue
    ) {
        root.insert("submit".to_owned(), serde_json::Value::Bool(true));
    }
    Ok(frontmatter)
}

pub(super) async fn run_action(record: &ActionRecord) -> anyhow::Result<String> {
    match record.action {
        ReviewDocumentAction::CreatePr => {
            let target_repo_id = record
                .summary
                .target
                .repository
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("Repository is unavailable"))?;
            crate::commands::ai::pr_draft::submit_draft_for_review(
                record.path.clone(),
                &record.session_cwd,
                target_repo_id,
                record.expected_pr_target,
            )
            .await
        }
        ReviewDocumentAction::PostComment => {
            let (issue_number, repo) = issue_target(record)?;
            crate::commands::gh::issue_agent::commands::push::push_review_document(
                issue_number,
                repo,
                crate::commands::gh::issue_agent::commands::push::ReviewDocumentPushScope::Comment {
                    path: record.path.clone(),
                    retry_started_at: record
                        .retry_started_at
                        .ok_or_else(|| anyhow::anyhow!("Action start time is unavailable"))?,
                },
            )
            .await?;
            Ok("Issue comment posted.".to_owned())
        }
        ReviewDocumentAction::UpdateIssue => {
            let (issue_number, repo) = issue_target(record)?;
            crate::commands::gh::issue_agent::commands::push::push_review_document(
                issue_number,
                repo,
                crate::commands::gh::issue_agent::commands::push::ReviewDocumentPushScope::IssueBody {
                    path: record.path.clone(),
                },
            )
            .await?;
            Ok("Issue body updated.".to_owned())
        }
        ReviewDocumentAction::CreateIssue => {
            let repo = record
                .summary
                .target
                .repository
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("Repository is unavailable"))?;
            crate::commands::gh::issue_agent::commands::push::create_review_document_issue(
                crate::infra::github::GitHubClient::get()?,
                &record.path,
                repo,
            )
            .await
        }
        ReviewDocumentAction::PostReplies => {
            let pr_number = record
                .summary
                .target
                .pull_request_number
                .ok_or_else(|| anyhow::anyhow!("Pull request number is unavailable"))?;
            let repo = record
                .summary
                .target
                .repository
                .clone()
                .ok_or_else(|| anyhow::anyhow!("Repository is unavailable"))?;
            crate::commands::gh::pr_review::push_review_replies(
                pr_number,
                repo,
                record
                    .retry_started_at
                    .ok_or_else(|| anyhow::anyhow!("Action start time is unavailable"))?,
            )
            .await?;
            Ok("Pull request replies posted.".to_owned())
        }
    }
}

fn issue_target(record: &ActionRecord) -> anyhow::Result<(u64, String)> {
    let issue_number = record
        .summary
        .target
        .issue_number
        .and_then(|number| u64::try_from(number).ok())
        .ok_or_else(|| anyhow::anyhow!("Issue number is unavailable"))?;
    let repo = record
        .summary
        .target
        .repository
        .clone()
        .ok_or_else(|| anyhow::anyhow!("Repository is unavailable"))?;
    Ok((issue_number, repo))
}

#[cfg(test)]
mod tests {
    use super::{
        ActionStatus, ReviewDocumentAction, ReviewDocumentActionRequest, approved_frontmatter,
        same_action_content, should_run_again, validate_action,
    };
    use crate::commands::agent::watch_web::review_document::metadata::{
        ReviewDocumentKind, ReviewDocumentTarget,
    };
    use crate::commands::ai::pr_draft::ExpectedPullRequestTarget;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use rstest::rstest;
    use serde_json::json;
    use tempfile::TempDir;

    #[tokio::test]
    async fn identifies_a_stale_draft_action_conflict() {
        let error = super::ReviewDocumentActionError::from(
            super::save::ReviewDocumentSaveError::RevisionConflict,
        );
        let response = error.into_response();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("the error response should have a readable body");
        let payload = serde_json::from_slice::<serde_json::Value>(&body)
            .expect("the error response should be JSON");

        assert_eq!(
            (status, payload),
            (
                StatusCode::CONFLICT,
                json!({
                    "code": "review_document_changed",
                    "error": "This draft changed after it was opened. Refresh the draft and try the action again.",
                }),
            ),
        );
    }

    #[test]
    fn deserializes_the_expected_pull_request_target() {
        let request = serde_json::from_value::<ReviewDocumentActionRequest>(json!({
            "id": "fixture-review",
            "revision": "fixture-revision",
            "frontmatter": { "steps": { "submit": false } },
            "body": "Fixture body",
            "action": "create_pr",
            "expectedPullRequestTarget": { "kind": "existing", "number": 318 },
        }))
        .expect("action request should deserialize");

        assert_eq!(
            (
                request.id,
                request.revision,
                request.frontmatter,
                request.body,
                request.action,
                request.expected_pull_request_target,
            ),
            (
                "fixture-review".to_owned(),
                "fixture-revision".to_owned(),
                json!({ "steps": { "submit": false } }),
                "Fixture body".to_owned(),
                ReviewDocumentAction::CreatePr,
                Some(ExpectedPullRequestTarget::Existing { number: 318 }),
            ),
        );
    }

    #[rstest]
    #[case::issue_comment(
        ReviewDocumentKind::IssueComment,
        None,
        ReviewDocumentAction::PostComment,
        true
    )]
    #[case::pr_draft(
        ReviewDocumentKind::PrDraft,
        None,
        ReviewDocumentAction::CreatePr,
        true
    )]
    #[case::review_replies(
        ReviewDocumentKind::ReviewReplies,
        None,
        ReviewDocumentAction::PostReplies,
        true
    )]
    #[case::issue_body(
        ReviewDocumentKind::IssueBody,
        None,
        ReviewDocumentAction::UpdateIssue,
        true
    )]
    #[case::new_issue_draft(
        ReviewDocumentKind::Draft,
        Some("sample-owner/sample-repo"),
        ReviewDocumentAction::CreateIssue,
        true
    )]
    #[case::plain_file_draft(
        ReviewDocumentKind::Draft,
        None,
        ReviewDocumentAction::CreateIssue,
        false
    )]
    #[case::existing_issue_body(
        ReviewDocumentKind::IssueBody,
        Some("sample-owner/sample-repo"),
        ReviewDocumentAction::CreateIssue,
        false
    )]
    #[case::wrong_kind(
        ReviewDocumentKind::IssueBody,
        None,
        ReviewDocumentAction::PostComment,
        false
    )]
    fn action_matches_only_its_document_kind(
        #[case] kind: ReviewDocumentKind,
        #[case] repository: Option<&str>,
        #[case] action: ReviewDocumentAction,
        #[case] expected_valid: bool,
    ) {
        let target = ReviewDocumentTarget {
            repository: repository.map(str::to_owned),
            ..ReviewDocumentTarget::default()
        };

        assert_eq!(
            validate_action(kind, &target, action),
            if expected_valid {
                Ok(())
            } else {
                Err(StatusCode::BAD_REQUEST)
            },
        );
    }

    #[rstest]
    #[case::running(ActionStatus::Running, Err(StatusCode::CONFLICT))]
    #[case::failed(ActionStatus::Failed, Ok(true))]
    #[case::needs_review(ActionStatus::NeedsReview, Err(StatusCode::CONFLICT))]
    #[case::succeeded(ActionStatus::Succeeded, Ok(false))]
    fn action_retry_runs_only_after_a_failed_attempt(
        #[case] status: ActionStatus,
        #[case] expected: Result<bool, StatusCode>,
    ) {
        assert_eq!(should_run_again(status), expected);
    }

    #[rstest]
    #[case::same_content(json!({ "submit": true }), "Example body", true)]
    #[case::changed_frontmatter(json!({ "submit": false }), "Example body", false)]
    #[case::changed_body(json!({ "submit": true }), "Updated body", false)]
    fn failed_action_retry_reuses_only_the_saved_content(
        #[case] frontmatter: serde_json::Value,
        #[case] body: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(
            same_action_content(
                &json!({ "submit": true }),
                "Example body",
                &frontmatter,
                body,
            ),
            expected,
        );
    }

    #[rstest]
    #[case::pr_draft(
        ReviewDocumentKind::PrDraft,
        ReviewDocumentAction::CreatePr,
        json!({
            "title": "Example title",
            "steps": { "ready-for-translation": false, "submit": false }
        }),
        json!({
            "title": "Example title",
            "steps": { "ready-for-translation": false, "submit": true }
        })
    )]
    #[case::issue_comment(
        ReviewDocumentKind::IssueComment,
        ReviewDocumentAction::PostComment,
        json!({ "submit": false }),
        json!({ "submit": true })
    )]
    #[case::new_issue(
        ReviewDocumentKind::Draft,
        ReviewDocumentAction::CreateIssue,
        json!({ "title": "Example title", "submit": false }),
        json!({ "title": "Example title", "submit": true })
    )]
    fn direct_action_marks_the_document_approved(
        #[case] kind: ReviewDocumentKind,
        #[case] action: ReviewDocumentAction,
        #[case] frontmatter: serde_json::Value,
        #[case] expected: serde_json::Value,
    ) {
        assert_eq!(
            approved_frontmatter(kind, action, frontmatter),
            Ok(expected),
        );
    }

    #[tokio::test]
    async fn review_launcher_lock_does_not_block_the_review_child_wait() {
        use crate::shared::human_in_the_loop::LockGuard;

        let directory = TempDir::new().expect("fixture directory should exist");
        let path = directory.path().join("draft.md");
        std::fs::write(&path, "Fixture draft").expect("fixture draft should be written");
        let lock = LockGuard::acquire(&path).expect("review lock should be acquired");
        let result = super::wait_for_review_child_exit(&path)
            .await
            .map_err(|error| error.to_string());
        let parent_lock_remains = LockGuard::is_locked(&path);

        assert_eq!((result, parent_lock_remains), (Ok(()), true));
        drop(lock);
    }
}
