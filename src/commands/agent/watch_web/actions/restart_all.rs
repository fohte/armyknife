use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use super::restart::RestartMode;
use super::{ActionState, ApiError, resolve_sessions_dir, run_blocking};
use crate::commands::agent::store;
use crate::commands::agent::types::{
    Engine, Session, SessionStatus, TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY,
};
use crate::infra::process::ProcessSnapshot;

const MAX_DESCENDANT_NODES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AgentLiveness {
    Running { agent_pid: u32 },
    Exited,
    Unknown(String),
}

pub(super) type RestartLivenessInspector =
    Arc<dyn Fn(&[Session]) -> HashMap<String, AgentLiveness> + Send + Sync>;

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
struct RestartAllPreview {
    targets: Vec<SessionReference>,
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

async fn preview(State(state): State<ActionState>) -> Result<Json<RestartAllPreview>, ApiError> {
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let sessions = run_blocking(move || store::list_all_sessions_from(&sessions_dir)).await?;
    let candidates = supported_non_ended_sessions(sessions);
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

fn supported_non_ended_sessions(sessions: Vec<Session>) -> Vec<Session> {
    sessions
        .into_iter()
        .filter(|session| {
            matches!(session.engine, Engine::Claude | Engine::Codex)
                && session.status != SessionStatus::Ended
        })
        .collect()
}

fn preview_from(
    sessions: Vec<Session>,
    liveness: HashMap<String, AgentLiveness>,
) -> RestartAllPreview {
    let mut preview = RestartAllPreview {
        targets: Vec::new(),
        excluded: Vec::new(),
        unknown: Vec::new(),
    };
    for session in sessions {
        match liveness.get(&session.session_id) {
            Some(AgentLiveness::Running { .. }) => preview.targets.push(SessionReference {
                session_id: session.session_id,
            }),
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
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let sessions = run_blocking(move || store::all_session_rows_from(&sessions_dir)).await?;
    let by_id = sessions
        .into_iter()
        .map(|session| (session.session_id.clone(), session))
        .collect::<HashMap<_, _>>();
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let current_session_ids = run_blocking(move || store::list_all_sessions_from(&sessions_dir))
        .await?
        .into_iter()
        .map(|session| session.session_id)
        .collect::<HashSet<_>>();
    let mut seen = HashSet::new();
    let mut ordered_session_ids = Vec::new();
    let mut candidates = Vec::new();
    let mut results = Vec::new();
    for session_id in request.session_ids {
        if !seen.insert(session_id.clone()) {
            continue;
        }
        ordered_session_ids.push(session_id.clone());
        let Some(session) = by_id.get(&session_id) else {
            results.push(RestartResult {
                session_id,
                outcome: "failed",
                reason: Some("session not found".to_string()),
            });
            continue;
        };
        if session.archived_at.is_some()
            || session.status == SessionStatus::Ended
            || !matches!(session.engine, Engine::Claude | Engine::Codex)
            || !current_session_ids.contains(&session_id)
        {
            continue;
        }
        candidates.push(session.clone());
    }

    let liveness = inspect_liveness(&state, candidates.clone()).await?;
    let mut pending = candidates
        .into_iter()
        .map(|session| (session.session_id.clone(), session))
        .collect::<HashMap<_, _>>();
    let mode = RestartMode::from(request.mode);
    for session_id in ordered_session_ids {
        let Some(session) = pending.remove(&session_id) else {
            continue;
        };
        let liveness = liveness.get(&session_id);
        match liveness {
            Some(AgentLiveness::Running { agent_pid }) => {
                let result = super::restart::restart_session_for_mode(
                    state.clone(),
                    session_id.clone(),
                    mode,
                    matches!(mode, RestartMode::Immediate).then_some(*agent_pid),
                )
                .await;
                match result {
                    Ok(()) => results.push(RestartResult {
                        session_id,
                        outcome: match mode {
                            RestartMode::Immediate => "restarted",
                            RestartMode::WhenIdle => "scheduled",
                        },
                        reason: None,
                    }),
                    Err(error) => {
                        let outcome = if error.status.is_client_error() {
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
        let _guard =
            super::messages::lock_session_action(&state.session_action_locks, &session_id).await;
        let sessions_dir =
            resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
        let clear_session_id = session_id.clone();
        match run_blocking(move || {
            store::set_watch_web_restart_when_idle(&sessions_dir, &clear_session_id, false)
        })
        .await
        {
            Ok(_) => response.cancelled.push(session_id),
            Err(error) => response.failed.push(SessionReason {
                session_id,
                reason: error.message,
            }),
        }
    }
    Ok(Json(response))
}

fn inspect_live_agents(sessions: &[Session]) -> HashMap<String, AgentLiveness> {
    let mut liveness = HashMap::new();
    let mut by_socket = BTreeMap::<Option<String>, Vec<&Session>>::new();
    for session in sessions {
        if let Some(tmux_info) = &session.tmux_info {
            by_socket
                .entry(tmux_info.socket_path.clone())
                .or_default()
                .push(session);
        } else {
            liveness.insert(
                session.session_id.clone(),
                AgentLiveness::Unknown("session has no recorded tmux pane".to_string()),
            );
        }
    }
    if by_socket.is_empty() {
        return liveness;
    }
    let process_snapshot = ProcessSnapshot::capture();
    for (socket_path, sessions) in by_socket {
        let pane_snapshot = crate::infra::tmux::list_all_pane_process_info_for_socket(
            socket_path.as_deref(),
            TMUX_SESSION_OPTION,
            TMUX_SESSION_OPTION_LEGACY,
        )
        .map(|panes| {
            panes
                .into_iter()
                .map(|pane| (pane.pane_id.clone(), pane))
                .collect::<HashMap<_, _>>()
        });
        for session in sessions {
            let Some(tmux_info) = &session.tmux_info else {
                continue;
            };
            let panes = match &pane_snapshot {
                Ok(panes) => panes,
                Err(error) => {
                    liveness.insert(
                        session.session_id.clone(),
                        AgentLiveness::Unknown(format!(
                            "tmux pane state could not be read: {error}"
                        )),
                    );
                    continue;
                }
            };
            let Some(pane) = panes.get(&tmux_info.pane_id) else {
                liveness.insert(
                    session.session_id.clone(),
                    AgentLiveness::Unknown("recorded tmux pane is unavailable".to_string()),
                );
                continue;
            };
            if pane.session_id.as_deref() != Some(session.session_id.as_str()) {
                liveness.insert(
                    session.session_id.clone(),
                    AgentLiveness::Unknown(
                        "recorded tmux pane belongs to another session".to_string(),
                    ),
                );
                continue;
            }
            let Some(process_snapshot) = process_snapshot.as_ref() else {
                liveness.insert(
                    session.session_id.clone(),
                    AgentLiveness::Unknown("process state could not be read".to_string()),
                );
                continue;
            };
            let Some(agent_pids) = process_snapshot.find_self_and_descendants_by_command_excluding(
                pane.pane_pid,
                session.engine.process_name(),
                MAX_DESCENDANT_NODES,
                &[],
            ) else {
                liveness.insert(
                    session.session_id.clone(),
                    AgentLiveness::Unknown(
                        "tmux pane process tree could not be fully inspected".to_string(),
                    ),
                );
                continue;
            };
            liveness.insert(
                session.session_id.clone(),
                agent_pids
                    .first()
                    .copied()
                    .map(|agent_pid| AgentLiveness::Running { agent_pid })
                    .unwrap_or(AgentLiveness::Exited),
            );
        }
    }
    liveness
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

pub(super) fn default_inspector() -> RestartLivenessInspector {
    Arc::new(inspect_live_agents)
}
