use std::collections::HashSet;

use crate::commands::agent::types::Session;

use super::{FETCH_TIMEOUT, SessionEnrichmentCache, SessionTaskMetadata};

impl SessionEnrichmentCache {
    pub(in crate::commands::agent::watch_web) async fn task_metadata_for_wait(
        &self,
        sessions: &[Session],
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
        let mut updates = self.tq.updates.subscribe();
        let deadline = tokio::time::Instant::now() + FETCH_TIMEOUT;

        // Task metadata reads return cached values while refreshes are in flight.
        loop {
            let _ = self.task_metadata(sessions).await;

            let state = self.tq.state.lock().await;
            let metadata_is_fresh = session_ids.iter().all(|session_id| {
                state.attempted_at.contains_key(session_id)
                    && !state.failed_at.contains_key(session_id)
                    && !state.refreshing_keys.contains(session_id)
            });
            if metadata_is_fresh {
                return Ok(state.value.clone());
            }
            let requested_refresh_in_flight = session_ids
                .iter()
                .any(|session_id| state.refreshing_keys.contains(session_id));
            if !requested_refresh_in_flight {
                return Err("task metadata refresh failed".to_owned());
            }
            drop(state);

            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err("task metadata refresh timed out".to_owned());
            }
            tokio::time::timeout(remaining, updates.changed())
                .await
                .map_err(|_| "task metadata refresh timed out".to_owned())?
                .map_err(|_| "task metadata updates stopped before refresh completed".to_owned())?;
        }
    }
}
