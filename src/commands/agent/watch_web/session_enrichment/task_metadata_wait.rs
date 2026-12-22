use crate::commands::agent::types::Session;
use std::collections::HashSet;

use super::task_metadata_fetch::TqRefreshPlan;
use super::{
    FETCH_TIMEOUT, SessionEnrichmentCache, SessionTaskMetadata, ids_with_ancestors,
    merge_session_task_metadata,
};

impl SessionEnrichmentCache {
    /// What the cache holds now, without asking tq.
    pub(in crate::commands::agent::watch_web) async fn cached_task_metadata(
        &self,
    ) -> SessionTaskMetadata {
        self.tq.state.lock().await.value.clone()
    }

    /// Like [`Self::task_metadata`], but fetches what the cache lacks before returning.
    /// The cache itself is left alone.
    pub(in crate::commands::agent::watch_web) async fn task_metadata_now(
        &self,
        sessions: &[Session],
    ) -> SessionTaskMetadata {
        let session_ids = ids_with_ancestors(sessions);
        let mut metadata = self.cached_task_metadata().await;
        let fetch = (self.task_fetcher)(
            session_ids.clone(),
            metadata.clone(),
            TqRefreshPlan::default(),
        );
        match tokio::time::timeout(FETCH_TIMEOUT, fetch).await {
            Ok(Ok(fetched)) => merge_session_task_metadata(&mut metadata, fetched, &session_ids),
            Ok(Err(error)) => {
                tracing::warn!(%error, "failed to fetch tasks of referenced sessions")
            }
            Err(_) => tracing::warn!("timed out fetching tasks of referenced sessions"),
        }
        metadata
    }

    pub(in crate::commands::agent::watch_web) async fn task_metadata_for_wait(
        &self,
        sessions: &[Session],
        task_id: &str,
    ) -> Result<SessionTaskMetadata, String> {
        if sessions.is_empty() {
            return Ok(SessionTaskMetadata::default());
        }

        let session_ids = ids_with_ancestors(sessions);
        let previous = self.tq.state.lock().await.value.clone();
        let refresh_plan = TqRefreshPlan {
            refresh_session_links: true,
            restrict_task_ids: true,
            task_ids: HashSet::from([task_id.to_owned()]),
            ..TqRefreshPlan::default()
        };
        let fetch = (self.task_fetcher)(session_ids, previous, refresh_plan);
        let metadata = tokio::time::timeout(FETCH_TIMEOUT, fetch)
            .await
            .map_err(|_| "task metadata refresh timed out".to_owned())??;
        if metadata.task_details_refresh_failed {
            return Err("task metadata refresh failed for the until-done task".to_owned());
        }
        Ok(metadata)
    }
}
