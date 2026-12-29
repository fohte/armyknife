use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::sync::Arc;

use anyhow::Result;
use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use super::restart::RestartMode;
use super::{ActionState, ApiError, resolve_sessions_dir, run_blocking};
mod liveness;

pub(super) use liveness::{AgentLiveness, RestartLivenessInspector, default_inspector};
#[cfg(test)]
pub(super) use liveness::{PaneBinding, classify_agent_liveness};

use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, Session, SessionStatus};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionReference {
    session_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionReason {
    session_id: String,
    reason: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RestartTarget {
    session_id: String,
    engine: Engine,
}

#[derive(Serialize)]
struct RestartAllPreview {
    targets: Vec<RestartTarget>,
    /// Paused Claude sessions, which can only take a model update for their next resume.
    stopped: Vec<SessionReference>,
    excluded: Vec<SessionReason>,
    unknown: Vec<SessionReason>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum RestartAllMode {
    Immediate,
    WhenIdle,
}

impl From<RestartAllMode> for RestartMode {
    fn from(mode: RestartAllMode) -> Self {
        match mode {
            RestartAllMode::Immediate => Self::Immediate,
            RestartAllMode::WhenIdle => Self::WhenIdle,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RestartAllRequest {
    mode: RestartAllMode,
    session_ids: Vec<String>,
    #[serde(default)]
    update_to_latest_model: bool,
    /// Ignored unless `update_to_latest_model` is set. These are never restarted.
    #[serde(default)]
    stopped_session_ids: Vec<String>,
}

#[derive(Deserialize)]
struct RestartAllQuery {
    engine: Option<Engine>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RestartResult {
    session_id: String,
    outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

#[derive(Serialize)]
struct RestartAllResponse {
    results: Vec<RestartResult>,
}

#[derive(Serialize)]
struct CancelRestartResponse {
    cancelled: Vec<String>,
    failed: Vec<SessionReason>,
}

pub(super) fn router() -> Router<ActionState> {
    Router::new()
        .route("/restart-all", get(preview).post(restart_all))
        .route("/restart-all/cancel", post(cancel_all))
}

async fn preview(
    State(state): State<ActionState>,
    Query(query): Query<RestartAllQuery>,
) -> Result<Json<RestartAllPreview>, ApiError> {
    let read_store = state.read_store.clone();
    let sessions = run_blocking(move || read_store.list_all_sessions()).await?;
    let candidates = supported_non_ended_sessions(sessions, query.engine);
    let liveness = inspect_liveness(&state, candidates.clone()).await?;
    Ok(Json(preview_from(candidates, liveness)))
}

async fn inspect_liveness(
    state: &ActionState,
    sessions: Vec<Session>,
) -> Result<HashMap<String, AgentLiveness>, ApiError> {
    let inspector = state.restart_all_liveness.clone();
    run_blocking(move || Ok(inspector(&sessions))).await
}

fn supported_non_ended_sessions<S: Borrow<Session>>(
    sessions: Vec<S>,
    engine: Option<Engine>,
) -> Vec<Session> {
    sessions
        .into_iter()
        .filter_map(|session| {
            let session = session.borrow();
            (engine.is_none_or(|engine| session.engine == engine)
                && session.status != SessionStatus::Ended)
                .then(|| session.clone())
        })
        .collect()
}

fn preview_from(
    sessions: Vec<Session>,
    liveness: HashMap<String, AgentLiveness>,
) -> RestartAllPreview {
    let mut preview = RestartAllPreview {
        targets: Vec::new(),
        stopped: Vec::new(),
        excluded: Vec::new(),
        unknown: Vec::new(),
    };
    for session in sessions {
        match liveness.get(&session.session_id) {
            Some(AgentLiveness::Running) => preview.targets.push(RestartTarget {
                session_id: session.session_id,
                engine: session.engine,
            }),
            Some(AgentLiveness::Exited)
                if session.engine == Engine::Claude && session.status == SessionStatus::Paused =>
            {
                preview.stopped.push(SessionReference {
                    session_id: session.session_id,
                });
            }
            Some(AgentLiveness::Exited) => preview.excluded.push(SessionReason {
                session_id: session.session_id,
                reason: "agent process is not running".to_string(),
            }),
            Some(AgentLiveness::Unknown(reason)) => preview.unknown.push(SessionReason {
                session_id: session.session_id,
                reason: reason.clone(),
            }),
            None => preview.unknown.push(SessionReason {
                session_id: session.session_id,
                reason: "agent process liveness could not be determined".to_string(),
            }),
        }
    }
    preview
}

async fn restart_all(
    State(state): State<ActionState>,
    Json(request): Json<RestartAllRequest>,
) -> Result<Json<RestartAllResponse>, ApiError> {
    let worker_state = state.clone();
    tokio::spawn(async move { process_restart_all(worker_state, request).await })
        .await
        .map_err(ApiError::internal)?
}

async fn process_restart_all(
    state: ActionState,
    request: RestartAllRequest,
) -> Result<Json<RestartAllResponse>, ApiError> {
    let _schedule_guard = if matches!(request.mode, RestartAllMode::WhenIdle) {
        Some(state.restart_all_when_idle_lock.clone().lock_owned().await)
    } else {
        None
    };
    let stopped_session_ids = if request.update_to_latest_model {
        request.stopped_session_ids.clone()
    } else {
        Vec::new()
    };
    let requested_session_ids = request
        .session_ids
        .iter()
        .chain(&stopped_session_ids)
        .cloned()
        .collect::<HashSet<_>>();
    let read_store = state.read_store.clone();
    let (by_id, current_session_ids) = run_blocking(move || {
        let current_session_ids = read_store
            .list_all_sessions()?
            .into_iter()
            .map(|session| session.session_id.clone())
            .collect::<HashSet<_>>();
        let mut by_id = HashMap::with_capacity(requested_session_ids.len());
        for session_id in requested_session_ids {
            if store::validate_session_id(&session_id).is_err() {
                continue;
            }
            if let Some(session) = read_store.load_session(&session_id)? {
                by_id.insert(session_id, session);
            }
        }
        Ok((by_id, current_session_ids))
    })
    .await?;
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    let mut requested = Vec::new();
    let mut model_updates = Vec::new();
    let session_ids = request.session_ids.into_iter().map(|id| (id, false));
    for (session_id, stopped) in
        session_ids.chain(stopped_session_ids.into_iter().map(|id| (id, true)))
    {
        if !seen.insert(session_id.clone()) {
            continue;
        }
        let Some(session) = by_id.get(&session_id) else {
            requested.push((
                session_id.clone(),
                None,
                Some(RestartResult {
                    session_id,
                    outcome: "failed",
                    reason: Some("session not found".to_string()),
                }),
            ));
            continue;
        };
        if session.archived_at.is_some() || session.status == SessionStatus::Ended {
            continue;
        }
        if !matches!(session.engine, Engine::Claude | Engine::Codex) {
            requested.push((session_id, None, None));
            continue;
        }
        if !current_session_ids.contains(&session_id) {
            requested.push((
                session_id.clone(),
                None,
                Some(RestartResult {
                    session_id,
                    outcome: "excluded",
                    reason: Some("session has been replaced".to_string()),
                }),
            ));
            continue;
        }
        if request.update_to_latest_model && session.engine == Engine::Claude {
            model_updates.push(session_id.clone());
        }
        if stopped {
            if session.engine == Engine::Claude {
                requested.push((
                    session_id.clone(),
                    None,
                    Some(RestartResult {
                        session_id,
                        outcome: "updatesOnResume",
                        reason: None,
                    }),
                ));
            }
            continue;
        }
        candidates.push(session.clone());
        requested.push((session_id, Some(session.clone()), None));
    }

    // Saved before restarting: the restarted `a agent resume` reads it.
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    run_blocking(move || {
        for session_id in model_updates {
            store::request_latest_model_update(&sessions_dir, &session_id)?;
        }
        Ok(())
    })
    .await?;

    let liveness = inspect_liveness(&state, candidates).await?;
    let mode = RestartMode::from(request.mode);
    let mut results = Vec::new();
    for (session_id, session, early_result) in requested {
        if let Some(result) = early_result {
            results.push(result);
            continue;
        }
        let Some(session) = session else {
            continue;
        };
        let liveness = liveness.get(&session_id);
        match liveness {
            Some(AgentLiveness::Running) => {
                if matches!(mode, RestartMode::WhenIdle) {
                    let generation = match super::load_session_start_generation(&state, &session_id)
                        .await
                    {
                        Ok(generation) => generation,
                        Err(error) => {
                            tracing::warn!(
                                event = "agent.watch_web.restart_all.session_start_lookup_failed",
                                session_id = %session_id,
                                reason = %error.message,
                                "could not check session startup before bulk restart"
                            );
                            results.push(RestartResult {
                                session_id,
                                outcome: "failed",
                                reason: Some(error.message),
                            });
                            continue;
                        }
                    };
                    if state
                        .resume_pending
                        .is_pending(&session_id, session.status, generation)
                        .await
                    {
                        results.push(RestartResult {
                            session_id,
                            outcome: "excluded",
                            reason: Some("session startup is already in progress".to_string()),
                        });
                        continue;
                    }
                }
                let result = super::restart::restart_session_for_mode(
                    state.clone(),
                    session_id.clone(),
                    mode,
                )
                .await;
                match result {
                    Ok(restarted) => results.push(RestartResult {
                        session_id,
                        outcome: if restarted { "restarted" } else { "scheduled" },
                        reason: None,
                    }),
                    Err(error) => {
                        tracing::warn!(
                            event = "agent.watch_web.restart_all.session_restart_failed",
                            session_id = %session_id,
                            reason = %error.message,
                            "bulk session restart failed"
                        );
                        let outcome = if error.status == axum::http::StatusCode::CONFLICT {
                            "excluded"
                        } else {
                            "failed"
                        };
                        results.push(RestartResult {
                            session_id,
                            outcome,
                            reason: Some(error.message),
                        });
                    }
                }
            }
            Some(AgentLiveness::Exited) => results.push(RestartResult {
                session_id,
                outcome: "excluded",
                reason: Some("agent process is not running".to_string()),
            }),
            Some(AgentLiveness::Unknown(reason)) => results.push(RestartResult {
                session_id,
                outcome: "excluded",
                reason: Some(reason.clone()),
            }),
            None => results.push(RestartResult {
                session_id,
                outcome: "excluded",
                reason: Some("agent process liveness could not be determined".to_string()),
            }),
        }
    }
    Ok(Json(RestartAllResponse { results }))
}

async fn cancel_all(
    State(state): State<ActionState>,
) -> Result<Json<CancelRestartResponse>, ApiError> {
    let worker_state = state.clone();
    tokio::spawn(async move { process_cancel_all(worker_state).await })
        .await
        .map_err(ApiError::internal)?
}

async fn process_cancel_all(state: ActionState) -> Result<Json<CancelRestartResponse>, ApiError> {
    let _schedule_guard = state.restart_all_when_idle_lock.clone().lock_owned().await;
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let mut session_ids = run_blocking(move || {
        store::pending_watch_web_restart_when_idle_session_ids_from(&sessions_dir)
    })
    .await?;
    session_ids.sort();
    let mut response = CancelRestartResponse {
        cancelled: Vec::new(),
        failed: Vec::new(),
    };
    for session_id in session_ids {
        match super::restart::cancel_restart_when_idle_for_session(
            state.clone(),
            session_id.clone(),
        )
        .await
        {
            Ok(_) => response.cancelled.push(session_id),
            Err(error) => {
                tracing::warn!(
                    event = "agent.watch_web.restart_all.cancel_failed",
                    session_id = %session_id,
                    reason = %error.message,
                    "bulk restart cancellation failed"
                );
                response.failed.push(SessionReason {
                    session_id,
                    reason: error.message,
                });
            }
        }
    }
    Ok(Json(response))
}

#[cfg(test)]
pub(super) fn fake_inspector(
    values: Arc<std::sync::Mutex<HashMap<String, AgentLiveness>>>,
) -> RestartLivenessInspector {
    Arc::new(move |sessions| {
        let values = values.lock().unwrap();
        sessions
            .iter()
            .filter_map(|session| {
                values
                    .get(&session.session_id)
                    .cloned()
                    .map(|liveness| (session.session_id.clone(), liveness))
            })
            .collect()
    })
}
