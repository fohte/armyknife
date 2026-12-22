use crate::commands::agent::types::Session;
use std::collections::HashSet;

use super::task_metadata_fetch::TqRefreshPlan;
use super::{FETCH_TIMEOUT, SessionEnrichmentCache, SessionTaskMetadata};

impl SessionEnrichmentCache {
    pub(in crate::commands::agent::watch_web) async fn task_metadata_for_wait(
        &self,
        sessions: &[Session],
        task_id: &str,
    ) -> Result<SessionTaskMetadata, String> {
        if sessions.is_empty() {
            return Ok(SessionTaskMetadata::default());
        }

        let session_ids = sessions
            .iter()
            .flat_map(|session| {
                std::iter::once(session.session_id.clone())
                    .chain(session.ancestor_session_ids.iter().cloned())
            })
            .collect::<HashSet<_>>();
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
