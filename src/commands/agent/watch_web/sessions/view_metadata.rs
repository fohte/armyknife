use std::collections::HashMap;

use chrono::{DateTime, Utc};

use super::Session;
use crate::commands::agent::store::WatchWebReadStore;

pub(super) async fn resolve_session_titles(
    sessions: &[Session],
) -> anyhow::Result<HashMap<String, String>> {
    let sessions = sessions.to_vec();
    tokio::task::spawn_blocking(move || {
        sessions
            .iter()
            .map(|session| {
                (
                    session.session_id.clone(),
                    super::session_display_name(super::title_cache(), session),
                )
            })
            .collect()
    })
    .await
    .map_err(Into::into)
}

pub(super) async fn agent_response_timestamps(
    read_store: WatchWebReadStore,
    session_ids: &[String],
) -> anyhow::Result<HashMap<String, DateTime<Utc>>> {
    let session_ids = session_ids.to_vec();
    tokio::task::spawn_blocking(move || {
        read_store.agent_response_timestamps_for_sessions(&session_ids)
    })
    .await?
}
