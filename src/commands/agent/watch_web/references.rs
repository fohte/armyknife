//! `POST /api/references`: data for what conversations refer to and the session list does not
//! carry. Each kind of reference has its own key in the request and the response, and its own
//! lookup module.

mod cache;
mod github;
mod tasks;

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use self::cache::{AnswerCache, Lookup};
use self::github::GithubReference;
use self::tasks::TaskReference;
use super::sessions::{ReferencedSessions, SessionView};

#[derive(Deserialize)]
struct ReferencesRequest {
    #[serde(default)]
    sessions: Vec<String>,
    /// tq task numbers.
    #[serde(default)]
    tasks: Vec<u32>,
    /// GitHub issues and pull requests as `<owner>/<repo>#<number>`.
    #[serde(default)]
    github: Vec<String>,
    /// Asks outside services before answering. Without it, the answer holds only what is
    /// recorded or cached here.
    #[serde(default)]
    wait: bool,
}

#[derive(Serialize)]
struct ReferencesResponse {
    sessions: Vec<SessionView>,
    tasks: Lookup<u32, TaskReference>,
    github: Lookup<String, GithubReference>,
}

#[derive(Clone)]
struct References {
    sessions: ReferencedSessions,
    tasks: Arc<AnswerCache<u32, TaskReference>>,
    github: Arc<AnswerCache<String, GithubReference>>,
}

pub(super) fn router(sessions: ReferencedSessions) -> Router {
    Router::new()
        .route("/references", post(references))
        .with_state(References {
            sessions,
            tasks: Arc::default(),
            github: Arc::default(),
        })
}

async fn references(
    State(state): State<References>,
    Json(request): Json<ReferencesRequest>,
) -> Result<Json<ReferencesResponse>, StatusCode> {
    let (sessions, tasks, github) = tokio::join!(
        state.sessions.lookup(&request.sessions, request.wait),
        state
            .tasks
            .lookup(&request.tasks, request.wait, tasks::fetch),
        state
            .github
            .lookup(&request.github, request.wait, github::fetch),
    );
    Ok(Json(ReferencesResponse {
        sessions: sessions?,
        tasks,
        github,
    }))
}
