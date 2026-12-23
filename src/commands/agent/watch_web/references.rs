//! `POST /api/references`: data for what conversations refer to and the session list does not
//! carry. Each kind of reference has its own key in the request and the response, and its own
//! lookup module.

mod cache;
mod cards;
mod files;
mod github;
mod tasks;

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use self::cache::{AnswerCache, Lookup};
use self::cards::CardReference;
use self::github::GithubReference;
use self::tasks::TaskReference;
use super::sessions::{ReferencedSessions, SessionView};
use crate::commands::agent::store::WatchWebReadStore;

#[derive(Deserialize)]
struct ReferencesRequest {
    #[serde(default)]
    sessions: Vec<String>,
    #[serde(default)]
    files: Vec<files::FileReference>,
    /// tq task numbers.
    #[serde(default)]
    tasks: Vec<u32>,
    /// GitHub issues and pull requests as `<owner>/<repo>#<number>`.
    #[serde(default)]
    github: Vec<String>,
    /// Proposal and to-do cards as `<session-id>/proposal-<seq>` and `<session-id>/todo-<seq>`.
    #[serde(default)]
    cards: Vec<String>,
    /// Asks outside services before answering. Without it, the answer holds only what is
    /// recorded or cached here.
    #[serde(default)]
    wait: bool,
}

#[derive(Serialize)]
struct ReferencesResponse {
    sessions: Vec<SessionView>,
    files: Vec<files::FileReference>,
    tasks: Lookup<u32, TaskReference>,
    github: Lookup<String, GithubReference>,
    cards: Lookup<String, CardReference>,
}

#[derive(Clone)]
struct References {
    sessions: ReferencedSessions,
    tasks: Arc<AnswerCache<u32, TaskReference>>,
    github: Arc<AnswerCache<String, GithubReference>>,
    read_store: WatchWebReadStore,
}

pub(super) fn router(sessions: ReferencedSessions, read_store: WatchWebReadStore) -> Router {
    Router::new()
        .route("/references", post(references))
        .with_state(References {
            sessions,
            tasks: Arc::default(),
            github: Arc::default(),
            read_store: read_store.clone(),
        })
        .route("/references/file", get(files::content))
        .with_state(read_store)
}

async fn references(
    State(state): State<References>,
    Json(request): Json<ReferencesRequest>,
) -> Result<Json<ReferencesResponse>, StatusCode> {
    let (sessions, files, tasks, github, cards) = tokio::join!(
        state.sessions.lookup(&request.sessions, request.wait),
        files::lookup(state.read_store.clone(), request.files),
        state
            .tasks
            .lookup(&request.tasks, request.wait, tasks::fetch),
        state
            .github
            .lookup(&request.github, request.wait, github::fetch),
        cards::lookup(&state.read_store, &request.cards),
    );
    Ok(Json(ReferencesResponse {
        sessions: sessions?,
        files: files?,
        tasks,
        github,
        cards: cards?,
    }))
}
