use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::extract::{DefaultBodyLimit, Path as RoutePath, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::commands::agent::store;
use crate::commands::agent::types::Session;
#[cfg(test)]
use crate::shared::human_in_the_loop::ReviewDocumentOperationLock;
use crate::shared::human_in_the_loop::{
    LockGuard, ReviewDocumentMarker, UnsavedInput, editor_unsaved_input, finish_ack_fifo_path,
    finish_request_fifo_path, review_document_marker,
};

mod approved_document;
mod displayable;
mod execute;
mod metadata;
mod pull_request_number;
mod related_issue_titles;
mod save;
use displayable::{displayable_markers, load_error_status};
use metadata::{
    ReviewDocumentKind, ReviewDocumentRoots, ReviewDocumentSummary, ReviewDocumentTarget, classify,
    summarize,
};
use pull_request_number::{
    PullRequestNumberLookup, github_open_pull_request_number_lookup,
    lookup_open_pull_request_numbers,
};
use related_issue_titles::{
    IssueTitleLookup, github_issue_title_lookup, lookup_issue_titles_with_timeout,
};

type SessionLoader = Arc<dyn Fn(&str) -> anyhow::Result<Option<Session>> + Send + Sync>;
type ReviewDocumentEditLock = Arc<tokio::sync::Mutex<()>>;
type ReviewDocumentActionRegistry = Arc<tokio::sync::Mutex<ReviewDocumentActionRegistryState>>;
type UnsavedInputCheck = Arc<dyn Fn(&std::path::Path) -> UnsavedInput + Send + Sync>;

struct ReviewDocumentActionRegistryState {
    records: HashMap<(String, String), execute::ActionRecord>,
    executor: execute::ActionExecutor,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReviewDocumentResponse {
    revision: String,
    frontmatter: serde_json::Value,
    body: String,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    related_issue_titles: HashMap<String, String>,
    #[serde(flatten)]
    summary: ReviewDocumentSummary,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewDocumentEditRequest {
    id: String,
    revision: String,
    frontmatter: serde_json::Value,
    body: String,
    /// Ends the review even if the editor does not answer. Unused by Save.
    #[serde(default)]
    discard_unresponsive_editor: bool,
}

#[derive(Serialize)]
struct ReviewDocumentSaved {
    success: bool,
    revision: String,
}

pub(super) fn router() -> Router {
    router_with_dependencies(
        store::load_session,
        ReviewDocumentRoots::default(),
        github_issue_title_lookup(),
        github_open_pull_request_number_lookup(),
    )
}

#[cfg(test)]
fn router_with_session_loader(
    load_session: impl Fn(&str) -> anyhow::Result<Option<Session>> + Send + Sync + 'static,
) -> Router {
    router_with_dependencies(
        load_session,
        ReviewDocumentRoots::default(),
        no_issue_title_lookup(),
        pull_request_number::no_pull_request_number_lookup(),
    )
}

#[cfg(test)]
fn router_with_path_roots_and_pr_number_lookup(
    load_session: impl Fn(&str) -> anyhow::Result<Option<Session>> + Send + Sync + 'static,
    roots: ReviewDocumentRoots,
    pull_request_number_lookup: PullRequestNumberLookup,
) -> Router {
    router_with_dependencies(
        load_session,
        roots,
        no_issue_title_lookup(),
        pull_request_number_lookup,
    )
}

#[cfg(test)]
fn no_issue_title_lookup() -> IssueTitleLookup {
    Arc::new(|_, _, _| Box::pin(async { anyhow::bail!("lookup disabled in test") }))
}

fn router_with_dependencies(
    load_session: impl Fn(&str) -> anyhow::Result<Option<Session>> + Send + Sync + 'static,
    roots: ReviewDocumentRoots,
    issue_title_lookup: IssueTitleLookup,
    pull_request_number_lookup: PullRequestNumberLookup,
) -> Router {
    router_with_action_executor(
        load_session,
        roots,
        Arc::new(|session_id, record| {
            Box::pin(async move { execute::run_action(&session_id, &record).await })
        }),
        issue_title_lookup,
        pull_request_number_lookup,
        Arc::new(editor_unsaved_input),
    )
}

#[cfg(test)]
fn router_with_injected_action_executor(
    load_session: impl Fn(&str) -> anyhow::Result<Option<Session>> + Send + Sync + 'static,
    roots: ReviewDocumentRoots,
    executor: execute::ActionExecutor,
) -> Router {
    router_with_action_executor(
        load_session,
        roots,
        executor,
        no_issue_title_lookup(),
        pull_request_number::no_pull_request_number_lookup(),
        Arc::new(editor_unsaved_input),
    )
}

fn router_with_action_executor(
    load_session: impl Fn(&str) -> anyhow::Result<Option<Session>> + Send + Sync + 'static,
    roots: ReviewDocumentRoots,
    executor: execute::ActionExecutor,
    issue_title_lookup: IssueTitleLookup,
    pull_request_number_lookup: PullRequestNumberLookup,
    unsaved_input: UnsavedInputCheck,
) -> Router {
    Router::new()
        .route("/sessions/{id}/review-documents", get(get_review_documents))
        .route(
            "/sessions/{id}/review-documents/{document_id}",
            get(get_review_document_by_id),
        )
        .route(
            "/sessions/{id}/review-documents/{document_id}/save",
            post(save_review_document_by_id),
        )
        .route(
            "/sessions/{id}/review-documents/{document_id}/finish",
            post(finish_review_document_by_id),
        )
        .route(
            "/sessions/{id}/review-document/save",
            post(save_review_document),
        )
        .route(
            "/sessions/{id}/review-document/finish",
            post(finish_review_document),
        )
        .route(
            "/sessions/{id}/review-document/action",
            post(execute::execute_review_document),
        )
        .layer(DefaultBodyLimit::max(10 * 1024 * 1024))
        .layer(Extension(unsaved_input))
        .with_state((
            Arc::new(load_session) as SessionLoader,
            Arc::new(tokio::sync::Mutex::new(())) as ReviewDocumentEditLock,
            roots,
            Arc::new(tokio::sync::Mutex::new(ReviewDocumentActionRegistryState {
                records: HashMap::new(),
                executor,
            })) as ReviewDocumentActionRegistry,
            issue_title_lookup,
            pull_request_number_lookup,
        ))
}

async fn get_review_documents(
    State((load_session, _, roots, _, _, pull_request_number_lookup)): State<(
        SessionLoader,
        ReviewDocumentEditLock,
        ReviewDocumentRoots,
        ReviewDocumentActionRegistry,
        IssueTitleLookup,
        PullRequestNumberLookup,
    )>,
    RoutePath(session_id): RoutePath<String>,
) -> Result<Json<Vec<ReviewDocumentSummary>>, StatusCode> {
    let documents = tokio::task::spawn_blocking(move || {
        let session = match load_session(&session_id) {
            Ok(Some(session)) => session,
            Ok(None) => return Ok(None),
            Err(error) => {
                tracing::warn!(%error, "failed to load session for review document list");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        };
        let summaries = displayable_markers(&session)
            .iter()
            .map(|marker| summary_for_marker(marker, &roots, &session.cwd))
            .collect::<Vec<_>>();
        Ok(Some(summaries))
    })
    .await
    .map_err(|error| {
        tracing::error!(%error, "review document list task failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })??;

    let documents = documents.ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(
        lookup_open_pull_request_numbers(documents, pull_request_number_lookup).await,
    ))
}

async fn get_review_document_by_id(
    State((load_session, _, roots, _, issue_title_lookup, _)): State<(
        SessionLoader,
        ReviewDocumentEditLock,
        ReviewDocumentRoots,
        ReviewDocumentActionRegistry,
        IssueTitleLookup,
        PullRequestNumberLookup,
    )>,
    RoutePath((session_id, document_id)): RoutePath<(String, String)>,
) -> Result<Json<ReviewDocumentResponse>, StatusCode> {
    let response = tokio::task::spawn_blocking(move || {
        let session = load_session(&session_id)
            .map_err(|error| {
                tracing::warn!(%error, "failed to load session for review document");
                StatusCode::INTERNAL_SERVER_ERROR
            })?
            .ok_or(StatusCode::NOT_FOUND)?;
        let Some(marker) = find_review_document(&session, &document_id) else {
            return Err(StatusCode::NOT_FOUND);
        };
        let summary = summary_for_marker(&marker, &roots, &session.cwd);
        load_review_document(&marker, summary).map_err(|error| {
            tracing::warn!(%error, "failed to read review document");
            load_error_status(&error)
        })
    })
    .await
    .map_err(|error| {
        tracing::error!(%error, "review document task failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })??;

    let mut response = response;
    response.related_issue_titles =
        lookup_issue_titles_with_timeout(&response.frontmatter, issue_title_lookup).await;
    Ok(Json(response))
}

async fn save_review_document(
    State((load_session, edit_lock, _, _, _, _)): State<(
        SessionLoader,
        ReviewDocumentEditLock,
        ReviewDocumentRoots,
        ReviewDocumentActionRegistry,
        IssueTitleLookup,
        PullRequestNumberLookup,
    )>,
    RoutePath(session_id): RoutePath<String>,
    axum::Json(request): axum::Json<ReviewDocumentEditRequest>,
) -> Result<axum::Json<ReviewDocumentSaved>, save::ReviewDocumentSaveError> {
    let _edit_guard = edit_lock.lock().await;
    let revision = save::save_document_for_session(load_session, session_id, request, None).await?;
    Ok(axum::Json(ReviewDocumentSaved {
        success: true,
        revision,
    }))
}

async fn finish_review_document(
    State((load_session, edit_lock, _, _, _, _)): State<(
        SessionLoader,
        ReviewDocumentEditLock,
        ReviewDocumentRoots,
        ReviewDocumentActionRegistry,
        IssueTitleLookup,
        PullRequestNumberLookup,
    )>,
    Extension(unsaved_input): Extension<UnsavedInputCheck>,
    RoutePath(session_id): RoutePath<String>,
    axum::Json(request): axum::Json<ReviewDocumentEditRequest>,
) -> Result<axum::Json<ReviewDocumentSaved>, save::ReviewDocumentSaveError> {
    let _edit_guard = edit_lock.lock().await;
    let finish = save::FinishReview {
        signal: b'0',
        unsaved_input,
    };
    let revision =
        save::save_document_for_session(load_session, session_id, request, Some(finish)).await?;
    Ok(axum::Json(ReviewDocumentSaved {
        success: true,
        revision,
    }))
}

async fn save_review_document_by_id(
    State((load_session, edit_lock, _, _, _, _)): State<(
        SessionLoader,
        ReviewDocumentEditLock,
        ReviewDocumentRoots,
        ReviewDocumentActionRegistry,
        IssueTitleLookup,
        PullRequestNumberLookup,
    )>,
    RoutePath((session_id, document_id)): RoutePath<(String, String)>,
    axum::Json(request): axum::Json<ReviewDocumentEditRequest>,
) -> Result<axum::Json<ReviewDocumentSaved>, save::ReviewDocumentSaveError> {
    save_review_document_for_id(
        load_session,
        edit_lock,
        session_id,
        document_id,
        request,
        None,
    )
    .await
}

async fn finish_review_document_by_id(
    State((load_session, edit_lock, _, _, _, _)): State<(
        SessionLoader,
        ReviewDocumentEditLock,
        ReviewDocumentRoots,
        ReviewDocumentActionRegistry,
        IssueTitleLookup,
        PullRequestNumberLookup,
    )>,
    Extension(unsaved_input): Extension<UnsavedInputCheck>,
    RoutePath((session_id, document_id)): RoutePath<(String, String)>,
    axum::Json(request): axum::Json<ReviewDocumentEditRequest>,
) -> Result<axum::Json<ReviewDocumentSaved>, save::ReviewDocumentSaveError> {
    save_review_document_for_id(
        load_session,
        edit_lock,
        session_id,
        document_id,
        request,
        Some(save::FinishReview {
            signal: b'0',
            unsaved_input,
        }),
    )
    .await
}

async fn save_review_document_for_id(
    load_session: SessionLoader,
    edit_lock: ReviewDocumentEditLock,
    session_id: String,
    document_id: String,
    request: ReviewDocumentEditRequest,
    finish: Option<save::FinishReview>,
) -> Result<axum::Json<ReviewDocumentSaved>, save::ReviewDocumentSaveError> {
    if request.id != document_id {
        return Err(StatusCode::CONFLICT.into());
    }
    let _edit_guard = edit_lock.lock().await;
    let revision =
        save::save_document_for_session(load_session, session_id, request, finish).await?;
    Ok(axum::Json(ReviewDocumentSaved {
        success: true,
        revision,
    }))
}

/// An open draft as the session list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct OpenReviewDocument {
    pub(super) id: String,
    kind: ReviewDocumentKind,
    target: ReviewDocumentTarget,
    /// When the review started. Legacy markers do not record it.
    #[serde(skip)]
    pub(super) since: Option<DateTime<Utc>>,
}

/// Each session's open drafts, oldest first.
pub(super) fn open_review_documents(
    sessions: &[Session],
) -> HashMap<String, Vec<OpenReviewDocument>> {
    let roots = ReviewDocumentRoots::default();
    sessions
        .iter()
        .filter_map(|session| {
            let documents = displayable_markers(session)
                .into_iter()
                .map(|marker| {
                    let (kind, target) = classify(&marker.path, &roots, &session.cwd);
                    OpenReviewDocument {
                        since: i64::try_from(marker.started_at)
                            .ok()
                            .filter(|nanos| *nanos > 0)
                            .map(DateTime::from_timestamp_nanos),
                        id: marker.id,
                        kind,
                        target,
                    }
                })
                .collect::<Vec<_>>();
            (!documents.is_empty()).then(|| (session.session_id.clone(), documents))
        })
        .collect()
}

fn review_document_markers(session: &Session) -> Vec<ReviewDocumentMarker> {
    let mut markers = session
        .pending_human_review_ids
        .iter()
        .filter_map(|review_id| review_document_marker(review_id))
        .collect::<Vec<_>>();
    markers.sort_by(|left, right| {
        left.started_at
            .cmp(&right.started_at)
            .then_with(|| left.id.cmp(&right.id))
    });
    markers
}

fn summary_for_marker(
    marker: &ReviewDocumentMarker,
    roots: &ReviewDocumentRoots,
    session_cwd: &std::path::Path,
) -> ReviewDocumentSummary {
    // Not limited to the editor in the floating pane: hidden editors keep running.
    let can_save = LockGuard::is_locked(&marker.path)
        && save::is_fifo(&finish_request_fifo_path(&marker.path));
    let can_finish = can_save && save::is_fifo(&finish_ack_fifo_path(&marker.path));
    summarize(roots, marker, session_cwd, can_save, can_finish)
}

fn find_review_document(session: &Session, id: &str) -> Option<ReviewDocumentMarker> {
    review_document_markers(session)
        .into_iter()
        .find(|marker| marker.id == id)
}

fn load_review_document(
    marker: &ReviewDocumentMarker,
    summary: ReviewDocumentSummary,
) -> anyhow::Result<ReviewDocumentResponse> {
    let content = std::fs::read_to_string(&marker.path)?;
    let revision = review_document_revision(content.as_bytes());
    let (frontmatter, body) = match crate::shared::yaml_frontmatter::split_frontmatter(&content) {
        Some((_, yaml, body_offset)) => (
            serde_json::to_value(serde_yaml::from_str::<serde_yaml::Value>(yaml)?)?,
            content[body_offset..].to_owned(),
        ),
        None => (serde_json::Value::Null, content),
    };

    Ok(ReviewDocumentResponse {
        revision,
        frontmatter,
        body,
        related_issue_titles: HashMap::new(),
        summary,
    })
}

fn review_document_revision(content: &[u8]) -> String {
    crate::shared::hex::encode(&Sha256::digest(content))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use axum::body::{Body, Bytes, to_bytes};
    use axum::http::{Request, StatusCode};
    use chrono::Utc;
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;
    use tower::ServiceExt;

    use crate::commands::agent::types::{Engine, Session, SessionStatus};
    use crate::shared::human_in_the_loop::{
        ApprovalManager, LockGuard, ReviewDocumentActionOutcome,
    };

    use super::metadata::{ReviewDocumentKind, ReviewDocumentTarget};
    use super::pull_request_number::{PullRequestNumberLookup, no_pull_request_number_lookup};
    use super::related_issue_titles::IssueTitleLookup;
    use super::{
        ReviewDocumentOperationLock, ReviewDocumentResponse, ReviewDocumentRoots,
        ReviewDocumentSummary, UnsavedInput, finish_ack_fifo_path, finish_request_fifo_path,
        no_issue_title_lookup, open_review_documents, review_document_revision,
        router_with_action_executor, router_with_dependencies,
        router_with_injected_action_executor, router_with_path_roots_and_pr_number_lookup,
        router_with_session_loader,
    };

    #[test]
    fn serializes_related_issue_titles_for_the_review_preview() {
        let response = ReviewDocumentResponse {
            revision: "fixture-revision".to_owned(),
            frontmatter: serde_json::json!({
                "parentIssue": "sample-owner/sample-repo#42",
            }),
            body: "Sample issue body.".to_owned(),
            related_issue_titles: HashMap::from([(
                "sample-owner/sample-repo#42".to_owned(),
                "Sample parent issue".to_owned(),
            )]),
            summary: ReviewDocumentSummary {
                id: "fixture-review".to_owned(),
                kind: ReviewDocumentKind::Draft,
                target: ReviewDocumentTarget::default(),
                started_at: None,
                can_save: false,
                can_finish: false,
            },
        };

        assert_eq!(
            serde_json::to_value(response).expect("response should serialize"),
            serde_json::json!({
                "id": "fixture-review",
                "revision": "fixture-revision",
                "frontmatter": {
                    "parentIssue": "sample-owner/sample-repo#42",
                },
                "body": "Sample issue body.",
                "relatedIssueTitles": {
                    "sample-owner/sample-repo#42": "Sample parent issue",
                },
                "kind": "draft",
                "target": {},
                "canSave": false,
                "canFinish": false,
            }),
        );
    }

    fn read_fifo_signal_or_pending(
        reader: &mut std::fs::File,
        signal: &mut [u8],
    ) -> std::io::Result<usize> {
        use std::io::Read;

        reader.read(signal).or_else(|error| {
            if error.kind() == std::io::ErrorKind::WouldBlock {
                Ok(0)
            } else {
                Err(error)
            }
        })
    }

    fn current_revision(path: &Path) -> String {
        let content = std::fs::read(path).expect("fixture document should be readable");
        review_document_revision(&content)
    }

    async fn wait_for_file(path: &Path, timeout: Duration) -> bool {
        let started_at = std::time::Instant::now();
        while !path.exists() {
            if started_at.elapsed() >= timeout {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        true
    }

    struct TestWorkerGuard {
        child: std::process::Child,
        process_group: libc::pid_t,
        finished: bool,
    }

    impl TestWorkerGuard {
        fn new(child: std::process::Child) -> Self {
            let process_group = child.id() as libc::pid_t;
            Self {
                child,
                process_group,
                finished: false,
            }
        }

        fn terminate(&mut self) {
            // SAFETY: the worker owns a dedicated process group for this test.
            let _ = unsafe { libc::kill(-self.process_group, libc::SIGKILL) };
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.finished = true;
        }

        fn mark_finished(&mut self) {
            self.finished = true;
        }
    }

    impl Drop for TestWorkerGuard {
        fn drop(&mut self) {
            if !self.finished {
                self.terminate();
            }
        }
    }

    fn terminate_test_worker(worker: &mut TestWorkerGuard) {
        worker.terminate();
    }

    async fn wait_for_test_worker(worker: &mut TestWorkerGuard) -> bool {
        let started_at = std::time::Instant::now();
        loop {
            if let Some(status) = worker
                .child
                .try_wait()
                .expect("test worker should be inspectable")
            {
                if status.success() {
                    worker.mark_finished();
                    return true;
                }
                worker.terminate();
                return false;
            }
            if started_at.elapsed() >= Duration::from_secs(15) {
                terminate_test_worker(worker);
                return false;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    struct ActiveReviewDocument {
        temp_dir: TempDir,
        document_path: PathBuf,
        session: Session,
        _review_lock: LockGuard,
    }

    fn review_marker(id: &str, path: &std::path::Path, started_at: u128) -> String {
        format!("{id}\0v2\0{started_at}\0{}\0", path.display())
    }

    fn session_with_review(path: &std::path::Path) -> Session {
        Session {
            launch_id: None,
            session_id: "fixture-session".to_string(),
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: BTreeSet::from([review_marker("fixture-review", path, 1)]),
            cwd: PathBuf::from("/fixture/workspace"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: SessionStatus::Stopped,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: None,
            vibe_enabled: false,
            launched_with_vibe: false,
            work_type_pinned: false,
            child_launch: Default::default(),
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[cfg(unix)]
    fn create_fixture_fifo(path: &std::path::Path) {
        let fifo_name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
            .expect("fixture FIFO path should not contain NUL");
        // SAFETY: The path is inside this test's temporary directory.
        let result = unsafe { libc::mkfifo(fifo_name.as_ptr(), 0o600) };
        assert_eq!(result, 0, "fixture FIFO should be created");
    }

    /// Creates a draft with the FIFOs that a running review keeps next to it.
    fn create_review_files(path: &Path, body: &str) {
        std::fs::write(path, body).expect("fixture document should be written");
        #[cfg(unix)]
        {
            create_fixture_fifo(&finish_request_fifo_path(path));
            create_fixture_fifo(&finish_ack_fifo_path(path));
        }
    }

    fn add_live_review(session: &mut Session, path: &Path, id: &str, body: &str) -> LockGuard {
        create_review_files(path, body);
        session
            .pending_human_review_ids
            .insert(review_marker(id, path, 2));
        LockGuard::acquire(path).expect("fixture review lock should be acquired")
    }

    /// A draft whose editor was killed: the FIFOs stay behind without a lock.
    #[fixture]
    fn exited_review_document() -> (TempDir, PathBuf, Session) {
        let temp_dir = TempDir::new().expect("fixture directory should be created");
        let document_path = temp_dir.path().join("fixture-document.md");
        create_review_files(&document_path, "Original body.");
        // A marker without a lock stays listed only while the process that added it runs.
        let process_id = std::process::id().to_string();
        let process_started_at = crate::infra::process::process_start_time(std::process::id())
            .expect("test process start time should be available");
        let review_id = [
            "fixture-review",
            "v3",
            "1",
            &document_path.display().to_string(),
            "",
            process_id.as_str(),
            process_started_at.as_str(),
        ]
        .join("\0");
        let mut session = session_with_review(&document_path);
        session.pending_human_review_ids = BTreeSet::from([review_id]);
        (temp_dir, document_path, session)
    }

    #[fixture]
    fn active_review_document() -> ActiveReviewDocument {
        let temp_dir = TempDir::new().expect("fixture directory should be created");
        let document_path = temp_dir.path().join("fixture-document.md");
        create_review_files(&document_path, "Original body.");
        let session = session_with_review(&document_path);
        let review_lock =
            LockGuard::acquire(&document_path).expect("fixture review lock should be acquired");

        ActiveReviewDocument {
            temp_dir,
            document_path,
            session,
            _review_lock: review_lock,
        }
    }

    /// A running review of a PR draft, the kind of document that accepts `create_pr`.
    #[cfg(unix)]
    #[fixture]
    fn running_pr_draft() -> (TempDir, ReviewDocumentRoots, PathBuf, Session, LockGuard) {
        crate::shared::testing::init_approval_dir();
        let temp_dir = TempDir::new().expect("fixture directory should be created");
        let roots = ReviewDocumentRoots {
            pr_draft: temp_dir.path().join("pr-body-draft"),
            issue_agent: temp_dir.path().join("gh-issue-agent"),
            pr_review: temp_dir.path().join("gh-pr-review"),
        };
        let document_path = roots.pr_draft.join("owner/repository/topic.md");
        std::fs::create_dir_all(document_path.parent().expect("document has a parent"))
            .expect("document directory should be created");
        create_review_files(&document_path, "Fixture draft.");
        let review_lock =
            LockGuard::acquire(&document_path).expect("review lock should be acquired");
        let mut session = session_with_review(&document_path);
        session.cwd = temp_dir.path().to_path_buf();
        (temp_dir, roots, document_path, session, review_lock)
    }

    #[tokio::test]
    async fn returns_the_review_document_frontmatter_and_markdown_body() {
        let temp_dir = TempDir::new().expect("fixture directory should be created");
        let document_path = temp_dir.path().join("fixture-document.md");
        std::fs::write(
            &document_path,
            indoc! {"
                ---
                summary: Fixture summary
                enabled: true
                labels:
                  - first
                  - second
                settings:
                  retries: 2
                  enabled: false
                ---
                ## Overview

                Fixture body.
            "},
        )
        .expect("fixture document should be written");
        let session = session_with_review(&document_path);
        let _review_lock =
            LockGuard::acquire(&document_path).expect("fixture review lock should be acquired");
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let response = app
            .oneshot(
                Request::get(
                    "/sessions/fixture-session/review-documents/fixture-review?path=/client/supplied.md",
                )
                .body(Body::empty())
                .expect("request should be valid"),
            )
            .await
            .expect("request should complete");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be read");

        assert_eq!(
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body)
                    .expect("response should be JSON"),
            ),
            (
                StatusCode::OK,
                serde_json::json!({
                    "id": "fixture-review",
                    "revision": current_revision(&document_path),
                    "frontmatter": {
                        "summary": "Fixture summary",
                        "enabled": true,
                        "labels": ["first", "second"],
                        "settings": {
                            "retries": 2,
                            "enabled": false,
                        },
                    },
                    "body": indoc! {"
                        ## Overview

                        Fixture body.
                    "},
                    "kind": "draft",
                    "target": { "path": "fixture-document.md" },
                    "canSave": false,
                    "canFinish": false,
                }),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn includes_related_issue_titles_in_document_get_responses(
        active_review_document: ActiveReviewDocument,
    ) {
        let document_path = &active_review_document.document_path;
        std::fs::write(
            document_path,
            indoc! {"
                ---
                parentIssue: sample-owner/sample-repo#42
                subIssues:
                  - sample-owner/sample-repo#43
                ---
                Fixture issue body.
            "},
        )
        .expect("fixture issue document should be writable");
        let session = active_review_document.session.clone();
        let issue_title_lookup: IssueTitleLookup = Arc::new(|owner, repository, number| {
            Box::pin(async move {
                match (owner.as_str(), repository.as_str(), number) {
                    ("sample-owner", "sample-repo", 42) => Ok("Sample parent title".to_owned()),
                    ("sample-owner", "sample-repo", 43) => Ok("Sample sub-issue title".to_owned()),
                    _ => anyhow::bail!("unexpected issue reference"),
                }
            })
        });
        let app = router_with_dependencies(
            move |_| Ok(Some(session.clone())),
            ReviewDocumentRoots::default(),
            issue_title_lookup,
            no_pull_request_number_lookup(),
        );
        let response = app
            .oneshot(
                Request::get("/sessions/fixture-session/review-documents/fixture-review")
                    .body(Body::empty())
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be readable");

        assert_eq!(
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body)
                    .expect("response should be JSON"),
            ),
            (
                StatusCode::OK,
                serde_json::json!({
                    "id": "fixture-review",
                    "revision": current_revision(document_path),
                    "frontmatter": {
                        "parentIssue": "sample-owner/sample-repo#42",
                        "subIssues": ["sample-owner/sample-repo#43"],
                    },
                    "body": "Fixture issue body.\n",
                    "relatedIssueTitles": {
                        "sample-owner/sample-repo#42": "Sample parent title",
                        "sample-owner/sample-repo#43": "Sample sub-issue title",
                    },
                    "kind": "draft",
                    "target": { "path": "fixture-document.md" },
                    "canSave": true,
                    "canFinish": true,
                }),
            ),
        );
    }

    #[tokio::test]
    async fn lists_typed_documents_with_their_targets_through_the_review_api() {
        let temp_dir = TempDir::new().expect("fixture directory should be created");
        let roots = ReviewDocumentRoots {
            pr_draft: temp_dir.path().join("pr-body-draft"),
            issue_agent: temp_dir.path().join("gh-issue-agent"),
            pr_review: temp_dir.path().join("gh-pr-review"),
        };
        #[cfg(unix)]
        let pr_draft_root = {
            use std::os::unix::fs::symlink;

            let actual_root = temp_dir.path().join("actual-pr-body-draft");
            std::fs::create_dir_all(&actual_root).expect("actual draft root should be created");
            symlink(&actual_root, &roots.pr_draft).expect("draft root symlink should be created");
            actual_root
        };
        #[cfg(not(unix))]
        let pr_draft_root = roots.pr_draft.clone();
        let pr_draft_path = pr_draft_root.join("sample-owner/sample-repo/feature/example.md");
        let issue_path = roots
            .issue_agent
            .join("sample-owner/sample-repo/7319/issue.md");
        let comment_path = roots
            .issue_agent
            .join("sample-owner/sample-repo/7319/comments/new_reply.md");
        let existing_comment_path = roots
            .issue_agent
            .join("sample-owner/sample-repo/7319/comments/001_comment_88600.md");
        let legacy_issue_path = roots
            .issue_agent
            .join("sample-owner/sample-repo/5843/issue.md");
        let legacy_metadata_path = legacy_issue_path
            .parent()
            .expect("legacy issue should have a parent")
            .join("metadata.json");
        let legacy_comment_path = roots
            .issue_agent
            .join("sample-owner/sample-repo/5843/comments/002_comment_88601.md");
        let new_issue_path = roots
            .issue_agent
            .join("sample-owner/sample-repo/new/issue.md");
        let second_new_issue_path = roots
            .issue_agent
            .join("sample-owner/sample-repo/new-retry-limit/issue.md");
        let replies_path = roots
            .pr_review
            .join("sample-owner/sample-repo/8462/threads.md");
        let generic_path = temp_dir.path().join("docs/retry-plan.md");
        for (path, contents) in [
            (
                pr_draft_path.as_path(),
                indoc! {"
                    ---
                    title: Sample pull request
                    ---
                    Body.
                "},
            ),
            (
                issue_path.as_path(),
                indoc! {"
                    ---
                    title: Sample issue
                    readonly:
                      number: 7319
                    ---
                    Body.
                "},
            ),
            (comment_path.as_path(), "Comment body."),
            (existing_comment_path.as_path(), "Existing comment body."),
            (legacy_issue_path.as_path(), "Legacy issue body."),
            (
                legacy_metadata_path.as_path(),
                indoc! {r#"
                    {
                      "number": 5843,
                      "title": "Legacy sample issue",
                      "state": "OPEN",
                      "labels": [],
                      "assignees": [],
                      "milestone": null,
                      "author": "sample-author",
                      "createdAt": "2026-01-01T00:00:00Z",
                      "updatedAt": "2026-01-02T00:00:00Z"
                    }
                "#},
            ),
            (legacy_comment_path.as_path(), "Legacy comment body."),
            (
                new_issue_path.as_path(),
                indoc! {"
                    ---
                    title: New issue
                    ---
                    Body.
                "},
            ),
            (
                second_new_issue_path.as_path(),
                indoc! {"
                    ---
                    title: Second new issue
                    ---
                    Body.
                "},
            ),
            (
                replies_path.as_path(),
                indoc! {r#"
                    ---
                    pr: 8462
                    repo: sample-owner/sample-repo
                    pulled_at: 2026-01-15T10:00:00Z
                    ---

                    <!-- reviews -->
                    <!-- /reviews -->

                    <!-- thread: RT_sample path: src/lib.rs:7 -->
                    - [ ] resolve
                    <!-- diff -->
                    ```diff
                    @@ -1 +1 @@
                    -old
                    +new
                    ```
                    <!-- /diff -->
                    <!-- comment: @reviewer 2026-01-15T10:30:00Z -->
                    Sample comment.
                    <!-- /comment -->
                "#},
            ),
            (generic_path.as_path(), "Generic body."),
        ] {
            std::fs::create_dir_all(path.parent().expect("fixture file should have a parent"))
                .expect("fixture directory should be created");
            std::fs::write(path, contents).expect("fixture document should be written");
        }
        let _review_locks = [
            &pr_draft_path,
            &issue_path,
            &comment_path,
            &existing_comment_path,
            &legacy_issue_path,
            &legacy_comment_path,
            &new_issue_path,
            &second_new_issue_path,
            &replies_path,
            &generic_path,
        ]
        .into_iter()
        .map(|path| LockGuard::acquire(path).expect("review lock should be acquired"))
        .collect::<Vec<_>>();

        let mut session = session_with_review(&generic_path);
        session.cwd = temp_dir.path().to_path_buf();
        session.pending_human_review_ids.clear();
        for (id, path, started_at) in [
            ("pr-draft", &pr_draft_path, 1),
            ("issue-body", &issue_path, 2),
            ("issue-comment", &comment_path, 3),
            ("existing-issue-comment", &existing_comment_path, 4),
            ("legacy-issue-body", &legacy_issue_path, 5),
            ("legacy-issue-comment", &legacy_comment_path, 6),
            ("new-issue", &new_issue_path, 7),
            ("second-new-issue", &second_new_issue_path, 8),
            ("review-replies", &replies_path, 9),
            ("generic", &generic_path, 1_800_000_123_456_000_000),
        ] {
            session
                .pending_human_review_ids
                .insert(review_marker(id, path, started_at));
        }
        let pull_request_number_lookup: PullRequestNumberLookup =
            Arc::new(|owner, repository, branch| {
                Box::pin(async move {
                    if (owner.as_str(), repository.as_str(), branch.as_str())
                        == ("sample-owner", "sample-repo", "feature/example")
                    {
                        Ok(Some(73))
                    } else {
                        Ok(None)
                    }
                })
            });
        let app = router_with_path_roots_and_pr_number_lookup(
            move |_| Ok(Some(session.clone())),
            roots,
            pull_request_number_lookup,
        );
        let response = app
            .oneshot(
                Request::get("/sessions/fixture-session/review-documents")
                    .body(Body::empty())
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be read");

        assert_eq!(
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body)
                    .expect("response should be JSON"),
            ),
            (
                StatusCode::OK,
                serde_json::json!([
                    {
                        "id": "pr-draft",
                        "kind": "pr_draft",
                        "target": {
                            "repository": "sample-owner/sample-repo",
                            "branch": "feature/example",
                            "pullRequestNumber": 73,
                            "title": "Sample pull request",
                        },
                        "canSave": false,
                        "canFinish": false,
                    },
                    {
                        "id": "issue-body",
                        "kind": "issue_body",
                        "target": {
                            "repository": "sample-owner/sample-repo",
                            "issueNumber": 7319,
                            "title": "Sample issue",
                        },
                        "canSave": false,
                        "canFinish": false,
                    },
                    {
                        "id": "issue-comment",
                        "kind": "issue_comment",
                        "target": {
                            "repository": "sample-owner/sample-repo",
                            "issueNumber": 7319,
                            "title": "Sample issue",
                        },
                        "canSave": false,
                        "canFinish": false,
                    },
                    {
                        "id": "existing-issue-comment",
                        "kind": "issue_comment",
                        "target": {
                            "repository": "sample-owner/sample-repo",
                            "issueNumber": 7319,
                            "title": "Sample issue",
                        },
                        "canSave": false,
                        "canFinish": false,
                    },
                    {
                        "id": "legacy-issue-body",
                        "kind": "issue_body",
                        "target": {
                            "repository": "sample-owner/sample-repo",
                            "issueNumber": 5843,
                            "title": "Legacy sample issue",
                        },
                        "canSave": false,
                        "canFinish": false,
                    },
                    {
                        "id": "legacy-issue-comment",
                        "kind": "issue_comment",
                        "target": {
                            "repository": "sample-owner/sample-repo",
                            "issueNumber": 5843,
                            "title": "Legacy sample issue",
                        },
                        "canSave": false,
                        "canFinish": false,
                    },
                    {
                        "id": "new-issue",
                        "kind": "draft",
                        "target": {
                            "repository": "sample-owner/sample-repo",
                            "title": "New issue",
                        },
                        "canSave": false,
                        "canFinish": false,
                    },
                    {
                        "id": "second-new-issue",
                        "kind": "draft",
                        "target": {
                            "repository": "sample-owner/sample-repo",
                            "title": "Second new issue",
                        },
                        "canSave": false,
                        "canFinish": false,
                    },
                    {
                        "id": "review-replies",
                        "kind": "review_replies",
                        "target": {
                            "repository": "sample-owner/sample-repo",
                            "pullRequestNumber": 8462,
                            "threadCount": 1,
                        },
                        "canSave": false,
                        "canFinish": false,
                    },
                    {
                        "id": "generic",
                        "kind": "draft",
                        "target": { "path": "docs/retry-plan.md" },
                        "startedAt": 1_800_000_123_456_u64,
                        "canSave": false,
                        "canFinish": false,
                    },
                ]),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn gets_a_queued_document_by_id(active_review_document: ActiveReviewDocument) {
        let queued_path = active_review_document
            .temp_dir
            .path()
            .join("queued-document.md");
        let mut session = active_review_document.session;
        let _queued_lock =
            add_live_review(&mut session, &queued_path, "queued-review", "Queued body.");
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let response = app
            .oneshot(
                Request::get("/sessions/fixture-session/review-documents/queued-review")
                    .body(Body::empty())
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be read");

        assert_eq!(
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body)
                    .expect("response should be JSON"),
            ),
            (
                StatusCode::OK,
                serde_json::json!({
                    "id": "queued-review",
                    "revision": current_revision(&queued_path),
                    "frontmatter": null,
                    "body": "Queued body.",
                    "kind": "draft",
                    "target": { "path": "queued-document.md" },
                    "canSave": true,
                    "canFinish": true,
                }),
            ),
        );
    }

    async fn save_by_id(app: &axum::Router, id: &str, path: &Path, body: &str) -> StatusCode {
        app.clone()
            .oneshot(
                Request::post(format!(
                    "/sessions/fixture-session/review-documents/{id}/save"
                ))
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "id": id,
                        "revision": current_revision(path),
                        "frontmatter": null,
                        "body": body,
                    })
                    .to_string(),
                ))
                .expect("request should be valid"),
            )
            .await
            .expect("request should complete")
            .status()
    }

    fn read_documents(first: &Path, second: &Path) -> (String, String) {
        (
            std::fs::read_to_string(first).expect("first document should be readable"),
            std::fs::read_to_string(second).expect("second document should be readable"),
        )
    }

    #[cfg(unix)]
    #[rstest]
    #[tokio::test]
    async fn lists_drafts_in_start_order_and_saves_each_of_them(
        active_review_document: ActiveReviewDocument,
    ) {
        let first_path = active_review_document.document_path;
        let second_path = active_review_document
            .temp_dir
            .path()
            .join("second-document.md");
        let mut session = active_review_document.session;
        session.pending_human_review_ids =
            BTreeSet::from([review_marker("first-review", &first_path, 1)]);
        let _second_lock =
            add_live_review(&mut session, &second_path, "second-review", "Second body.");
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));

        let response = app
            .clone()
            .oneshot(
                Request::get("/sessions/fixture-session/review-documents")
                    .body(Body::empty())
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");
        let list = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be read");
        let second_status = save_by_id(&app, "second-review", &second_path, "Second edited.").await;
        let after_second_save = read_documents(&first_path, &second_path);
        let first_status = save_by_id(&app, "first-review", &first_path, "First edited.").await;
        let after_first_save = read_documents(&first_path, &second_path);

        assert_eq!(
            (
                serde_json::from_slice::<serde_json::Value>(&list)
                    .expect("response should be JSON"),
                second_status,
                after_second_save,
                first_status,
                after_first_save,
            ),
            (
                serde_json::json!([
                    {
                        "id": "first-review",
                        "kind": "draft",
                        "target": { "path": "fixture-document.md" },
                        "canSave": true,
                        "canFinish": true,
                    },
                    {
                        "id": "second-review",
                        "kind": "draft",
                        "target": { "path": "second-document.md" },
                        "canSave": true,
                        "canFinish": true,
                    },
                ]),
                StatusCode::OK,
                ("Original body.".to_string(), "Second edited.".to_string()),
                StatusCode::OK,
                ("First edited.".to_string(), "Second edited.".to_string()),
            ),
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[tokio::test]
    async fn lists_a_draft_whose_editor_has_exited_as_read_only(
        exited_review_document: (TempDir, PathBuf, Session),
    ) {
        let (_temp_dir, _, session) = exited_review_document;
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let response = app
            .oneshot(
                Request::get("/sessions/fixture-session/review-documents")
                    .body(Body::empty())
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be read");

        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).expect("response should be JSON"),
            serde_json::json!([{
                "id": "fixture-review",
                "kind": "draft",
                "target": { "path": "fixture-document.md" },
                "canSave": false,
                "canFinish": false,
            }]),
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[case::save_to_an_exited_editor("save", "fixture-review")]
    #[case::finish_an_exited_editor("finish", "fixture-review")]
    #[case::action_on_an_exited_editor("action", "fixture-review")]
    #[case::action_on_an_unknown_draft("action", "unknown-review")]
    #[tokio::test]
    async fn returns_not_found_without_an_editor_to_take_the_request(
        #[case] route: &str,
        #[case] document_id: &str,
        exited_review_document: (TempDir, PathBuf, Session),
    ) {
        let (_temp_dir, document_path, session) = exited_review_document;
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let response = app
            .oneshot(
                Request::post(format!("/sessions/fixture-session/review-document/{route}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "id": document_id,
                            "revision": current_revision(&document_path),
                            "frontmatter": { "submit": false },
                            "body": "Must not be saved.",
                            "action": "post_comment",
                        })
                        .to_string(),
                    ))
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");

        assert_eq!(
            (
                response.status(),
                std::fs::read_to_string(&document_path)
                    .expect("fixture document should be readable"),
            ),
            (StatusCode::NOT_FOUND, "Original body.".to_string()),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn rejects_a_document_id_that_does_not_match_the_save_route(
        active_review_document: ActiveReviewDocument,
    ) {
        let active_path = active_review_document.document_path;
        let queued_path = active_review_document
            .temp_dir
            .path()
            .join("queued-document.md");
        std::fs::write(&queued_path, "Queued body.").expect("queued document should be written");
        let _queued_lock =
            LockGuard::acquire(&queued_path).expect("queued review lock should be acquired");
        let mut session = active_review_document.session;
        session
            .pending_human_review_ids
            .insert(review_marker("queued-review", &queued_path, 2));
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let response = app
            .oneshot(
                Request::post("/sessions/fixture-session/review-documents/queued-review/save")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "id": "fixture-review",
                            "revision": current_revision(&active_path),
                            "frontmatter": null,
                            "body": "Must not overwrite the active document.",
                        })
                        .to_string(),
                    ))
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be read");

        assert_eq!(
            (
                status,
                body,
                std::fs::read_to_string(&active_path).expect("active document should be readable"),
                std::fs::read_to_string(&queued_path).expect("queued document should be readable"),
            ),
            (
                StatusCode::CONFLICT,
                Bytes::new(),
                "Original body.".to_string(),
                "Queued body.".to_string(),
            ),
        );
    }

    #[tokio::test]
    async fn returns_not_found_when_a_review_marker_has_no_live_lock() {
        let temp_dir = TempDir::new().expect("fixture directory should be created");
        let document_path = temp_dir.path().join("stale-document.md");
        std::fs::write(&document_path, "Stale body.").expect("stale document should be written");
        let session = session_with_review(&document_path);
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let response = app
            .oneshot(
                Request::get("/sessions/fixture-session/review-documents/fixture-review")
                    .body(Body::empty())
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[rstest]
    #[tokio::test]
    async fn saves_only_the_active_review_document_even_when_the_request_contains_a_path(
        active_review_document: ActiveReviewDocument,
    ) {
        let document_path = active_review_document.document_path;
        let outside_path = active_review_document
            .temp_dir
            .path()
            .join("outside-document.md");
        std::fs::write(
            &document_path,
            indoc! {"
                ---
                approved: false
                ---
                Old body."},
        )
        .expect("fixture document should be written");
        std::fs::write(&outside_path, "Keep this content.")
            .expect("outside document should be written");
        let session = active_review_document.session;
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let response = app
            .oneshot(
                Request::post("/sessions/fixture-session/review-documents/fixture-review/save")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "id": "fixture-review",
                            "path": outside_path,
                            "revision": current_revision(&document_path),
                            "frontmatter": { "approved": true },
                            "body": "New body.",
                        })
                        .to_string(),
                    ))
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be read");

        assert_eq!(
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body)
                    .expect("response should be JSON"),
                std::fs::read_to_string(&document_path).expect("saved document should be readable"),
                std::fs::read_to_string(&outside_path)
                    .expect("outside document should be readable"),
            ),
            (
                StatusCode::OK,
                serde_json::json!({
                    "success": true,
                    "revision": current_revision(&document_path),
                }),
                indoc! {"
                    ---
                    approved: true
                    ---
                    New body."}
                .to_string(),
                "Keep this content.".to_string(),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn saves_a_plain_markdown_document_without_adding_null_frontmatter(
        active_review_document: ActiveReviewDocument,
    ) {
        let document_path = active_review_document.document_path;
        let session = active_review_document.session;
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let response = app
            .oneshot(
                Request::post("/sessions/fixture-session/review-document/save")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "id": "fixture-review",
                            "revision": current_revision(&document_path),
                            "frontmatter": null,
                            "body": "Edited plain Markdown body.",
                        })
                        .to_string(),
                    ))
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");

        assert_eq!(
            (
                response.status(),
                std::fs::read_to_string(&document_path).expect("saved document should be readable"),
            ),
            (StatusCode::OK, "Edited plain Markdown body.".to_string(),),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn rejects_a_stale_review_id_without_overwriting_the_document(
        active_review_document: ActiveReviewDocument,
    ) {
        let document_path = active_review_document.document_path;
        let session = active_review_document.session;
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let response = app
            .oneshot(
                Request::post("/sessions/fixture-session/review-document/save")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "id": "another-review",
                            "revision": current_revision(&document_path),
                            "frontmatter": null,
                            "body": "Must not be saved.",
                        })
                        .to_string(),
                    ))
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be read");

        assert_eq!(
            (
                status,
                body,
                std::fs::read_to_string(&document_path)
                    .expect("fixture document should be readable"),
            ),
            (
                StatusCode::CONFLICT,
                Bytes::new(),
                "Original body.".to_string(),
            ),
        );
    }

    #[rstest]
    #[case::save("review-document/save")]
    #[case::finish("review-document/finish")]
    #[case::save_by_id("review-documents/fixture-review/save")]
    #[case::finish_by_id("review-documents/fixture-review/finish")]
    #[tokio::test]
    async fn rejects_a_stale_revision_without_overwriting_the_document(
        active_review_document: ActiveReviewDocument,
        #[case] route: &str,
    ) {
        let document_path = active_review_document.document_path;
        let revision = current_revision(&document_path);
        std::fs::write(&document_path, "Latest body from another editor.")
            .expect("latest document should be written");
        let session = active_review_document.session;
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let response = app
            .oneshot(
                Request::post(format!("/sessions/fixture-session/{route}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "id": "fixture-review",
                            "revision": revision,
                            "frontmatter": null,
                            "body": "Stale client content.",
                        })
                        .to_string(),
                    ))
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be read");

        assert_eq!(
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body)
                    .expect("response should be JSON"),
                std::fs::read_to_string(&document_path)
                    .expect("fixture document should be readable"),
            ),
            (
                StatusCode::CONFLICT,
                serde_json::json!({
                    "code": "review_document_changed",
                    "error": "This draft changed after it was opened. Refresh the draft and try the action again.",
                }),
                "Latest body from another editor.".to_string(),
            ),
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn direct_action_uses_the_injected_executor_once_for_a_successful_document() {
        use std::os::unix::fs::OpenOptionsExt;

        crate::shared::testing::init_approval_dir();
        let temp_dir = TempDir::new().expect("fixture directory should be created");
        let roots = ReviewDocumentRoots {
            pr_draft: temp_dir.path().join("pr-body-draft"),
            issue_agent: temp_dir.path().join("gh-issue-agent"),
            pr_review: temp_dir.path().join("gh-pr-review"),
        };
        let document_path = roots
            .issue_agent
            .join("sample-owner/sample-repo/7319/comments/new_example.md");
        std::fs::create_dir_all(document_path.parent().expect("comment has a parent"))
            .expect("comment directory should be created");
        std::fs::write(
            &document_path,
            indoc! {"
                ---
                submit: false
                ---

                Example comment.
            "},
        )
        .expect("comment document should be written");
        create_fixture_fifo(&finish_request_fifo_path(&document_path));
        create_fixture_fifo(&finish_ack_fifo_path(&document_path));
        let review_lock = LockGuard::acquire(&document_path)
            .expect("review lock should be acquired for the fixture document");
        let mut session = session_with_review(&document_path);
        session.cwd = temp_dir.path().to_path_buf();
        let calls = Arc::new(AtomicUsize::new(0));
        let executor_calls = calls.clone();
        let action_started = Arc::new(tokio::sync::Notify::new());
        let executor_started = action_started.clone();
        let release_action = Arc::new(tokio::sync::Notify::new());
        let executor_release = release_action.clone();
        let app = router_with_injected_action_executor(
            move |_| Ok(Some(session.clone())),
            roots,
            Arc::new(move |_, _| {
                let calls = executor_calls.clone();
                let started = executor_started.clone();
                let release = executor_release.clone();
                Box::pin(async move {
                    let attempt = calls.fetch_add(1, Ordering::SeqCst);
                    if attempt == 0 {
                        started.notify_one();
                        release.notified().await;
                        Err(anyhow::anyhow!("Temporary submission failure"))
                    } else {
                        Ok(fixture_outcome("Pull request replies posted."))
                    }
                })
            }),
        );
        let finish_fifo = finish_request_fifo_path(&document_path);
        let finish_ack_fifo = finish_ack_fifo_path(&document_path);
        let mut finish_reader = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&finish_fifo)
            .expect("finish request FIFO reader should be opened");
        let revision = current_revision(&document_path);
        let request_body = serde_json::json!({
            "id": "fixture-review",
            "revision": revision,
            "frontmatter": {"submit": false},
            "body": "Example comment.",
            "action": "post_comment",
        });
        let first_request = Request::post("/sessions/fixture-session/review-document/action")
            .header("content-type", "application/json")
            .body(Body::from(request_body.to_string()))
            .expect("action request should be valid");
        let first_app = app.clone();
        let first_task = tokio::spawn(async move { first_app.oneshot(first_request).await });
        let started_at = std::time::Instant::now();
        let mut signal = [0_u8; 1];
        let signal_bytes = loop {
            let bytes = read_fifo_signal_or_pending(&mut finish_reader, &mut signal)
                .expect("finish request FIFO read should succeed");
            if bytes > 0 || started_at.elapsed() >= Duration::from_secs(2) {
                break bytes;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        if signal_bytes > 0 {
            let operation_lock = ReviewDocumentOperationLock::acquire(&document_path)
                .expect("review process should acquire the operation lock");
            std::fs::remove_file(&finish_fifo)
                .expect("review process should close the finish request FIFO");
            drop(operation_lock);
            crate::shared::human_in_the_loop::signal_fifo_with_byte(&finish_ack_fifo, b'0');
        }
        drop(review_lock);
        tokio::time::timeout(Duration::from_secs(2), action_started.notified())
            .await
            .expect("injected action should start");
        let second_request = Request::post("/sessions/fixture-session/review-document/action")
            .header("content-type", "application/json")
            .body(Body::from(request_body.to_string()))
            .expect("concurrent duplicate action request should be valid");
        let second_app = app.clone();
        let mut second_task = tokio::spawn(async move { second_app.oneshot(second_request).await });
        let second_while_running =
            tokio::time::timeout(Duration::from_millis(100), &mut second_task).await;
        let returned_while_running = second_while_running.is_ok();
        release_action.notify_one();
        let second_response = match second_while_running {
            Ok(result) => result.expect("concurrent duplicate request should complete"),
            Err(_) => second_task
                .await
                .expect("queued duplicate request should not panic"),
        }
        .expect("concurrent duplicate request should complete");
        let second_status = second_response.status();
        let first_response = first_task
            .await
            .expect("first action task should not panic")
            .expect("first action request should complete");
        let first_status = first_response.status();
        let first_body = to_bytes(first_response.into_body(), usize::MAX)
            .await
            .expect("first response body should be read");
        let first_json = serde_json::from_slice::<serde_json::Value>(&first_body)
            .expect("first response should be JSON");
        let failed_document_hash = crate::shared::human_in_the_loop::document_hash(&document_path)
            .expect("failed document hash should be computed");
        let failed_action_result =
            crate::shared::human_in_the_loop::action_result_after_review_completion(
                b'1',
                &document_path,
            )
            .expect("failed action result should be readable")
            .expect("failed action result should be saved");
        let retry_response = app
            .clone()
            .oneshot(
                Request::post("/sessions/fixture-session/review-document/action")
                    .header("content-type", "application/json")
                    .body(Body::from(request_body.to_string()))
                    .expect("retry request should be valid"),
            )
            .await
            .expect("retry request should complete");
        let retry_status = retry_response.status();
        let retry_body = to_bytes(retry_response.into_body(), usize::MAX)
            .await
            .expect("retry response body should be read");
        let retry_json = serde_json::from_slice::<serde_json::Value>(&retry_body)
            .expect("retry response should be JSON");
        let third_response = app
            .oneshot(
                Request::post("/sessions/fixture-session/review-document/action")
                    .header("content-type", "application/json")
                    .body(Body::from(request_body.to_string()))
                    .expect("duplicate action request should be valid"),
            )
            .await
            .expect("completed action request should complete");
        let third_status = third_response.status();
        let third_body = to_bytes(third_response.into_body(), usize::MAX)
            .await
            .expect("completed action response body should be read");
        let third_json = serde_json::from_slice::<serde_json::Value>(&third_body)
            .expect("completed action response should be JSON");

        assert_eq!(
            (
                signal_bytes,
                signal[0],
                first_status,
                first_json,
                failed_action_result,
                returned_while_running,
                second_status,
                retry_status,
                retry_json,
                third_status,
                third_json,
                calls.load(Ordering::SeqCst),
            ),
            (
                1,
                b'1',
                StatusCode::OK,
                serde_json::json!({
                    "success": false,
                    "revision": current_revision(&document_path),
                    "error": "Temporary submission failure",
                }),
                crate::shared::human_in_the_loop::ReviewDocumentActionResult::new(
                    crate::shared::human_in_the_loop::ReviewDocumentAction::PostComment,
                    false,
                    "Temporary submission failure".to_owned(),
                    failed_document_hash.clone(),
                    Some(failed_document_hash),
                ),
                true,
                StatusCode::CONFLICT,
                StatusCode::OK,
                serde_json::json!({
                    "success": true,
                    "revision": current_revision(&document_path),
                    "url": FIXTURE_URL,
                }),
                StatusCode::OK,
                serde_json::json!({
                    "success": true,
                    "revision": current_revision(&document_path),
                    "url": FIXTURE_URL,
                }),
                2,
            ),
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[case::pr_draft(
        "pr_draft",
        "create_pr",
        "owner/repository/topic.md",
        serde_json::json!({
            "title": "Example title",
            "steps": { "submit": false, "ready-for-translation": false }
        }),
        "https://example.invalid/pull/42"
    )]
    #[case::issue_comment(
        "issue_comment",
        "post_comment",
        "owner/repository/7319/comments/new_example.md",
        serde_json::json!({ "submit": false }),
        "Issue comment posted."
    )]
    #[case::pr_replies(
        "pr_replies",
        "post_replies",
        "owner/repository/42/threads.md",
        serde_json::json!({
            "pr": 42,
            "repo": "owner/repository",
            "pulled_at": "2026-01-01T00:00:00Z",
            "submit": false
        }),
        "Pull request replies posted."
    )]
    #[case::issue_body(
        "issue_body",
        "update_issue",
        "owner/repository/7319/issue.md",
        serde_json::json!({
            "title": "Example issue",
            "readonly": { "number": 7319 },
            "submit": false
        }),
        "Issue body updated."
    )]
    #[case::new_issue(
        "new_issue",
        "create_issue",
        "owner/repository/new/issue.md",
        serde_json::json!({
            "title": "Example issue",
            "submit": false
        }),
        "https://github.com/owner/repository/issues/7319"
    )]
    #[tokio::test]
    async fn web_action_saves_its_result(
        #[case] kind: &str,
        #[case] action: &str,
        #[case] relative_path: &str,
        #[case] frontmatter: serde_json::Value,
        #[case] result_message: &str,
    ) {
        use std::os::unix::fs::OpenOptionsExt;

        use crate::shared::human_in_the_loop::{
            ReviewDocumentAction, ReviewDocumentActionResult,
            action_result_after_review_completion, document_hash,
        };

        crate::shared::testing::init_approval_dir();
        let temp_dir = TempDir::new().expect("fixture directory should be created");
        let roots = ReviewDocumentRoots {
            pr_draft: temp_dir.path().join("pr-body-draft"),
            issue_agent: temp_dir.path().join("gh-issue-agent"),
            pr_review: temp_dir.path().join("gh-pr-review"),
        };
        let root = match kind {
            "pr_draft" => &roots.pr_draft,
            "issue_comment" | "issue_body" | "new_issue" => &roots.issue_agent,
            "pr_replies" => &roots.pr_review,
            _ => unreachable!(),
        };
        let document_path = root.join(relative_path);
        std::fs::create_dir_all(document_path.parent().expect("document has a parent"))
            .expect("document directory should be created");
        std::fs::write(&document_path, "Fixture review document.")
            .expect("review document should be written");
        create_fixture_fifo(&finish_request_fifo_path(&document_path));
        create_fixture_fifo(&finish_ack_fifo_path(&document_path));
        let review_lock = LockGuard::acquire(&document_path)
            .expect("review lock should be acquired for the fixture document");
        let mut session = session_with_review(&document_path);
        session.cwd = temp_dir.path().to_path_buf();
        let executor_result_message = result_message.to_owned();
        let app = router_with_injected_action_executor(
            move |_| Ok(Some(session.clone())),
            roots,
            Arc::new(move |_, _| {
                let result_message = executor_result_message.clone();
                Box::pin(async move { Ok(fixture_outcome(&result_message)) })
            }),
        );
        let finish_fifo = finish_request_fifo_path(&document_path);
        let finish_ack_fifo = finish_ack_fifo_path(&document_path);
        let mut finish_reader = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&finish_fifo)
            .expect("finish request reader should be opened");
        let request_body = serde_json::json!({
            "id": "fixture-review",
            "revision": current_revision(&document_path),
            "frontmatter": frontmatter,
            "body": "Approved fixture document.",
            "action": action,
        });
        let request = Request::post("/sessions/fixture-session/review-document/action")
            .header("content-type", "application/json")
            .body(Body::from(request_body.to_string()))
            .expect("action request should be valid");
        let app = app.clone();
        let action_task = tokio::spawn(async move { app.oneshot(request).await });
        let started_at = std::time::Instant::now();
        let mut signal = [0_u8; 1];
        let signal_bytes = loop {
            let bytes = read_fifo_signal_or_pending(&mut finish_reader, &mut signal)
                .expect("finish FIFO read should succeed");
            if bytes > 0 || started_at.elapsed() >= Duration::from_secs(2) {
                break bytes;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        if signal_bytes > 0 {
            let operation_lock = ReviewDocumentOperationLock::acquire(&document_path)
                .expect("review process should acquire the operation lock");
            std::fs::remove_file(&finish_fifo).expect("finish FIFO should be removed");
            drop(operation_lock);
            crate::shared::human_in_the_loop::signal_fifo_with_byte(&finish_ack_fifo, b'0');
        }
        drop(review_lock);
        let response = action_task
            .await
            .expect("action task should not panic")
            .expect("action request should complete");
        let response_status = response.status();
        let response_body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("action response body should be read");
        let response_json = serde_json::from_slice::<serde_json::Value>(&response_body)
            .expect("action response should be JSON");
        let saved_hash = document_hash(&document_path).expect("saved document hash should exist");
        let saved_result = action_result_after_review_completion(b'1', &document_path)
            .expect("saved result should be readable");
        let action = match action {
            "create_pr" => ReviewDocumentAction::CreatePr,
            "post_comment" => ReviewDocumentAction::PostComment,
            "post_replies" => ReviewDocumentAction::PostReplies,
            "update_issue" => ReviewDocumentAction::UpdateIssue,
            "create_issue" => ReviewDocumentAction::CreateIssue,
            _ => unreachable!(),
        };

        assert_eq!(
            (
                signal_bytes,
                signal[0],
                response_status,
                response_json,
                saved_result,
            ),
            (
                1,
                b'1',
                StatusCode::OK,
                serde_json::json!({
                    "success": true,
                    "revision": current_revision(&document_path),
                    "url": FIXTURE_URL,
                }),
                Some(ReviewDocumentActionResult::new(
                    action,
                    true,
                    result_message.to_owned(),
                    saved_hash.clone(),
                    Some(saved_hash),
                )),
            ),
        );
    }

    const FIXTURE_URL: &str = "https://example.invalid/posted";

    fn fixture_outcome(message: &str) -> ReviewDocumentActionOutcome {
        ReviewDocumentActionOutcome {
            message: message.to_owned(),
            url: FIXTURE_URL.to_owned(),
        }
    }

    #[cfg(unix)]
    fn create_pr_request(document_path: &Path, body: &str) -> Request<Body> {
        let request_body = serde_json::json!({
            "id": "fixture-review",
            "revision": current_revision(document_path),
            "frontmatter": { "title": "Example title", "steps": { "submit": false } },
            "body": body,
            "action": "create_pr",
        });
        Request::post("/sessions/fixture-session/review-document/action")
            .header("content-type", "application/json")
            .body(Body::from(request_body.to_string()))
            .expect("action request should be valid")
    }

    /// Sends `create_pr` and plays the review process that takes the finish request and exits.
    #[cfg(unix)]
    async fn create_pr_on_running_review(
        app: axum::Router,
        document_path: &Path,
        review_lock: LockGuard,
    ) -> (StatusCode, serde_json::Value) {
        let request = create_pr_request(document_path, "Approved fixture document.");
        act_on_running_review(app, request, document_path, review_lock, || {}).await
    }

    /// Like `create_pr_on_running_review`, running `before_ack` after the document is saved.
    #[cfg(unix)]
    async fn act_on_running_review(
        app: axum::Router,
        request: Request<Body>,
        document_path: &Path,
        review_lock: LockGuard,
        before_ack: impl FnOnce(),
    ) -> (StatusCode, serde_json::Value) {
        use std::os::unix::fs::OpenOptionsExt;

        let finish_fifo = finish_request_fifo_path(document_path);
        let mut finish_reader = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&finish_fifo)
            .expect("finish request reader should be opened");
        let action_task = tokio::spawn(async move { app.oneshot(request).await });
        let started_at = std::time::Instant::now();
        let mut signal = [0_u8; 1];
        while read_fifo_signal_or_pending(&mut finish_reader, &mut signal)
            .expect("finish FIFO read should succeed")
            == 0
        {
            assert!(
                started_at.elapsed() < Duration::from_secs(2),
                "the action should send a finish request"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let operation_lock = ReviewDocumentOperationLock::acquire(document_path)
            .expect("review process should acquire the operation lock");
        std::fs::remove_file(&finish_fifo).expect("finish FIFO should be removed");
        drop(operation_lock);
        before_ack();
        crate::shared::human_in_the_loop::signal_fifo_with_byte(
            &finish_ack_fifo_path(document_path),
            b'0',
        );
        drop(review_lock);
        let response = action_task
            .await
            .expect("action task should not panic")
            .expect("action request should complete");
        read_json_response(response).await
    }

    #[cfg(unix)]
    async fn read_json_response(
        response: axum::response::Response,
    ) -> (StatusCode, serde_json::Value) {
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("action response body should be read");
        (
            status,
            serde_json::from_slice(&body).expect("action response should be JSON"),
        )
    }

    /// The comment as the review command leaves it when it opens the editor.
    const OPENED_COMMENT: &str = indoc! {"
        ---
        submit: false
        ---
        Approved fixture document."};
    const SAVED_COMMENT: &str = indoc! {"
        ---
        submit: true
        ---
        Approved fixture document."};
    const STRIPPED_COMMENT: &str = "Approved fixture document.";
    const CHANGED_COMMENT: &str = "Written outside the review.";

    /// A running review of an issue comment, which may carry a temporary frontmatter.
    #[cfg(unix)]
    #[fixture]
    fn running_comment_draft() -> (TempDir, ReviewDocumentRoots, PathBuf, Session, LockGuard) {
        crate::shared::testing::init_approval_dir();
        let temp_dir = TempDir::new().expect("fixture directory should be created");
        let roots = ReviewDocumentRoots {
            pr_draft: temp_dir.path().join("pr-body-draft"),
            issue_agent: temp_dir.path().join("gh-issue-agent"),
            pr_review: temp_dir.path().join("gh-pr-review"),
        };
        let document_path = roots
            .issue_agent
            .join("owner/repository/7319/comments/new_example.md");
        std::fs::create_dir_all(document_path.parent().expect("document has a parent"))
            .expect("document directory should be created");
        create_review_files(&document_path, OPENED_COMMENT);
        let review_lock =
            LockGuard::acquire(&document_path).expect("review lock should be acquired");
        let mut session = session_with_review(&document_path);
        session.cwd = temp_dir.path().to_path_buf();
        (temp_dir, roots, document_path, session, review_lock)
    }

    #[cfg(unix)]
    fn post_comment_request_body(document_path: &Path) -> serde_json::Value {
        serde_json::json!({
            "id": "fixture-review",
            "revision": current_revision(document_path),
            "frontmatter": { "submit": false },
            "body": "Approved fixture document.",
            "action": "post_comment",
        })
    }

    #[cfg(unix)]
    fn post_comment_request(body: &serde_json::Value) -> Request<Body> {
        Request::post("/sessions/fixture-session/review-document/action")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("action request should be valid")
    }

    /// Verifies the approval as posting does, then fails the first execution only.
    #[cfg(unix)]
    fn app_failing_once(
        roots: ReviewDocumentRoots,
        session: Session,
        document_path: &Path,
        executions: Arc<AtomicUsize>,
    ) -> axum::Router {
        let document_path = document_path.to_path_buf();
        router_with_injected_action_executor(
            move |_| Ok(Some(session.clone())),
            roots,
            Arc::new(move |_, _| {
                let execution = executions.fetch_add(1, Ordering::SeqCst);
                let result = ApprovalManager::new(&document_path)
                    .verify()
                    .map_err(anyhow::Error::from)
                    .and_then(|()| {
                        if execution == 0 {
                            Err(anyhow::anyhow!("Fixture failure."))
                        } else {
                            Ok(fixture_outcome("Issue comment posted."))
                        }
                    });
                Box::pin(async move { result })
            }),
        )
    }

    #[cfg(unix)]
    fn comment_response(error: Option<&str>) -> (StatusCode, serde_json::Value) {
        let mut body = serde_json::json!({
            "success": error.is_none(),
            "revision": review_document_revision(SAVED_COMMENT.as_bytes()),
        });
        match error {
            Some(error) => body["error"] = error.into(),
            None => body["url"] = FIXTURE_URL.into(),
        }
        (StatusCode::OK, body)
    }

    #[cfg(unix)]
    fn draft_changed_response() -> (StatusCode, serde_json::Value) {
        (
            StatusCode::OK,
            serde_json::json!({
                "success": false,
                "revision": review_document_revision(SAVED_COMMENT.as_bytes()),
                "error": "The draft changed after you approved it. Review the latest draft. If it isn’t open, ask the session to open it.",
                "retryable": false,
            }),
        )
    }

    #[cfg(unix)]
    #[rstest]
    #[tokio::test]
    async fn does_not_post_a_draft_written_between_the_save_and_the_execution(
        running_comment_draft: (TempDir, ReviewDocumentRoots, PathBuf, Session, LockGuard),
    ) {
        let (_temp_dir, roots, document_path, session, review_lock) = running_comment_draft;
        let executions = Arc::new(AtomicUsize::new(0));
        let app = app_failing_once(roots, session, &document_path, executions.clone());

        let request = post_comment_request(&post_comment_request_body(&document_path));
        let response = act_on_running_review(app, request, &document_path, review_lock, || {
            std::fs::write(&document_path, CHANGED_COMMENT).expect("draft should be changed");
        })
        .await;

        assert_eq!(
            (response, executions.load(Ordering::SeqCst)),
            (draft_changed_response(), 0),
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[case::kept_as_saved(SAVED_COMMENT, None, comment_response(None), 2)]
    #[case::temporary_frontmatter_stripped(STRIPPED_COMMENT, None, comment_response(None), 2)]
    #[case::changed_after_the_failure(
        SAVED_COMMENT,
        Some(CHANGED_COMMENT),
        draft_changed_response(),
        1
    )]
    #[case::stripped_then_changed(
        STRIPPED_COMMENT,
        Some(CHANGED_COMMENT),
        draft_changed_response(),
        1
    )]
    #[tokio::test]
    async fn retries_only_the_approved_document(
        running_comment_draft: (TempDir, ReviewDocumentRoots, PathBuf, Session, LockGuard),
        #[case] left_by_review: &str,
        #[case] changed_to: Option<&str>,
        #[case] expected_retry: (StatusCode, serde_json::Value),
        #[case] expected_executions: usize,
    ) {
        let (_temp_dir, roots, document_path, session, review_lock) = running_comment_draft;
        let executions = Arc::new(AtomicUsize::new(0));
        let app = app_failing_once(roots, session, &document_path, executions.clone());
        let body = post_comment_request_body(&document_path);

        let failed = act_on_running_review(
            app.clone(),
            post_comment_request(&body),
            &document_path,
            review_lock,
            || {
                std::fs::write(&document_path, left_by_review).expect("draft should be written");
                ApprovalManager::new(&document_path)
                    .save()
                    .expect("approval should be saved");
            },
        )
        .await;
        if let Some(content) = changed_to {
            std::fs::write(&document_path, content).expect("draft should be changed");
        }
        let retried = read_json_response(
            app.oneshot(post_comment_request(&body))
                .await
                .expect("action request should complete"),
        )
        .await;

        assert_eq!(
            (failed, retried, executions.load(Ordering::SeqCst)),
            (
                comment_response(Some("Fixture failure.")),
                expected_retry,
                expected_executions,
            ),
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[tokio::test]
    async fn passes_the_draft_session_to_the_action(
        running_pr_draft: (TempDir, ReviewDocumentRoots, PathBuf, Session, LockGuard),
    ) {
        let (_temp_dir, roots, document_path, session, review_lock) = running_pr_draft;
        let session_ids = Arc::new(std::sync::Mutex::new(Vec::new()));
        let executor_session_ids = Arc::clone(&session_ids);
        let app = router_with_injected_action_executor(
            move |_| Ok(Some(session.clone())),
            roots,
            Arc::new(move |session_id, _| {
                executor_session_ids
                    .lock()
                    .expect("session ID spy mutex")
                    .push(session_id);
                Box::pin(async { Ok(fixture_outcome("https://example.invalid/pull/42")) })
            }),
        );

        let response = create_pr_on_running_review(app, &document_path, review_lock).await;

        assert_eq!(
            (
                response,
                session_ids.lock().expect("session ID spy mutex").clone(),
            ),
            (
                (
                    StatusCode::OK,
                    serde_json::json!({
                        "success": true,
                        "revision": current_revision(&document_path),
                        "url": FIXTURE_URL,
                    }),
                ),
                vec!["fixture-session".to_owned()],
            ),
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[tokio::test]
    async fn reruns_an_action_that_needed_review(
        running_pr_draft: (TempDir, ReviewDocumentRoots, PathBuf, Session, LockGuard),
    ) {
        let (_temp_dir, roots, document_path, session, first_lock) = running_pr_draft;
        let executions = Arc::new(AtomicUsize::new(0));
        let executor_executions = Arc::clone(&executions);
        let app = router_with_injected_action_executor(
            move |_| Ok(Some(session.clone())),
            roots,
            Arc::new(move |_, _| {
                let execution = executor_executions.fetch_add(1, Ordering::SeqCst);
                Box::pin(async move {
                    if execution == 0 {
                        Err(anyhow::Error::from(
                            crate::commands::ai::pr_draft::ExpectedPullRequestTargetMismatch,
                        ))
                    } else {
                        Ok(fixture_outcome("https://example.invalid/pull/42"))
                    }
                })
            }),
        );

        let first = create_pr_on_running_review(app.clone(), &document_path, first_lock).await;
        let first_revision = current_revision(&document_path);
        // The user revises the draft and the editor is opened again.
        std::fs::write(&document_path, "Revised draft.").expect("draft should be revised");
        create_fixture_fifo(&finish_request_fifo_path(&document_path));
        let second_lock =
            LockGuard::acquire(&document_path).expect("review lock should be acquired");
        let second = create_pr_on_running_review(app, &document_path, second_lock).await;

        assert_eq!(
            (first, second, executions.load(Ordering::SeqCst)),
            (
                (
                    StatusCode::OK,
                    serde_json::json!({
                        "success": false,
                        "revision": first_revision,
                        "error": crate::commands::ai::pr_draft::ExpectedPullRequestTargetMismatch
                            .to_string(),
                        "retryable": false,
                    }),
                ),
                (
                    StatusCode::OK,
                    serde_json::json!({
                        "success": true,
                        "revision": current_revision(&document_path),
                        "url": FIXTURE_URL,
                    }),
                ),
                2,
            ),
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[tokio::test]
    async fn returns_not_found_for_an_edited_retry_once_the_editor_has_exited(
        running_pr_draft: (TempDir, ReviewDocumentRoots, PathBuf, Session, LockGuard),
    ) {
        let (_temp_dir, roots, document_path, session, review_lock) = running_pr_draft;
        let app = router_with_injected_action_executor(
            move |_| Ok(Some(session.clone())),
            roots,
            Arc::new(|_, _| Box::pin(async { Err(anyhow::anyhow!("Fixture failure.")) })),
        );

        let failed = create_pr_on_running_review(app.clone(), &document_path, review_lock).await;
        let approved = std::fs::read_to_string(&document_path).expect("draft should be readable");
        // The released lock hides the marker, the same as the review process removing it.
        let retried = app
            .oneshot(create_pr_request(
                &document_path,
                "Edited after the failure.",
            ))
            .await
            .expect("action request should complete");

        assert_eq!(
            (
                failed,
                retried.status(),
                std::fs::read_to_string(&document_path).expect("draft should be readable"),
            ),
            (
                (
                    StatusCode::OK,
                    serde_json::json!({
                        "success": false,
                        "revision": review_document_revision(approved.as_bytes()),
                        "error": "Fixture failure.",
                    }),
                ),
                StatusCode::NOT_FOUND,
                approved,
            ),
        );
    }

    #[rstest]
    #[case::short_document_filename(false)]
    #[case::long_document_filename(true)]
    #[tokio::test]
    async fn web_action_waits_for_the_review_child_and_reports_its_result(
        #[case] long_document_filename: bool,
    ) {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::process::CommandExt;
        use std::process::Stdio;
        use std::sync::Mutex;
        use std::sync::atomic::AtomicBool;

        use crate::shared::human_in_the_loop::{
            ReviewDocumentAction, ReviewDocumentActionResult,
            action_result_after_review_completion, document_hash,
        };

        crate::shared::testing::init_approval_dir();
        let temp_dir = TempDir::new().expect("fixture directory should be created");
        let roots = ReviewDocumentRoots {
            pr_draft: temp_dir.path().join("pr-body-draft"),
            issue_agent: temp_dir.path().join("gh-issue-agent"),
            pr_review: temp_dir.path().join("gh-pr-review"),
        };
        let document_name = if long_document_filename {
            // The previous suffix-based staging name exceeded NAME_MAX for this path.
            format!("{}.md", "x".repeat(190))
        } else {
            "comment.md".to_owned()
        };
        let document_path = roots
            .issue_agent
            .join("owner/repository/7319/comments")
            .join(document_name);
        std::fs::create_dir_all(document_path.parent().expect("document has a parent"))
            .expect("document directory should be created");
        let original_document = indoc! {"
            ---
            submit: false
            ---
            Original comment.
        "};
        std::fs::write(&document_path, original_document)
            .expect("review document should be written");
        let ready_file = temp_dir.path().join("review-child-ready");
        let release_file = temp_dir.path().join("review-child-release");
        let finished_file = temp_dir.path().join("review-child-finished");
        let output_file = temp_dir.path().join("agent-output");
        let mut review_parent_command =
            crate::infra::process::new_command(std::env::current_exe().expect("test binary path"));
        review_parent_command
            .args([
                "--exact",
                "shared::human_in_the_loop::tests::watch_web_review_parent_worker",
                "--ignored",
                "--nocapture",
            ])
            .env("ARMYKNIFE_REVIEW_TEST_DOCUMENT", &document_path)
            .env("ARMYKNIFE_REVIEW_TEST_READY_FILE", &ready_file)
            .env("ARMYKNIFE_REVIEW_TEST_RELEASE_FILE", &release_file)
            .env("ARMYKNIFE_REVIEW_TEST_FINISHED_FILE", &finished_file)
            .env("ARMYKNIFE_REVIEW_TEST_OUTPUT_FILE", &output_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        review_parent_command.process_group(0);
        let mut review_parent = TestWorkerGuard::new(
            crate::infra::process::spawn(review_parent_command)
                .expect("review parent worker should start"),
        );
        let child_ready = wait_for_file(&ready_file, Duration::from_secs(5)).await;
        if !child_ready {
            terminate_test_worker(&mut review_parent);
        }
        assert!(
            child_ready,
            "review child should wait for the finish signal"
        );

        let mut session = session_with_review(&document_path);
        session.cwd = temp_dir.path().to_path_buf();
        let action_lock_state = Arc::new(Mutex::new(None));
        let approved_document_state = Arc::new(Mutex::new(None));
        let action_started = Arc::new(AtomicBool::new(false));
        let executor_lock_state = action_lock_state.clone();
        let executor_approved_document_state = approved_document_state.clone();
        let executor_action_started = action_started.clone();
        let executor_path = document_path.clone();
        let app = router_with_injected_action_executor(
            move |_| Ok(Some(session.clone())),
            roots,
            Arc::new(move |_, _| {
                executor_action_started.store(true, std::sync::atomic::Ordering::SeqCst);
                let competing_lock = LockGuard::acquire(&executor_path);
                let lock_state = (
                    LockGuard::is_locked(&executor_path),
                    competing_lock.is_err(),
                );
                drop(competing_lock);
                *executor_lock_state
                    .lock()
                    .expect("action lock state should be writable") = Some(lock_state);
                let mut snapshot_file = executor_path.as_os_str().to_os_string();
                snapshot_file.push(".watch-web-action-snapshot");
                let snapshot_mode = std::fs::metadata(PathBuf::from(snapshot_file))
                    .expect("approved document snapshot should exist")
                    .permissions()
                    .mode()
                    & 0o777;
                let approved_document = (
                    document_hash(&executor_path).expect("approved document hash should be read"),
                    current_revision(&executor_path),
                    snapshot_mode,
                );
                *executor_approved_document_state
                    .lock()
                    .expect("approved document state should be writable") = Some(approved_document);
                std::fs::remove_file(&executor_path)
                    .expect("successful comment action should remove the local draft");
                Box::pin(async { Ok(fixture_outcome("Issue comment posted.")) })
            }),
        );
        let request = Request::post("/sessions/fixture-session/review-document/action")
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::json!({
                    "id": "fixture-review",
                    "revision": current_revision(&document_path),
                    "frontmatter": { "submit": false },
                    "body": "Approved fixture document.",
                    "action": "post_comment",
                })
                .to_string(),
            ))
            .expect("action request should be valid");
        let app = app.clone();
        let mut action_task = tokio::spawn(async move { app.oneshot(request).await });
        let review_child_finished = wait_for_file(&finished_file, Duration::from_secs(5)).await;
        let early_response = tokio::time::timeout(Duration::from_secs(2), &mut action_task).await;
        let action_completed_before_release = early_response.is_ok();
        let executor_started_before_release =
            action_started.load(std::sync::atomic::Ordering::SeqCst);
        let release_written = std::fs::write(&release_file, "release").is_ok();
        if !release_written {
            terminate_test_worker(&mut review_parent);
        }
        let response = match early_response {
            Ok(result) => result
                .expect("action request task should not panic")
                .expect("action request should complete"),
            Err(_) => action_task
                .await
                .expect("action request task should not panic")
                .expect("action request should complete"),
        };
        let response_status = response.status();
        let response_body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("action response body should be readable");
        let response_json = serde_json::from_slice::<serde_json::Value>(&response_body)
            .unwrap_or_else(|error| {
                panic!("action response should be JSON ({response_status}): {error}")
            });
        let executor_started_after_response =
            action_started.load(std::sync::atomic::Ordering::SeqCst);
        let mut action_result_file = document_path.as_os_str().to_os_string();
        action_result_file.push(".watch-web-action-result");
        let action_result_saved = PathBuf::from(action_result_file).exists();
        if !action_result_saved {
            terminate_test_worker(&mut review_parent);
        }
        let review_parent_succeeded = wait_for_test_worker(&mut review_parent).await;
        let mut snapshot_file = document_path.as_os_str().to_os_string();
        snapshot_file.push(".watch-web-action-snapshot");
        let snapshot_removed_after_review = !PathBuf::from(snapshot_file).exists();
        let editor_can_reacquire_lock = LockGuard::acquire(&document_path).is_ok();
        let printed_output = std::fs::read_to_string(&output_file)
            .expect("review process output should be captured");
        let action_result = if action_result_saved {
            action_result_after_review_completion(b'1', &document_path)
                .expect("action result should be readable")
        } else {
            None
        };
        let approved_document_snapshot = approved_document_state
            .lock()
            .expect("approved document state should be readable")
            .take();
        let expected_revision = approved_document_snapshot
            .as_ref()
            .map(|(_, revision, _)| revision.clone())
            .unwrap_or_else(|| current_revision(&document_path));
        let actual_snapshot_mode = approved_document_snapshot
            .as_ref()
            .map(|(_, _, snapshot_mode)| *snapshot_mode);
        let (resulting_hash, _, snapshot_mode) = approved_document_snapshot
            .as_ref()
            .expect("executor should observe the approved document");
        let expected_action_result = Some(ReviewDocumentActionResult::new(
            ReviewDocumentAction::PostComment,
            true,
            "Issue comment posted.".to_owned(),
            resulting_hash.clone(),
            None,
        ));
        let expected_lock_state = Some((true, true));
        let expected_snapshot_mode = Some(*snapshot_mode);
        let action_lock_state = action_lock_state
            .lock()
            .expect("action lock state should be readable")
            .take();
        let expected_response_json = serde_json::json!({
            "success": true,
            "revision": expected_revision,
            "url": FIXTURE_URL,
        });
        let expected_output = indoc! {"
            Watch-web issue comment succeeded: Issue comment posted.
            No further submit or push command is needed.
            @@ -1,4 +1,4 @@
             ---
            -submit: false
            +submit: true
             ---
            -Original comment.
            +Approved fixture document.
        "};

        assert_eq!(
            (
                child_ready,
                review_child_finished,
                action_completed_before_release,
                executor_started_before_release,
                release_written,
                response_status,
                response_json,
                (
                    executor_started_after_response,
                    action_lock_state,
                    action_result,
                ),
                (
                    review_parent_succeeded,
                    actual_snapshot_mode,
                    snapshot_removed_after_review,
                ),
                editor_can_reacquire_lock,
                printed_output,
            ),
            (
                true,
                true,
                false,
                false,
                true,
                StatusCode::OK,
                expected_response_json,
                (true, expected_lock_state, expected_action_result,),
                (true, expected_snapshot_mode, true),
                true,
                expected_output.to_owned(),
            ),
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[tokio::test]
    async fn finish_saves_then_signals_review_process_without_signaling_done_fifo(
        active_review_document: ActiveReviewDocument,
    ) {
        use std::io::Read;
        use std::os::unix::fs::OpenOptionsExt;

        let document_path = active_review_document.document_path;
        let finish_fifo_path = finish_request_fifo_path(&document_path);
        let finish_ack_path = finish_ack_fifo_path(&document_path);
        let mut done_fifo_name = document_path.as_os_str().to_os_string();
        done_fifo_name.push(".done");
        let done_fifo_path = std::path::PathBuf::from(done_fifo_name);
        create_fixture_fifo(&done_fifo_path);
        let mut finish_reader = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&finish_fifo_path)
            .expect("finish request FIFO reader should be opened");
        let mut done_reader = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&done_fifo_path)
            .expect("done FIFO reader should be opened");
        let other_path = active_review_document
            .temp_dir
            .path()
            .join("other-document.md");
        let mut session = active_review_document.session;
        let _other_lock = add_live_review(&mut session, &other_path, "other-review", "Other body.");
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let request =
            Request::post("/sessions/fixture-session/review-documents/fixture-review/finish")
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({
                        "id": "fixture-review",
                        "revision": current_revision(&document_path),
                        "frontmatter": null,
                        "body": "Saved before review closes.",
                    })
                    .to_string(),
                ))
                .expect("request should be valid");
        let finish_task = tokio::spawn(async move { app.oneshot(request).await });
        let start = std::time::Instant::now();
        let mut finish_signal = [0_u8; 1];
        let finish_bytes_read = loop {
            let bytes_read = read_fifo_signal_or_pending(&mut finish_reader, &mut finish_signal)
                .expect("finish request FIFO read should succeed");
            if bytes_read > 0 || start.elapsed() >= std::time::Duration::from_secs(2) {
                break bytes_read;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        };
        let document_when_signaled = std::fs::read_to_string(&document_path)
            .expect("saved document should be readable before finish acknowledgement");
        if finish_bytes_read > 0 {
            let review_operation_lock = ReviewDocumentOperationLock::acquire(&document_path)
                .expect("review process should acquire the shared edit lock");
            std::fs::remove_file(&finish_fifo_path)
                .expect("review process should close the finish FIFO");
            drop(review_operation_lock);
            crate::shared::human_in_the_loop::signal_fifo_with_byte(&finish_ack_path, b'0');
        }
        let response = finish_task
            .await
            .expect("finish task should not panic")
            .expect("request should complete");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be read");
        let mut done_signal = [0_u8; 1];
        let done_bytes_read = done_reader
            .read(&mut done_signal)
            .expect("finish should leave the done FIFO to the review process");

        assert_eq!(
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body)
                    .expect("response should be JSON"),
                std::fs::read_to_string(&document_path).expect("saved document should be readable"),
                std::fs::read_to_string(&other_path).expect("other document should be readable"),
                document_when_signaled,
                finish_bytes_read,
                finish_signal,
                done_bytes_read,
                done_signal,
            ),
            (
                StatusCode::OK,
                serde_json::json!({
                    "success": true,
                    "revision": current_revision(&document_path),
                }),
                "Saved before review closes.".to_string(),
                "Other body.".to_string(),
                "Saved before review closes.".to_string(),
                1,
                *b"0",
                0,
                [0],
            ),
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[tokio::test]
    async fn finish_returns_gateway_timeout_when_review_process_does_not_acknowledge(
        active_review_document: ActiveReviewDocument,
    ) {
        use std::io::Read;
        use std::os::unix::fs::OpenOptionsExt;

        let document_path = active_review_document.document_path;
        let mut finish_reader = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(finish_request_fifo_path(&document_path))
            .expect("finish request FIFO reader should be opened");
        let session = active_review_document.session;
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let response = app
            .oneshot(
                Request::post("/sessions/fixture-session/review-document/finish")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "id": "fixture-review",
                            "revision": current_revision(&document_path),
                            "frontmatter": null,
                            "body": "Saved without a finish acknowledgement.",
                        })
                        .to_string(),
                    ))
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");
        let mut finish_signal = [0_u8; 1];
        let finish_bytes_read = finish_reader
            .read(&mut finish_signal)
            .expect("finish request FIFO should be readable");

        assert_eq!(
            (
                response.status(),
                finish_bytes_read,
                finish_signal,
                std::fs::read_to_string(&document_path).expect("saved document should be readable"),
            ),
            (
                StatusCode::GATEWAY_TIMEOUT,
                1,
                *b"0",
                "Saved without a finish acknowledgement.".to_string(),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn finish_rejects_without_saving_after_review_closes_finish_fifo(
        active_review_document: ActiveReviewDocument,
    ) {
        let document_path = active_review_document.document_path;
        std::fs::remove_file(finish_request_fifo_path(&document_path))
            .expect("review process should close the finish FIFO before finishing");
        let session = active_review_document.session;
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let response = app
            .oneshot(
                Request::post("/sessions/fixture-session/review-document/finish")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "id": "fixture-review",
                            "revision": current_revision(&document_path),
                            "frontmatter": null,
                            "body": "Late finish should not overwrite this document.",
                        })
                        .to_string(),
                    ))
                    .expect("request should be valid"),
            )
            .await
            .expect("request should complete");

        assert_eq!(
            (
                response.status(),
                std::fs::read_to_string(&document_path)
                    .expect("fixture document should be readable"),
            ),
            (StatusCode::CONFLICT, "Original body.".to_string()),
        );
    }

    /// The status and JSON body of a response, with null for an empty body.
    async fn send(app: &axum::Router, request: Request<Body>) -> (StatusCode, serde_json::Value) {
        let response = app
            .clone()
            .oneshot(request)
            .await
            .expect("request should complete");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be read");
        let body = if body.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_slice(&body).expect("response should be JSON")
        };
        (status, body)
    }

    fn get_request(route: &str) -> Request<Body> {
        Request::get(route)
            .body(Body::empty())
            .expect("request should be valid")
    }

    #[rstest]
    #[case::older_document_deleted(
        "fixture-review",
        "queued-review",
        "Queued body.",
        serde_json::json!({
            "id": "queued-review",
            "kind": "draft",
            "target": { "path": "queued-document.md" },
            "canSave": true,
            "canFinish": true,
        })
    )]
    #[case::newer_document_deleted(
        "queued-review",
        "fixture-review",
        "Original body.",
        serde_json::json!({
            "id": "fixture-review",
            "kind": "draft",
            "target": { "path": "fixture-document.md" },
            "canSave": true,
            "canFinish": true,
        })
    )]
    #[tokio::test]
    async fn shows_only_the_reviews_whose_document_exists(
        #[case] deleted_id: &str,
        #[case] remaining_id: &str,
        #[case] remaining_body: &str,
        #[case] remaining_summary: serde_json::Value,
        active_review_document: ActiveReviewDocument,
    ) {
        let queued_path = active_review_document
            .temp_dir
            .path()
            .join("queued-document.md");
        let mut session = active_review_document.session;
        let _queued_lock =
            add_live_review(&mut session, &queued_path, "queued-review", "Queued body.");
        let document_paths = HashMap::from([
            ("fixture-review", active_review_document.document_path),
            ("queued-review", queued_path),
        ]);
        std::fs::remove_file(&document_paths[deleted_id]).expect("document should be removed");
        let open_ids = open_review_documents(std::slice::from_ref(&session))
            .into_iter()
            .map(|(session_id, documents)| {
                let ids = documents.into_iter().map(|document| document.id).collect();
                (session_id, ids)
            })
            .collect::<HashMap<String, Vec<String>>>();
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));
        let mut remaining_document = remaining_summary.clone();
        remaining_document["revision"] =
            serde_json::json!(review_document_revision(remaining_body.as_bytes()));
        remaining_document["frontmatter"] = serde_json::Value::Null;
        remaining_document["body"] = serde_json::json!(remaining_body);

        let routes = [
            "/sessions/fixture-session/review-documents".to_string(),
            format!("/sessions/fixture-session/review-documents/{remaining_id}"),
            format!("/sessions/fixture-session/review-documents/{deleted_id}"),
        ];
        let mut actual = Vec::new();
        for route in routes {
            actual.push(send(&app, get_request(&route)).await);
        }

        assert_eq!(
            (open_ids, actual),
            (
                HashMap::from([(
                    "fixture-session".to_string(),
                    vec![remaining_id.to_string()],
                )]),
                vec![
                    (StatusCode::OK, serde_json::json!([remaining_summary])),
                    (StatusCode::OK, remaining_document),
                    (StatusCode::NOT_FOUND, serde_json::Value::Null),
                ],
            ),
        );
    }

    enum Unloadable {
        Deleted,
        Directory,
        InvalidFrontmatter,
    }

    #[rstest]
    #[case::deleted(Unloadable::Deleted, StatusCode::NOT_FOUND)]
    #[case::directory(Unloadable::Directory, StatusCode::INTERNAL_SERVER_ERROR)]
    #[case::invalid_frontmatter(Unloadable::InvalidFrontmatter, StatusCode::INTERNAL_SERVER_ERROR)]
    #[tokio::test]
    async fn answers_not_found_only_for_a_missing_document(
        #[case] document: Unloadable,
        #[case] expected: StatusCode,
        active_review_document: ActiveReviewDocument,
    ) {
        let path = &active_review_document.document_path;
        match document {
            Unloadable::Deleted => std::fs::remove_file(path),
            Unloadable::Directory => {
                std::fs::remove_file(path).and_then(|()| std::fs::create_dir(path))
            }
            Unloadable::InvalidFrontmatter => std::fs::write(
                path,
                indoc! {"
                    ---
                    title: [unclosed
                    ---
                "},
            ),
        }
        .expect("fixture document should be replaced");
        let session = active_review_document.session;
        let app = router_with_session_loader(move |_| Ok(Some(session.clone())));

        let route = "/sessions/fixture-session/review-documents/fixture-review";

        assert_eq!(
            send(&app, get_request(route)).await,
            (expected, serde_json::Value::Null),
        );
    }

    #[rstest]
    #[case::save("review-documents/fixture-review/save", serde_json::Value::Null)]
    #[case::finish("review-documents/fixture-review/finish", serde_json::Value::Null)]
    #[case::action(
        "review-document/action",
        serde_json::json!({
            "code": "review_action_conflict",
            "error": "This review action conflicts with the current action state. Wait for it to finish, then retry.",
        })
    )]
    #[tokio::test]
    async fn keeps_editing_a_deleted_document_a_conflict(
        #[case] route: &str,
        #[case] expected_body: serde_json::Value,
    ) {
        let temp_dir = TempDir::new().expect("fixture directory should be created");
        // A deleted path cannot be canonicalized, so its kind is only recognized
        // under a root that is already canonical.
        let root = temp_dir
            .path()
            .canonicalize()
            .expect("fixture directory should resolve");
        let roots = ReviewDocumentRoots {
            pr_draft: root.join("pr-body-draft"),
            issue_agent: root.join("gh-issue-agent"),
            pr_review: root.join("gh-pr-review"),
        };
        let document_path = roots
            .issue_agent
            .join("sample-owner/sample-repo/7319/comments/new_example.md");
        std::fs::create_dir_all(document_path.parent().expect("comment has a parent"))
            .expect("comment directory should be created");
        std::fs::write(&document_path, "Example comment.")
            .expect("comment document should be written");
        let _review_lock =
            LockGuard::acquire(&document_path).expect("review lock should be acquired");
        let revision = current_revision(&document_path);
        std::fs::remove_file(&document_path).expect("comment document should be removed");
        let session = session_with_review(&document_path);
        let app = router_with_path_roots_and_pr_number_lookup(
            move |_| Ok(Some(session.clone())),
            roots,
            no_pull_request_number_lookup(),
        );
        let request = Request::post(format!("/sessions/fixture-session/{route}"))
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::json!({
                    "id": "fixture-review",
                    "revision": revision,
                    "frontmatter": {"submit": false},
                    "body": "Example comment.",
                    "action": "post_comment",
                })
                .to_string(),
            ))
            .expect("request should be valid");

        assert_eq!(
            send(&app, request).await,
            (StatusCode::CONFLICT, expected_body),
        );
    }

    fn router_with_editor(
        session: Session,
        roots: ReviewDocumentRoots,
        unsaved_input: UnsavedInput,
    ) -> axum::Router {
        router_with_action_executor(
            move |_| Ok(Some(session.clone())),
            roots,
            Arc::new(|_, _| Box::pin(async { anyhow::bail!("no action should run") })),
            no_issue_title_lookup(),
            no_pull_request_number_lookup(),
            Arc::new(move |_: &Path| unsaved_input),
        )
    }

    fn unresponsive_editor_body() -> serde_json::Value {
        serde_json::json!({
            "code": "review_editor_unresponsive",
            "error": "The editor in tmux is not responding and may have unsaved input. Try again, or discard that input to continue.",
        })
    }

    fn unsaved_input_body() -> serde_json::Value {
        serde_json::json!({
            "code": "review_editor_unsaved",
            "error": "The editor in tmux has unsaved input. Save or discard it in tmux, then try the action again.",
        })
    }

    fn draft_changed_body() -> serde_json::Value {
        serde_json::json!({
            "code": "review_document_changed",
            "error": "This draft changed after it was opened. Refresh the draft and try the action again.",
        })
    }

    #[cfg(unix)]
    #[rstest]
    #[case::finish(
        "review-document/finish",
        UnsavedInput::Present,
        false,
        None,
        unsaved_input_body()
    )]
    #[case::finish_by_id(
        "review-documents/fixture-review/finish",
        UnsavedInput::Present,
        false,
        None,
        unsaved_input_body()
    )]
    #[case::direct_action(
        "review-document/action",
        UnsavedInput::Present,
        false,
        None,
        unsaved_input_body()
    )]
    #[case::discard_does_not_cover_reported_input(
        "review-document/finish",
        UnsavedInput::Present,
        true,
        None,
        unsaved_input_body()
    )]
    #[case::unresponsive_finish(
        "review-document/finish",
        UnsavedInput::Unresponsive,
        false,
        None,
        unresponsive_editor_body()
    )]
    #[case::unresponsive_finish_by_id(
        "review-documents/fixture-review/finish",
        UnsavedInput::Unresponsive,
        false,
        None,
        unresponsive_editor_body()
    )]
    #[case::unresponsive_direct_action(
        "review-document/action",
        UnsavedInput::Unresponsive,
        false,
        None,
        unresponsive_editor_body()
    )]
    #[case::stale_finish(
        "review-document/finish",
        UnsavedInput::Present,
        false,
        Some("Saved in tmux."),
        draft_changed_body()
    )]
    #[case::stale_direct_action(
        "review-document/action",
        UnsavedInput::Present,
        false,
        Some("Saved in tmux."),
        draft_changed_body()
    )]
    #[tokio::test]
    async fn refuses_to_end_a_review_whose_editor_may_hold_input(
        #[case] route: &str,
        #[case] unsaved_input: UnsavedInput,
        #[case] discard: bool,
        #[case] saved_after_opening: Option<&str>,
        #[case] expected_body: serde_json::Value,
        running_pr_draft: (TempDir, ReviewDocumentRoots, PathBuf, Session, LockGuard),
    ) {
        use std::os::unix::fs::OpenOptionsExt;

        let (_temp_dir, roots, document_path, session, _review_lock) = running_pr_draft;
        let revision = current_revision(&document_path);
        if let Some(saved) = saved_after_opening {
            std::fs::write(&document_path, saved).expect("document should be saved");
        }
        let mut finish_reader = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(finish_request_fifo_path(&document_path))
            .expect("finish request FIFO reader should be opened");
        let request = Request::post(format!("/sessions/fixture-session/{route}"))
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::json!({
                    "id": "fixture-review",
                    "revision": revision,
                    "frontmatter": {"steps": {"submit": false}},
                    "body": "Edited in watch-web.",
                    "action": "create_pr",
                    "discardUnresponsiveEditor": discard,
                })
                .to_string(),
            ))
            .expect("request should be valid");

        let response = send(&router_with_editor(session, roots, unsaved_input), request).await;
        let signaled_bytes = read_fifo_signal_or_pending(&mut finish_reader, &mut [0_u8; 1])
            .expect("finish request FIFO read should succeed");

        assert_eq!(
            (
                response,
                signaled_bytes,
                std::fs::read_to_string(&document_path)
                    .expect("fixture document should be readable"),
            ),
            (
                (StatusCode::CONFLICT, expected_body),
                0,
                saved_after_opening.unwrap_or("Fixture draft.").to_string(),
            ),
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[tokio::test]
    async fn finish_returns_conflict_when_review_process_rejects_unsaved_input(
        running_pr_draft: (TempDir, ReviewDocumentRoots, PathBuf, Session, LockGuard),
    ) {
        use std::os::unix::fs::OpenOptionsExt;

        let (_temp_dir, roots, document_path, session, _review_lock) = running_pr_draft;
        let mut finish_reader = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(finish_request_fifo_path(&document_path))
            .expect("finish request FIFO reader should be opened");
        let app = router_with_action_executor(
            move |_| Ok(Some(session.clone())),
            roots,
            Arc::new(|_, _| Box::pin(async { anyhow::bail!("no action should run") })),
            no_issue_title_lookup(),
            no_pull_request_number_lookup(),
            Arc::new(|_: &Path| UnsavedInput::None),
        );
        let request = Request::post("/sessions/fixture-session/review-document/finish")
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::json!({
                    "id": "fixture-review",
                    "revision": current_revision(&document_path),
                    "frontmatter": {"steps": {"submit": false}},
                    "body": "Saved before the finish was rejected.",
                })
                .to_string(),
            ))
            .expect("request should be valid");
        let finish_task = tokio::spawn(async move { send(&app, request).await });
        let started_at = std::time::Instant::now();
        let mut finish_signal = [0_u8; 1];
        let finish_bytes_read = loop {
            let bytes_read = read_fifo_signal_or_pending(&mut finish_reader, &mut finish_signal)
                .expect("finish request FIFO read should succeed");
            if bytes_read > 0 || started_at.elapsed() >= Duration::from_secs(2) {
                break bytes_read;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        if finish_bytes_read > 0 {
            crate::shared::human_in_the_loop::signal_fifo_with_byte(
                &finish_ack_fifo_path(&document_path),
                b'2',
            );
        }
        let response = finish_task.await.expect("finish task should not panic");

        assert_eq!(
            (
                finish_bytes_read,
                finish_signal,
                response,
                std::fs::read_to_string(&document_path).expect("saved document should be readable"),
            ),
            (
                1,
                *b"0",
                (StatusCode::CONFLICT, unsaved_input_body(),),
                indoc! {"
                    ---
                    steps:
                      submit: false
                    ---
                    Saved before the finish was rejected."}
                .to_string(),
            ),
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[case::save("review-document/save")]
    #[case::save_by_id("review-documents/fixture-review/save")]
    #[tokio::test]
    async fn saves_while_the_editor_has_unsaved_input(
        #[case] route: &str,
        running_pr_draft: (TempDir, ReviewDocumentRoots, PathBuf, Session, LockGuard),
    ) {
        let (_temp_dir, roots, document_path, session, _review_lock) = running_pr_draft;
        let request = Request::post(format!("/sessions/fixture-session/{route}"))
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::json!({
                    "id": "fixture-review",
                    "revision": current_revision(&document_path),
                    "frontmatter": null,
                    "body": "Edited in watch-web.",
                })
                .to_string(),
            ))
            .expect("request should be valid");

        let response = send(
            &router_with_editor(session, roots, UnsavedInput::Present),
            request,
        )
        .await;

        assert_eq!(
            (
                response,
                std::fs::read_to_string(&document_path)
                    .expect("fixture document should be readable"),
            ),
            (
                (
                    StatusCode::OK,
                    serde_json::json!({
                        "success": true,
                        "revision": review_document_revision(b"Edited in watch-web."),
                    }),
                ),
                "Edited in watch-web.".to_string(),
            ),
        );
    }

    /// Without a process ID line, so that no signal is sent.
    const RECORDED_EDITOR: &str = indoc! {"
        /run/nvim.sock
        /opt/nvim/bin/nvim
    "};

    #[cfg(unix)]
    #[rstest]
    #[tokio::test]
    async fn keeps_the_editor_record_when_the_finish_request_cannot_be_sent(
        running_pr_draft: (TempDir, ReviewDocumentRoots, PathBuf, Session, LockGuard),
    ) {
        let (_temp_dir, roots, document_path, session, _review_lock) = running_pr_draft;
        let mut record_path = document_path.clone().into_os_string();
        record_path.push(".nvim-server");
        let record_path = PathBuf::from(record_path);
        std::fs::write(&record_path, RECORDED_EDITOR).expect("editor record should be written");
        // Nothing reads the finish request FIFO, so signaling it fails.
        let app = router_with_editor(session, roots, UnsavedInput::Unresponsive);
        let request = Request::post("/sessions/fixture-session/review-document/finish")
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::json!({
                    "id": "fixture-review",
                    "revision": current_revision(&document_path),
                    "frontmatter": {"steps": {"submit": false}},
                    "body": "Edited in watch-web.",
                    "discardUnresponsiveEditor": true,
                })
                .to_string(),
            ))
            .expect("request should be valid");

        let (status, _) = send(&app, request).await;

        assert_eq!(
            (status, std::fs::read_to_string(&record_path).ok()),
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Some(RECORDED_EDITOR.to_string())
            ),
        );
    }

    #[cfg(unix)]
    #[rstest]
    #[case::ended("review-document/finish", b'0', StatusCode::OK, false)]
    #[case::ended_by_id("review-documents/fixture-review/finish", b'0', StatusCode::OK, false)]
    #[case::handler_failed_after_the_editor_ended(
        "review-document/finish",
        b'1',
        StatusCode::INTERNAL_SERVER_ERROR,
        false
    )]
    #[case::rejected_by_the_review_process(
        "review-document/action",
        b'2',
        StatusCode::CONFLICT,
        true
    )]
    #[case::unknown_acknowledgement(
        "review-document/finish",
        b'x',
        StatusCode::INTERNAL_SERVER_ERROR,
        true
    )]
    #[tokio::test]
    async fn discards_an_unresponsive_editor_and_keeps_its_record_unless_the_review_ends(
        #[case] route: &str,
        #[case] acknowledgement: u8,
        #[case] expected_status: StatusCode,
        #[case] record_restored: bool,
        running_pr_draft: (TempDir, ReviewDocumentRoots, PathBuf, Session, LockGuard),
    ) {
        use std::os::unix::fs::OpenOptionsExt;

        let (_temp_dir, roots, document_path, session, _review_lock) = running_pr_draft;
        let mut record_path = document_path.clone().into_os_string();
        record_path.push(".nvim-server");
        let record_path = PathBuf::from(record_path);
        std::fs::write(&record_path, RECORDED_EDITOR).expect("editor record should be written");
        let mut finish_reader = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(finish_request_fifo_path(&document_path))
            .expect("finish request FIFO reader should be opened");
        let app = router_with_editor(session, roots, UnsavedInput::Unresponsive);
        let request = Request::post(format!("/sessions/fixture-session/{route}"))
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::json!({
                    "id": "fixture-review",
                    "revision": current_revision(&document_path),
                    "frontmatter": {"steps": {"submit": false}},
                    "body": "Edited in watch-web.",
                    "action": "create_pr",
                    "discardUnresponsiveEditor": true,
                })
                .to_string(),
            ))
            .expect("request should be valid");
        let finish_task = tokio::spawn(async move { send(&app, request).await });
        let started_at = std::time::Instant::now();
        let finish_bytes_read = loop {
            let bytes_read = read_fifo_signal_or_pending(&mut finish_reader, &mut [0_u8; 1])
                .expect("finish request FIFO read should succeed");
            if bytes_read > 0 || started_at.elapsed() >= Duration::from_secs(2) {
                break bytes_read;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        let record_when_signaled = record_path.exists();
        if finish_bytes_read > 0 {
            crate::shared::human_in_the_loop::signal_fifo_with_byte(
                &finish_ack_fifo_path(&document_path),
                acknowledgement,
            );
        }
        let (status, _) = finish_task.await.expect("finish task should not panic");

        assert_eq!(
            (
                finish_bytes_read,
                record_when_signaled,
                status,
                std::fs::read_to_string(&record_path).ok(),
            ),
            (
                1,
                false,
                expected_status,
                record_restored.then(|| RECORDED_EDITOR.to_string()),
            ),
        );
    }
}
