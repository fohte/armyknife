use std::collections::HashSet;

use crate::commands::agent::types::Session;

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
        let mut updates = self.tq.updates.subscribe();
        let deadline = tokio::time::Instant::now() + FETCH_TIMEOUT;

        // Task metadata reads return cached values while refreshes are in flight.
        loop {
            let _ = self.task_metadata(sessions).await;

            let state = self.tq.state.lock().await;
            let task_session_ids = sessions
                .iter()
                .filter(|session| {
                    state
                        .value
                        .links
                        .get(&session.session_id)
                        .is_some_and(|tasks| tasks.iter().any(|task| task.task_id == task_id))
                })
                .flat_map(|session| {
                    std::iter::once(session.session_id.clone())
                        .chain(session.ancestor_session_ids.iter().cloned())
                })
                .collect::<HashSet<_>>();
            if task_session_ids.iter().any(|session_id| {
                state.failed_at.contains_key(session_id)
                    && !state.refreshing_keys.contains(session_id)
            }) {
                return Err(
                    "task metadata refresh failed for a session linked to the task".to_owned(),
                );
            }
            let candidate_refresh_in_flight = session_ids
                .iter()
                .any(|session_id| state.refreshing_keys.contains(session_id));
            let task_refresh_in_flight = task_session_ids
                .iter()
                .any(|session_id| state.refreshing_keys.contains(session_id));
            if !candidate_refresh_in_flight && !task_refresh_in_flight {
                return Ok(state.value.clone());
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
