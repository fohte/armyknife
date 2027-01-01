use std::path::Path;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use serde::{Deserialize, Serialize};

use crate::commands::agent::vibe::{repo_identity_for_path, repo_vibe_allowed};
use crate::commands::agent::watch_web::paths::normalize_directory;
use crate::shared::config::{Config, load_config_or_default};

type VibeAccessLookup = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

pub(super) fn router() -> Router {
    router_with(repo_identity_for_path, load_config_or_default)
}

fn router_with(
    repo_identity: impl Fn(&Path) -> Option<(String, String)> + Send + Sync + 'static,
    load_config: impl Fn() -> Config + Send + Sync + 'static,
) -> Router {
    let lookup: VibeAccessLookup = Arc::new(move |directory| {
        let identity = repo_identity(directory);
        repo_vibe_allowed(
            identity
                .as_ref()
                .map(|(owner, repo)| (owner.as_str(), repo.as_str())),
            &load_config(),
        )
    });
    Router::new()
        .route("/vibe-access", get(vibe_access))
        .with_state(lookup)
}

#[derive(Deserialize)]
struct VibeAccessQuery {
    directory: String,
}

#[derive(Serialize)]
struct VibeAccessResponse {
    allowed: bool,
}

async fn vibe_access(
    State(lookup): State<VibeAccessLookup>,
    Query(query): Query<VibeAccessQuery>,
) -> Result<Json<VibeAccessResponse>, StatusCode> {
    let directory = normalize_directory(
        &query.directory,
        crate::shared::dirs::home_dir().as_deref(),
    )
    .map_err(|error| {
        tracing::warn!(directory = %query.directory, %error, "invalid vibe access directory");
        StatusCode::BAD_REQUEST
    })?;

    tokio::task::spawn_blocking(move || lookup(&directory))
        .await
        .map(|allowed| Json(VibeAccessResponse { allowed }))
        .map_err(|error| {
            tracing::warn!(%error, "failed to check vibe access");
            StatusCode::INTERNAL_SERVER_ERROR
        })
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use indoc::indoc;
    use rstest::rstest;
    use serde_json::{Value, json};
    use tempfile::TempDir;
    use tower::ServiceExt;

    use super::*;

    async fn request(identity: Option<(&str, &str)>, directory: &Path) -> (StatusCode, Value) {
        let identity = identity.map(|(owner, repo)| (owner.to_owned(), repo.to_owned()));
        let router = router_with(
            move |_| identity.clone(),
            || {
                serde_yaml::from_str(indoc! {"
                    repos:
                      example-owner/allowed:
                        vibe: true
                "})
                .unwrap()
            },
        );
        let uri = format!("/vibe-access?directory={}", directory.display());
        let response = router
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    #[rstest]
    #[case::allowed_repository(Some(("example-owner", "allowed")), true)]
    #[case::other_repository(Some(("example-owner", "other")), false)]
    #[case::unidentified_repository(None, false)]
    #[tokio::test]
    async fn reports_whether_the_repository_allows_vibe_mode(
        #[case] identity: Option<(&str, &str)>,
        #[case] allowed: bool,
    ) {
        let directory = TempDir::new().unwrap();

        assert_eq!(
            request(identity, directory.path()).await,
            (StatusCode::OK, json!({ "allowed": allowed })),
        );
    }

    #[tokio::test]
    async fn rejects_a_missing_directory() {
        let directory = TempDir::new().unwrap();

        assert_eq!(
            request(
                Some(("example-owner", "allowed")),
                &directory.path().join("missing"),
            )
            .await,
            (StatusCode::BAD_REQUEST, Value::Null),
        );
    }
}
