use anyhow::Result;
use axum::Json;
use axum::extract::{Path as RoutePath, State};

use super::{ActionState, ApiError, Success, load_session, load_session_start_generation};
use super::{resolve_current_session_id, resolve_sessions_dir};
use crate::commands::agent::types::Session;

pub(super) async fn is_available(
    state: &ActionState,
    session: &Session,
    session_start_generation: i64,
) -> bool {
    super::super::session_restart::can_restart(session)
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
) -> Result<Json<Success>, ApiError> {
    let current_id = resolve_current_session_id(&state, &id).await?;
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
    let runtime = state.runtime;
    tokio::task::spawn_blocking(move || runtime.restart_session(&sessions_dir, &session))
        .await
        .map_err(ApiError::internal)?
        .map_err(|error| {
            if error
                .downcast_ref::<super::super::session_restart::SessionNotRestartableError>()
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
    Ok(Json(Success::new()))
}
