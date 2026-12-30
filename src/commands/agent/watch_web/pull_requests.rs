use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use serde::{Deserialize, Serialize};

use crate::commands::agent::watch_web::paths::normalize_directory;
use crate::infra::git::{GitError, github_owner_and_repo, open_repo_at_if_present};
use crate::infra::github::{GitHubClient, OpenPullRequest};

type PullRequestsFuture =
    Pin<Box<dyn Future<Output = anyhow::Result<Vec<OpenPullRequest>>> + Send>>;
type PullRequestsLookup = Arc<dyn Fn(PathBuf) -> PullRequestsFuture + Send + Sync>;

pub(super) fn router() -> Router {
    router_with_lookup(Arc::new(|directory| {
        Box::pin(async move {
            let Some((owner, repo)) =
                tokio::task::spawn_blocking(move || repository_identity(&directory)).await??
            else {
                return Ok(Vec::new());
            };
            let client = tokio::task::spawn_blocking(GitHubClient::get).await??;
            client.list_open_pull_requests(&owner, &repo).await
        })
    }))
}

fn router_with_lookup(lookup: PullRequestsLookup) -> Router {
    Router::new()
        .route("/pull-requests", get(pull_requests))
        .with_state(PullRequestsState { lookup })
}

#[derive(Clone)]
struct PullRequestsState {
    lookup: PullRequestsLookup,
}

#[derive(Deserialize)]
struct PullRequestsQuery {
    directory: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PullRequestsResponse {
    pull_requests: Vec<OpenPullRequest>,
}

async fn pull_requests(
    State(state): State<PullRequestsState>,
    Query(query): Query<PullRequestsQuery>,
) -> Result<Json<PullRequestsResponse>, StatusCode> {
    let directory = normalize_directory(
        &query.directory,
        crate::shared::dirs::home_dir().as_deref(),
    )
    .map_err(|error| {
        tracing::warn!(directory = %query.directory, %error, "invalid pull requests directory");
        StatusCode::BAD_REQUEST
    })?;

    let directory_label = directory.display().to_string();
    (state.lookup)(directory)
        .await
        .map(|pull_requests| Json(PullRequestsResponse { pull_requests }))
        .map_err(|error| {
            tracing::warn!(
                directory = %directory_label,
                error = %format!("{error:#}"),
                "failed to load pull requests"
            );
            StatusCode::BAD_GATEWAY
        })
}

fn repository_identity(directory: &std::path::Path) -> anyhow::Result<Option<(String, String)>> {
    let Some(repo) = open_repo_at_if_present(directory)? else {
        return Ok(None);
    };
    let repo = repo.main_repo()?;
    match github_owner_and_repo(&repo) {
        Ok(identity) => Ok(Some(identity)),
        Err(error) if is_unsupported_origin(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

fn is_unsupported_origin(error: &anyhow::Error) -> bool {
    error.downcast_ref::<GitError>().is_some_and(|error| {
        matches!(
            error,
            GitError::NoOriginRemote | GitError::InvalidGitHubUrl(_)
        )
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use rstest::rstest;
    use serde_json::{Value, json};
    use tempfile::TempDir;
    use tower::ServiceExt;

    use super::*;

    #[derive(Clone, Copy)]
    enum OriginFailure {
        Missing,
        NonGitHub,
        GitCommand,
    }

    #[rstest]
    #[case::missing_remote(OriginFailure::Missing, true)]
    #[case::non_github_remote(OriginFailure::NonGitHub, true)]
    #[case::git_command_failure(OriginFailure::GitCommand, false)]
    fn classifies_only_missing_or_non_github_origins_as_empty(
        #[case] failure: OriginFailure,
        #[case] expected: bool,
    ) {
        let error: anyhow::Error = match failure {
            OriginFailure::Missing => GitError::NoOriginRemote.into(),
            OriginFailure::NonGitHub => GitError::InvalidGitHubUrl("fixture-url".to_owned()).into(),
            OriginFailure::GitCommand => {
                GitError::CommandFailed("fixture failure".to_owned()).into()
            }
        };

        assert_eq!(is_unsupported_origin(&error), expected);
    }

    #[derive(Default)]
    struct RecordedLookup {
        directories: Mutex<Vec<PathBuf>>,
    }

    fn router_for_result(
        result: anyhow::Result<Vec<OpenPullRequest>>,
        recorded: Arc<RecordedLookup>,
    ) -> Router {
        router_with_lookup(Arc::new(move |directory| {
            let recorded = Arc::clone(&recorded);
            let result = match &result {
                Ok(pull_requests) => Ok(pull_requests.clone()),
                Err(error) => Err(anyhow::anyhow!(error.to_string())),
            };
            Box::pin(async move {
                recorded.directories.lock().unwrap().push(directory);
                result
            })
        }))
    }

    async fn get(router: &Router, uri: &str) -> (StatusCode, Value) {
        let response = router
            .clone()
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn returns_open_pull_requests_for_the_normalized_directory() {
        let directory = TempDir::new().unwrap();
        let recorded = Arc::new(RecordedLookup::default());
        let router = router_for_result(
            Ok(vec![OpenPullRequest {
                number: 12,
                title: "Sample change".to_owned(),
                branch: "topic-a".to_owned(),
                url: "https://github.com/sample-owner/sample-repo/pull/12".to_owned(),
                is_draft: false,
                updated_at: "2026-01-02T03:04:05Z".parse().unwrap(),
            }]),
            recorded.clone(),
        );

        let uri = format!("/pull-requests?directory={}", directory.path().display());
        let (status, body) = get(&router, &uri).await;

        assert_eq!(
            (status, body, recorded.directories.lock().unwrap().clone()),
            (
                StatusCode::OK,
                json!({
                    "pullRequests": [{
                        "number": 12,
                        "title": "Sample change",
                        "branch": "topic-a",
                        "url": "https://github.com/sample-owner/sample-repo/pull/12",
                        "isDraft": false,
                        "updatedAt": "2026-01-02T03:04:05Z",
                    }],
                }),
                vec![directory.path().canonicalize().unwrap()],
            ),
        );
    }

    #[tokio::test]
    async fn returns_bad_request_for_an_invalid_directory() {
        let recorded = Arc::new(RecordedLookup::default());
        let router = router_for_result(Ok(Vec::new()), recorded.clone());

        let (status, body) = get(
            &router,
            "/pull-requests?directory=/path-that-does-not-exist",
        )
        .await;

        assert_eq!(
            (status, body, recorded.directories.lock().unwrap().clone()),
            (StatusCode::BAD_REQUEST, Value::Null, Vec::new()),
        );
    }

    #[tokio::test]
    async fn returns_bad_gateway_when_loading_pull_requests_fails() {
        let directory = TempDir::new().unwrap();
        let router = router_for_result(
            Err(anyhow::anyhow!("GitHub request failed")),
            Arc::new(RecordedLookup::default()),
        );

        let uri = format!("/pull-requests?directory={}", directory.path().display());
        let (status, body) = get(&router, &uri).await;

        assert_eq!((status, body), (StatusCode::BAD_GATEWAY, Value::Null));
    }
}
