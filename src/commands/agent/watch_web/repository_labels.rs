use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;

use super::repository_component::is_repository_component;
use crate::infra::github::GitHubClient;

type RepositoryLabelsFuture = Pin<Box<dyn Future<Output = anyhow::Result<Vec<String>>> + Send>>;
type RepositoryLabelsLookup = Arc<dyn Fn(String, String) -> RepositoryLabelsFuture + Send + Sync>;

pub(super) fn router() -> Router {
    router_with_lookup(Arc::new(|owner, repo| {
        Box::pin(async move {
            let client = tokio::task::spawn_blocking(GitHubClient::get).await??;
            client.get_repository_labels(&owner, &repo).await
        })
    }))
}

fn router_with_lookup(lookup: RepositoryLabelsLookup) -> Router {
    Router::new()
        .route(
            "/repositories/{owner}/{repo}/labels",
            get(repository_labels),
        )
        .with_state(RepositoryLabelsState { lookup })
}

#[derive(Clone)]
struct RepositoryLabelsState {
    lookup: RepositoryLabelsLookup,
}

async fn repository_labels(
    State(state): State<RepositoryLabelsState>,
    Path((owner, repo)): Path<(String, String)>,
) -> Result<Json<Vec<String>>, StatusCode> {
    if !is_repository_component(&owner) || !is_repository_component(&repo) {
        return Err(StatusCode::BAD_REQUEST);
    }

    (state.lookup)(owner.clone(), repo.clone())
        .await
        .map(Json)
        .map_err(|error| {
            tracing::warn!(%owner, %repo, %error, "failed to load repository labels");
            StatusCode::BAD_GATEWAY
        })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use rstest::rstest;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;

    #[derive(Default)]
    struct RecordedLookup {
        calls: Mutex<Vec<(String, String)>>,
    }

    fn router_for_result(
        result: anyhow::Result<Vec<String>>,
        calls: Arc<RecordedLookup>,
    ) -> Router {
        router_with_lookup(Arc::new(move |owner, repo| {
            let calls = Arc::clone(&calls);
            let result = match &result {
                Ok(labels) => Ok(labels.clone()),
                Err(error) => Err(anyhow::anyhow!(error.to_string())),
            };
            Box::pin(async move {
                calls.calls.lock().unwrap().push((owner, repo));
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
    async fn returns_repository_label_names() {
        let calls = Arc::new(RecordedLookup::default());
        let router = router_for_result(
            Ok(vec![
                "fixture-label-one".to_owned(),
                "fixture-label-two".to_owned(),
            ]),
            calls.clone(),
        );

        let (status, body) = get(&router, "/repositories/sample-owner/sample-repo/labels").await;

        assert_eq!(
            (status, body, calls.calls.lock().unwrap().clone()),
            (
                StatusCode::OK,
                json!(["fixture-label-one", "fixture-label-two"]),
                vec![("sample-owner".to_owned(), "sample-repo".to_owned())],
            ),
        );
    }

    #[rstest]
    #[case::invalid_owner("/repositories/bad%20owner/sample-repo/labels")]
    #[case::invalid_repository("/repositories/sample-owner/bad%20repo/labels")]
    #[case::dot_dot_owner("/repositories/%2E%2E/sample-repo/labels")]
    #[case::dot_dot_repository("/repositories/sample-owner/%2E%2E/labels")]
    #[tokio::test]
    async fn rejects_invalid_repository_components_without_loading_labels(#[case] uri: &str) {
        let calls = Arc::new(RecordedLookup::default());
        let router = router_for_result(Ok(Vec::new()), calls.clone());

        let (status, body) = get(&router, uri).await;

        assert_eq!(
            (status, body, calls.calls.lock().unwrap().clone()),
            (StatusCode::BAD_REQUEST, Value::Null, Vec::new()),
        );
    }

    #[tokio::test]
    async fn returns_bad_gateway_when_github_fails() {
        let calls = Arc::new(RecordedLookup::default());
        let router = router_for_result(Err(anyhow::anyhow!("request failed")), calls.clone());

        let (status, body) = get(&router, "/repositories/sample-owner/sample-repo/labels").await;

        assert_eq!(
            (status, body, calls.calls.lock().unwrap().clone()),
            (
                StatusCode::BAD_GATEWAY,
                Value::Null,
                vec![("sample-owner".to_owned(), "sample-repo".to_owned())],
            ),
        );
    }
}
