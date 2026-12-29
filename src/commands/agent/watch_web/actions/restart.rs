use anyhow::Result;
use axum::Json;
use axum::extract::{Path as RoutePath, State};
use serde::Deserialize;

use super::{ActionState, ApiError, Success, load_session, load_session_start_generation};
use super::{resolve_current_session_id, resolve_sessions_dir};
use crate::commands::agent::types::Session;

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum RestartMode {
    #[default]
    Immediate,
    WhenIdle,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RestartRequest {
    #[serde(default)]
    mode: RestartMode,
}

pub(super) async fn is_available(
    state: &ActionState,
    session: &Session,
    session_start_generation: i64,
) -> bool {
    super::super::session_restart::can_restart(session)
        && session.status != crate::commands::agent::types::SessionStatus::Paused
        && !state
            .resume_pending
            .is_pending(
                &session.session_id,
                session.status,
                session_start_generation,
            )
            .await
}

pub(super) async fn restart_session(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
    request: Option<Json<RestartRequest>>,
) -> Result<Json<Success>, ApiError> {
    let current_id = resolve_current_session_id(&state, &id).await?;
    restart_session_for_mode(
        state,
        current_id,
        request
            .map(|Json(request)| request.mode)
            .unwrap_or_default(),
    )
    .await?;
    Ok(Json(Success::new()))
}

pub(super) async fn restart_session_for_mode(
    state: ActionState,
    current_id: String,
    mode: RestartMode,
) -> Result<bool, ApiError> {
    if matches!(mode, RestartMode::WhenIdle) {
        {
            let _session_action_guard =
                super::messages::lock_session_action(&state.session_action_locks, &current_id)
                    .await;
            let session = load_session(state.clone(), current_id.clone()).await?;
            if !super::super::session_restart::can_restart(&session) {
                return Err(ApiError::conflict("session cannot be restarted"));
            }
            let sessions_dir =
                resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
            let session_id = current_id.clone();
            super::support::run_blocking(move || {
                crate::commands::agent::store::set_watch_web_restart_when_idle(
                    &sessions_dir,
                    &session_id,
                    true,
                )?;
                Ok(())
            })
            .await?;
        }
        let sessions_dir =
            resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
        let restarted = super::restart_when_idle::process_pending(
            sessions_dir,
            state.read_store.clone(),
            state.runtime.clone(),
            state.resume_pending.clone(),
            state.session_action_locks.clone(),
            state.restart_retries.clone(),
            state.restart_shutdown.clone(),
            current_id,
        )
        .await
        .map_err(|error| {
            if error
                .downcast_ref::<super::super::session_restart::SessionNotRestartableError>()
                .is_some()
                || error
                    .downcast_ref::<super::super::session_restart::AgentNotRunningError>()
                    .is_some()
            {
                ApiError::conflict(error.to_string())
            } else {
                ApiError::operation(error)
            }
        })?;
        return Ok(restarted);
    }

    let _session_action_guard =
        super::messages::lock_session_action(&state.session_action_locks, &current_id).await;
    let session = load_session(state.clone(), current_id.clone()).await?;
    if !super::super::session_restart::can_restart(&session) {
        return Err(ApiError::conflict("session cannot be restarted"));
    }
    let session_start_generation = load_session_start_generation(&state, &current_id).await?;
    if state
        .resume_pending
        .is_pending(&current_id, session.status, session_start_generation)
        .await
    {
        return Err(ApiError::conflict("session startup is already in progress"));
    }

    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let clear_sessions_dir = sessions_dir.clone();
    let clear_session_id = current_id.clone();
    super::support::run_blocking(move || {
        let pending = crate::commands::agent::store::watch_web_restart_when_idle_from(
            &clear_sessions_dir,
            &clear_session_id,
        )?;
        if pending {
            crate::commands::agent::store::set_watch_web_restart_when_idle(
                &clear_sessions_dir,
                &clear_session_id,
                false,
            )?;
        }
        Ok(())
    })
    .await?;
    let runtime = state.runtime;
    tokio::task::spawn_blocking(move || runtime.restart_session(&sessions_dir, &session))
        .await
        .map_err(ApiError::internal)?
        .map_err(|error| {
            if error
                .downcast_ref::<super::super::session_restart::SessionNotRestartableError>()
                .is_some()
                || error
                    .downcast_ref::<super::super::session_restart::AgentNotRunningError>()
                    .is_some()
            {
                ApiError::conflict(error.to_string())
            } else {
                ApiError::operation(error)
            }
        })?;

    state
        .resume_pending
        .mark_pending(current_id, session_start_generation)
        .await;
    Ok(true)
}

pub(super) async fn cancel_restart_when_idle(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
) -> Result<Json<Success>, ApiError> {
    let current_id = resolve_current_session_id(&state, &id).await?;
    cancel_restart_when_idle_for_session(state, current_id).await?;
    Ok(Json(Success::new()))
}

pub(super) async fn cancel_restart_when_idle_for_session(
    state: ActionState,
    current_id: String,
) -> Result<(), ApiError> {
    let _session_action_guard =
        super::messages::lock_session_action(&state.session_action_locks, &current_id).await;
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    super::support::run_blocking(move || {
        crate::commands::agent::store::cancel_watch_web_restart_when_idle(
            &sessions_dir,
            &current_id,
        )?;
        Ok(())
    })
    .await?;
    Ok(())
}
