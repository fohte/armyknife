//! `POST /api/references`: data for what conversations refer to and the session list does not
//! carry. Each kind of reference has its own key in the request and the response, and its own
//! lookup module.

mod files;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use super::sessions::{ReferencedSessions, SessionView};
use crate::commands::agent::store::WatchWebReadStore;

#[derive(Deserialize)]
struct ReferencesRequest {
    #[serde(default)]
    sessions: Vec<String>,
    #[serde(default)]
    files: Vec<files::FileReference>,
    /// Asks outside services before answering. Without it, the answer holds only what is
    /// recorded or cached here.
    #[serde(default)]
    wait: bool,
}

#[derive(Serialize)]
struct ReferencesResponse {
    sessions: Vec<SessionView>,
    files: Vec<files::FileReference>,
}

pub(super) fn router(sessions: ReferencedSessions, store: WatchWebReadStore) -> Router {
    Router::new()
        .route("/references", post(references))
        .with_state((sessions, store.clone()))
        .route("/references/file", get(files::content))
        .with_state(store)
}

async fn references(
    State((sessions, store)): State<(ReferencedSessions, WatchWebReadStore)>,
    Json(request): Json<ReferencesRequest>,
) -> Result<Json<ReferencesResponse>, StatusCode> {
    Ok(Json(ReferencesResponse {
        sessions: sessions.lookup(&request.sessions, request.wait).await?,
        files: files::lookup(store, request.files).await?,
    }))
}
