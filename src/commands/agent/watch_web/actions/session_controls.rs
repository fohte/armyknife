use axum::Json;
use axum::extract::{Path as RoutePath, State};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::support::{
    Success, load_session, load_session_start_generation, require_tmux, resolve_current_session_id,
    resolve_sessions_dir, run_blocking, send_claude_escape,
};
use super::{ActionState, ApiError, restart};
use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, Session, SessionStatus};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ActionCapabilities {
    message: bool,
    answer_question: bool,
    resume: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    startup: Option<super::resume::ResumeStartupStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    startup_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    resume_disabled_reason: Option<ResumeDisabledReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    permission: Option<PermissionCapabilities>,
    interrupt: bool,
    open_in_terminal: bool,
    rewind: bool,
    #[serde(skip_serializing_if = "is_false")]
    restart: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum ResumeDisabledReason {
    NoTmux,
    WorkingDirectoryMissing,
}

#[derive(Serialize)]
struct PermissionCapabilities {
    approve: bool,
    reject: bool,
}

pub(super) async fn actions(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
) -> Result<Json<ActionCapabilities>, ApiError> {
    let current_id = resolve_current_session_id(&state, &id).await?;
    let session = load_session(state.clone(), current_id.clone()).await?;
    let session_start_generation = load_session_start_generation(&state, &current_id).await?;
    let (startup, startup_at) = state
        .resume_pending
        .startup_status(&current_id, session.status, session_start_generation)
        .await
        .map_or((None, None), |(status, started_at)| {
            (Some(status), Some(started_at))
        });
    let has_tmux = session.tmux_info.is_some();
    let can_restart = restart::is_available(&state, &session, session_start_generation).await;
    let can_resume_by_status =
        matches!(session.status, SessionStatus::Ended | SessionStatus::Paused);
    let has_working_directory = if can_resume_by_status && has_tmux {
        let cwd = session.cwd.clone();
        tokio::task::spawn_blocking(move || cwd.is_dir())
            .await
            .map_err(ApiError::internal)?
    } else {
        false
    };
    let resume_disabled_reason = if can_resume_by_status {
        if !has_tmux {
            Some(ResumeDisabledReason::NoTmux)
        } else if !has_working_directory {
            Some(ResumeDisabledReason::WorkingDirectoryMissing)
        } else {
            None
        }
    } else {
        None
    };
    let has_live_session = session.status != SessionStatus::Ended;
    Ok(Json(ActionCapabilities {
        message: has_live_session,
        answer_question: has_live_session
            && session.engine == Engine::Claude
            && session.has_pending_permission_requests(),
        resume: can_resume_by_status && resume_disabled_reason.is_none(),
        startup,
        startup_at,
        resume_disabled_reason,
        permission: (has_live_session
            && matches!(session.engine, Engine::Claude | Engine::Codex)
            && session.has_pending_permission_requests())
        .then_some(PermissionCapabilities {
            approve: true,
            reject: true,
        }),
        interrupt: session.status == SessionStatus::Running && has_tmux,
        open_in_terminal: has_tmux,
        rewind: super::rewind::can_rewind(&session),
        restart: can_restart,
    }))
}

pub(super) async fn approve_permission(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
    request: Option<Json<PermissionRequestAction>>,
) -> Result<Json<Success>, ApiError> {
    let request_id = require_permission_request_id(request)?;
    resolve_permission_action(state, id, request_id, true).await
}

pub(super) async fn reject_permission(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
    request: Option<Json<PermissionRequestAction>>,
) -> Result<Json<Success>, ApiError> {
    let request_id = require_permission_request_id(request)?;
    resolve_permission_action(state, id, request_id, false).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PermissionRequestAction {
    request_id: Option<String>,
}

fn require_permission_request_id(
    request: Option<Json<PermissionRequestAction>>,
) -> Result<String, ApiError> {
    request
        .and_then(|Json(request)| request.request_id)
        .filter(|request_id| !request_id.trim().is_empty())
        .ok_or_else(|| ApiError::bad_request("requestId is required"))
}

async fn resolve_permission_action(
    state: ActionState,
    id: String,
    request_id: String,
    approved: bool,
) -> Result<Json<Success>, ApiError> {
    let session = load_session(state.clone(), id).await?;
    if !matches!(session.engine, Engine::Claude | Engine::Codex) {
        return Err(ApiError::conflict(
            "permission approval is unavailable for this session",
        ));
    }
    if session.status == SessionStatus::Ended {
        return Err(ApiError::conflict("session has ended"));
    }
    let pending_request = session
        .pending_permission_request_ids
        .iter()
        .find(|(agent_key, pending_request_id)| {
            pending_request_id.as_str() == request_id
                && session
                    .pending_permission_agent_ids
                    .contains(agent_key.as_str())
        })
        .map(|(agent_key, pending_request_id)| (agent_key.clone(), pending_request_id.clone()));
    let Some((agent_key, request_id)) = pending_request else {
        return Err(ApiError::conflict(
            "permission request is no longer pending; answer it in the terminal",
        ));
    };
    let decision = if approved {
        store::PermissionRequestDecision::Allow
    } else {
        store::PermissionRequestDecision::Deny {
            message: "Rejected from watch-web.".to_string(),
            interrupt: false,
        }
    };
    let sessions_dir = resolve_sessions_dir(state.sessions_dir).map_err(ApiError::internal)?;
    let resolution = run_blocking(move || {
        store::resolve_permission_request(
            &sessions_dir,
            &session.session_id,
            &agent_key,
            &request_id,
            &decision,
        )
    })
    .await?;
    match resolution {
        store::PermissionRequestResolution::Resolved => {}
        store::PermissionRequestResolution::Missing
        | store::PermissionRequestResolution::Finished => {
            return Err(ApiError::conflict(
                "permission request is no longer pending; answer it in the terminal",
            ));
        }
    }
    Ok(Json(Success::new()))
}

pub(super) async fn interrupt(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
) -> Result<Json<Success>, ApiError> {
    let session = load_session(state.clone(), id).await?;
    if session.status == SessionStatus::Ended {
        return Err(ApiError::conflict("session has ended"));
    }
    if session.status != SessionStatus::Running {
        return Err(ApiError::conflict("session is not running"));
    }
    let _guard = state
        .interrupt_locks
        .try_acquire(&session.session_id)
        .await
        .ok_or_else(|| ApiError::conflict("interrupt is already in progress"))?;

    let runtime = state.runtime;
    match session.engine {
        Engine::Codex => {
            let thread_id = session.session_id;
            run_blocking(move || runtime.interrupt_codex(&thread_id)).await?;
        }
        Engine::Claude => {
            let tmux_info = require_tmux(&session)?;
            send_claude_escape(runtime, tmux_info).await?;
        }
    }
    Ok(Json(Success::new()))
}

pub(super) async fn focus(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
) -> Result<Json<Success>, ApiError> {
    let session = load_session(state.clone(), id).await?;
    let tmux_info = require_tmux(&session)?;
    let runtime = state.runtime;
    let tmux_info = tmux_info.clone();
    run_blocking(move || runtime.focus(&tmux_info)).await?;
    Ok(Json(Success::new()))
}

pub(super) async fn mark_read(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
) -> Result<Json<Success>, ApiError> {
    let session = load_session(state.clone(), id.clone()).await?;
    let sessions_dir = resolve_sessions_dir(state.sessions_dir).map_err(ApiError::internal)?;
    run_blocking(move || {
        store::mark_session_read_in(&sessions_dir, &session.session_id, Utc::now())
    })
    .await?;
    Ok(Json(Success::new()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PrimaryTaskRequest {
    task_id: String,
}

pub(super) async fn set_primary_task(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
    Json(request): Json<PrimaryTaskRequest>,
) -> Result<Json<Success>, ApiError> {
    let session = load_session(state.clone(), id).await?;
    if request.task_id.trim().is_empty() {
        return Err(ApiError::bad_request("taskId cannot be empty"));
    }
    let sessions_dir = resolve_sessions_dir(state.sessions_dir).map_err(ApiError::internal)?;
    let changed = run_blocking(move || {
        store::set_watch_web_primary_task_in(&sessions_dir, &session.session_id, &request.task_id)
    })
    .await?;
    if !changed {
        return Err(ApiError::not_found());
    }
    Ok(Json(Success::new()))
}
