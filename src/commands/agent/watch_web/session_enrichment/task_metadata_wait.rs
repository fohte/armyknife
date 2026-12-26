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

    /// Writes a link this server just made into the cache, so the next listing has it
    /// without waiting for a tq event.
    pub(in crate::commands::agent::watch_web) async fn refresh_session_links(
        &self,
        session_id: &str,
    ) {
        let session_ids = HashSet::from([session_id.to_owned()]);
        // Also discards the result of a running refresh that asked tq before the link was made.
        self.tq.invalidate_keys(&session_ids).await;
        let refresh_plan = TqRefreshPlan {
            refresh_session_links: true,
            ..TqRefreshPlan::default()
        };
        let fetch = (self.task_fetcher)(
            session_ids.clone(),
            self.cached_task_metadata().await,
            refresh_plan,
        );
        match tokio::time::timeout(FETCH_TIMEOUT, fetch).await {
            Ok(Ok(fetched)) => merge_session_task_metadata(
                &mut self.tq.state.lock().await.value,
                fetched,
                &session_ids,
            ),
            // The key stays invalidated, so the next listing retries in the background.
            Ok(Err(error)) => {
                tracing::warn!(%error, session_id, "failed to fetch tasks of a linked session")
            }
            Err(_) => tracing::warn!(session_id, "timed out fetching tasks of a linked session"),
        }
        self.tq.updates.notify();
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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use tokio::sync::Notify;

    use super::super::test_support::{cache_with_fetchers, session, wait_for_refresh};
    use super::super::{PullRequestFetcher, TaskMetadataFetcher};
    use super::{FETCH_TIMEOUT, SessionTaskMetadata};
    use crate::commands::agent::tq_session_tasks::SessionTask;
    use crate::commands::agent::watch_web::EnrichmentUpdates;

    fn linked_task() -> SessionTask {
        SessionTask {
            task_id: "sample-task-id".to_owned(),
            task_number: 7,
            task_title: "Sample title".to_owned(),
            parent_task_id: None,
            is_closed: false,
        }
    }

    #[tokio::test]
    async fn a_running_refresh_does_not_overwrite_a_new_link() {
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let fetch_started = Arc::clone(&started);
        let fetch_release = Arc::clone(&release);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |_, _, plan| {
            let started = Arc::clone(&fetch_started);
            let release = Arc::clone(&fetch_release);
            Box::pin(async move {
                if plan.refresh_session_links {
                    return Ok(SessionTaskMetadata {
                        links: HashMap::from([("session-a".to_owned(), vec![linked_task()])]),
                        ..SessionTaskMetadata::default()
                    });
                }
                // The refresh that asked before the link existed answers after it.
                started.notify_one();
                release.notified().await;
                Ok(SessionTaskMetadata::default())
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let updates = EnrichmentUpdates::new();
        let cache = cache_with_fetchers(
            updates.clone(),
            FETCH_TIMEOUT,
            task_fetcher,
            pull_request_fetcher,
        );

        cache.task_metadata(&[session("session-a", None)]).await;
        started.notified().await;
        cache.refresh_session_links("session-a").await;
        let mut receiver = updates.subscribe();
        release.notify_one();
        wait_for_refresh(&mut receiver).await;

        assert_eq!(
            cache.cached_task_metadata().await.links,
            HashMap::from([("session-a".to_owned(), vec![linked_task()])]),
        );
    }
}
