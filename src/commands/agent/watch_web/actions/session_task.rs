//! `POST /sessions/{id}/task`: gives a session a tq task, either a new one or an existing one.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;

use super::super::session_state::{
    LinkedTqTask, LiveTqBlockerOperations, TqBlockerOperations, TqOperation, saved_primary_task_id,
};
use super::support::{Success, load_session, resolve_sessions_dir, run_blocking};
use super::{ActionState, ApiError, KeyedMutexRegistry};
use crate::commands::agent::types::{Engine, Session};
use crate::infra::tq::{TqClient, TqSessionProvider};

pub(super) trait SessionTaskOperations: Send + Sync {
    fn find(
        &self,
        session_id: String,
        primary_task_id: Option<String>,
    ) -> TqOperation<Option<LinkedTqTask>>;
    fn create(&self, title: String, label: Option<String>) -> TqOperation<LinkedTqTask>;
    fn link(
        &self,
        provider: TqSessionProvider,
        session_id: String,
        task_id: String,
    ) -> TqOperation<()>;
}

struct LiveSessionTaskOperations;

impl SessionTaskOperations for LiveSessionTaskOperations {
    fn find(
        &self,
        session_id: String,
        primary_task_id: Option<String>,
    ) -> TqOperation<Option<LinkedTqTask>> {
        LiveTqBlockerOperations.find_task_for_session(session_id, primary_task_id)
    }

    fn create(&self, title: String, label: Option<String>) -> TqOperation<LinkedTqTask> {
        Box::pin(async move {
            let task =
                tokio::task::spawn_blocking(move || TqClient.create_task(&title, label.as_deref()))
                    .await??;
            Ok(LinkedTqTask {
                id: task.id,
                number: task.number,
            })
        })
    }

    fn link(
        &self,
        provider: TqSessionProvider,
        session_id: String,
        task_id: String,
    ) -> TqOperation<()> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                TqClient.link_session(provider, &session_id, &task_id)
            })
            .await??;
            Ok(())
        })
    }
}

#[derive(Clone)]
pub(super) struct SessionTaskState {
    operations: Arc<dyn SessionTaskOperations>,
    // The value is a task that was created but could not be linked, which a request that was
    // waiting for that creation links instead of creating another.
    locks: KeyedMutexRegistry<String, Option<LinkedTqTask>>,
}

impl SessionTaskState {
    pub(super) fn new(operations: Arc<dyn SessionTaskOperations>) -> Self {
        Self {
            operations,
            locks: KeyedMutexRegistry::default(),
        }
    }
}

impl Default for SessionTaskState {
    fn default() -> Self {
        Self::new(Arc::new(LiveSessionTaskOperations))
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub(super) enum SessionTaskRequest {
    Create { title: String },
    Link { task_id: String },
}

pub(super) async fn set_session_task(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
    Json(request): Json<SessionTaskRequest>,
) -> Result<Response, ApiError> {
    let session = load_session(state.clone(), id).await?;
    // Spawned so that a client that disconnects cannot leave a created task unlinked.
    tokio::spawn(apply(state, session, request))
        .await
        .map_err(ApiError::internal)?
}

async fn apply(
    state: ActionState,
    session: Session,
    request: SessionTaskRequest,
) -> Result<Response, ApiError> {
    match &request {
        SessionTaskRequest::Create { title } if title.trim().is_empty() => {
            return Err(ApiError::bad_request("title cannot be empty"));
        }
        SessionTaskRequest::Link { task_id } if task_id.trim().is_empty() => {
            return Err(ApiError::bad_request("taskId cannot be empty"));
        }
        _ => {}
    }
    let operations = &state.session_tasks.operations;
    let provider = match session.engine {
        Engine::Claude => TqSessionProvider::ClaudeCode,
        Engine::Codex => TqSessionProvider::Codex,
    };
    let session_id = session.session_id.clone();
    let lock = state
        .session_tasks
        .locks
        .get_or_create(session_id.clone())
        .await;
    let mut unlinked = lock.lock().await;

    let response = match request {
        SessionTaskRequest::Link { task_id } => {
            operations
                .link(provider, session_id.clone(), task_id)
                .await?;
            Json(Success::new()).into_response()
        }
        SessionTaskRequest::Create { title } => {
            let primary_task_id = load_primary_task_id(&state, &session_id).await?;
            let task = match operations.find(session_id.clone(), primary_task_id).await? {
                Some(task) => task,
                None => {
                    let task = match unlinked.clone() {
                        Some(task) => task,
                        None => {
                            let label = repository_label(&state, &session).await?;
                            operations.create(title, label).await?
                        }
                    };
                    if let Err(error) = operations
                        .link(provider, session_id.clone(), task.id.clone())
                        .await
                    {
                        tracing::warn!(
                            %session_id,
                            task_id = %task.id,
                            task_number = task.number,
                            error = %format!("{error:#}"),
                            "failed to link a created task to the session"
                        );
                        *unlinked = Some(task.clone());
                        return Ok(link_failed(&task, error));
                    }
                    *unlinked = None;
                    task
                }
            };
            Json(json!({ "taskId": task.id, "taskNumber": task.number })).into_response()
        }
    };
    state
        .pull_request_cache
        .refresh_session_links(&session_id)
        .await;
    Ok(response)
}

/// Names the created task, so that a retry can link it instead of creating another.
fn link_failed(task: &LinkedTqTask, error: anyhow::Error) -> Response {
    let error = ApiError::operation(format!("{error:#}"));
    (
        error.status,
        Json(json!({
            "error": error.message,
            "code": "task_link_failed",
            "taskId": task.id,
            "taskNumber": task.number,
        })),
    )
        .into_response()
}

async fn load_primary_task_id(
    state: &ActionState,
    session_id: &str,
) -> Result<Option<String>, ApiError> {
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let session_id = session_id.to_owned();
    run_blocking(move || saved_primary_task_id(&sessions_dir, &session_id)).await
}

async fn repository_label(
    state: &ActionState,
    session: &Session,
) -> Result<Option<String>, ApiError> {
    let repo_identity = state.repo_identity.clone();
    let cwd = session.cwd.clone();
    run_blocking(move || Ok(repo_identity(&cwd).map(|(_, repo)| format!("dev/{repo}")))).await
}
