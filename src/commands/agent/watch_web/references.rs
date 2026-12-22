//! `POST /api/references`: data for what conversations refer to and the session list does not
//! carry. Each kind of reference has its own key in the request and the response, and its own
//! lookup module.

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use super::sessions::{ReferencedSessions, SessionView};

#[derive(Deserialize)]
struct ReferencesRequest {
    #[serde(default)]
    sessions: Vec<String>,
    /// Asks outside services before answering. Without it, the answer holds only what is
    /// recorded or cached here.
    #[serde(default)]
    wait: bool,
}

#[derive(Serialize)]
struct ReferencesResponse {
    sessions: Vec<SessionView>,
}

pub(super) fn router(sessions: ReferencedSessions) -> Router {
    Router::new()
        .route("/references", post(references))
        .with_state(sessions)
}

async fn references(
    State(sessions): State<ReferencedSessions>,
    Json(request): Json<ReferencesRequest>,
) -> Result<Json<ReferencesResponse>, StatusCode> {
    Ok(Json(ReferencesResponse {
        sessions: sessions.lookup(&request.sessions, request.wait).await?,
    }))
}
