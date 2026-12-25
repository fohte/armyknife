//! `POST /api/references`: data for what conversations refer to and the session list does not
//! carry. Each kind of reference has its own key in the request and the response, and its own
//! lookup module.

mod cache;
mod cards;
mod files;
mod github;
mod task_sessions;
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
use self::task_sessions::{TaskSessionIds, TaskSessions};
use self::tasks::{TaskNumber, TaskReference};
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
    /// tq task UUIDs whose numbers are wanted. Apart from `tasks` so that a failure here
    /// leaves the answers for numbers alone.
    #[serde(default, rename = "taskIds")]
    task_ids: Vec<String>,
    /// tq task numbers whose linked sessions are wanted. Apart from `tasks` because each
    /// number costs one `tq` run.
    #[serde(default, rename = "taskSessions")]
    task_sessions: Vec<u32>,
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
    files: Vec<files::FoundFile>,
    tasks: Lookup<u32, TaskReference>,
    #[serde(rename = "taskIds")]
    task_ids: Lookup<String, TaskNumber>,
    #[serde(rename = "taskSessions")]
    task_sessions: Lookup<u32, TaskSessions<SessionView>>,
    github: Lookup<String, GithubReference>,
    cards: Lookup<String, CardReference>,
}

#[derive(Clone)]
struct References {
    sessions: ReferencedSessions,
    tasks: Arc<AnswerCache<u32, TaskReference>>,
    task_ids: Arc<AnswerCache<String, TaskNumber>>,
    task_sessions: Arc<AnswerCache<u32, TaskSessionIds>>,
    github: Arc<AnswerCache<String, GithubReference>>,
    read_store: WatchWebReadStore,
}

pub(super) fn router(sessions: ReferencedSessions, read_store: WatchWebReadStore) -> Router {
    Router::new()
        .route("/references", post(references))
        .with_state(References {
            sessions,
            tasks: Arc::default(),
            task_ids: Arc::default(),
            task_sessions: Arc::default(),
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
    let wait = request.wait;
    let referenced = &state.sessions;
    let (sessions, files, tasks, task_ids, task_sessions, github, cards) = tokio::join!(
        state.sessions.lookup(&request.sessions, request.wait),
        files::lookup(state.read_store.clone(), request.files),
        state
            .tasks
            .lookup(&request.tasks, request.wait, tasks::fetch),
        state
            .task_ids
            .lookup(&request.task_ids, request.wait, tasks::fetch_numbers),
        task_sessions::lookup(
            &state.task_sessions,
            &request.task_sessions,
            wait,
            task_sessions::ask_tq,
            |ids| async move { referenced.lookup(&ids, wait).await },
            SessionView::id,
        ),
        state
            .github
            .lookup(&request.github, request.wait, github::fetch),
        cards::lookup(&state.read_store, &request.cards),
    );
    Ok(Json(ReferencesResponse {
        sessions: sessions?,
        files: files?,
        tasks,
        task_ids,
        task_sessions: task_sessions?,
        github,
        cards: cards?,
    }))
}
