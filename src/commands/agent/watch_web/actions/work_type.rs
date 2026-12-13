use std::path::PathBuf;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::commands::agent::types::Session;
use crate::commands::agent::work_type_cmd::{
    self, WorkTypeStatus, clear_work_type_in, set_work_type_in,
};
use crate::commands::agent::work_types;
use crate::shared::config::{AgentWorkTypeConfig, Config};
use crate::shared::dirs;

use super::{ActionState, ApiError, load_session, resolve_sessions_dir, run_blocking};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WorkTypeResponse {
    status: WorkTypeStatus,
    skill_modified_at: Option<String>,
    work_types: Vec<AvailableWorkType>,
}

#[derive(Serialize)]
struct AvailableWorkType {
    name: String,
    persistent: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetWorkTypeRequest {
    #[serde(rename = "workType")]
    work_type: Value,
}

pub(super) async fn get_work_type(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
) -> Result<Json<WorkTypeResponse>, ApiError> {
    let session = load_session(state.clone(), id).await?;
    let config_loader = state.vibe_config;
    let response = run_blocking(move || {
        let config = config_loader();
        Ok(build_response(&session, &config))
    })
    .await?;
    Ok(Json(response))
}

pub(super) async fn set_work_type(
    State(state): State<ActionState>,
    RoutePath(id): RoutePath<String>,
    Json(request): Json<SetWorkTypeRequest>,
) -> Result<Json<WorkTypeResponse>, ApiError> {
    let session = load_session(state.clone(), id).await?;
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let session_id = session.session_id.clone();
    let config_loader = state.vibe_config.clone();

    match request.work_type {
        Value::String(name) => {
            let sessions_dir = sessions_dir.clone();
            let session_id = session_id.clone();
            let config_loader = config_loader.clone();
            run_blocking(move || {
                let config = config_loader();
                set_work_type_in(&sessions_dir, &session_id, &config, &name)
            })
            .await?;
        }
        Value::Null => {
            let sessions_dir = sessions_dir.clone();
            let session_id = session_id.clone();
            run_blocking(move || clear_work_type_in(&sessions_dir, &session_id)).await?;
        }
        _ => {
            return Err(ApiError::bad_request("workType must be a string or null"));
        }
    }

    let updated_session = load_session(state.clone(), session_id).await?;
    let config_loader = state.vibe_config;
    let response = run_blocking(move || {
        let config = config_loader();
        Ok(build_response(&updated_session, &config))
    })
    .await?;
    Ok(Json(response))
}

fn build_response(session: &Session, config: &Config) -> WorkTypeResponse {
    let work_types = work_types::resolve_for_session(config, &session.cwd);
    let config_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let home_dir = dirs::home_dir();
    let status = work_type_cmd::build_status(
        session,
        &work_types,
        config_dir.as_deref(),
        home_dir.as_deref(),
    );
    let skill_modified_at = skill_modified_at(status.current_skill_path.as_deref());
    let mut available_work_types = work_types
        .into_iter()
        .map(
            |(name, entry): (String, AgentWorkTypeConfig)| AvailableWorkType {
                name,
                persistent: entry.persistent,
            },
        )
        .collect::<Vec<_>>();
    available_work_types.sort_by(|left, right| left.name.cmp(&right.name));

    WorkTypeResponse {
        status,
        skill_modified_at,
        work_types: available_work_types,
    }
}

fn skill_modified_at(skill_path: Option<&str>) -> Option<String> {
    let modified_at = std::fs::metadata(skill_path?).ok()?.modified().ok()?;
    Some(
        chrono::DateTime::<chrono::Utc>::from(modified_at)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    )
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::skill_modified_at;

    #[test]
    fn skill_modified_at_returns_the_skill_file_timestamp_in_utc() {
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file()
            .set_times(
                std::fs::FileTimes::new()
                    .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000)),
            )
            .unwrap();
        let skill_path = file.path().to_string_lossy().into_owned();

        assert_eq!(
            skill_modified_at(Some(&skill_path)),
            Some("2027-01-15T08:00:00Z".to_string()),
        );
    }
}
