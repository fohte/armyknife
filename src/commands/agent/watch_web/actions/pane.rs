use axum::Json;
use axum::extract::{Path as RoutePath, State};
use serde::Serialize;

use super::{ActionState, ApiError, load_session, require_tmux, run_blocking};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PaneSnapshotResponse {
    content: String,
    captured_at: String,
    /// `session:window.pane` as tmux reports it at capture time.
    #[serde(skip_serializing_if = "Option::is_none")]
    location: Option<String>,
}

pub(super) async fn get_pane_snapshot(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
) -> Result<Json<PaneSnapshotResponse>, ApiError> {
    let session = load_session(state.clone(), id).await?;
    let tmux_info = require_tmux(&session)?.clone();
    let runtime = state.runtime;
    let (content, location) = run_blocking(move || {
        let content = runtime.capture_pane(&tmux_info)?;
        Ok((content, runtime.pane_location(&tmux_info)))
    })
    .await?;
    let captured_at = chrono::Utc::now().to_rfc3339();

    Ok(Json(PaneSnapshotResponse {
        content,
        captured_at,
        location,
    }))
}
