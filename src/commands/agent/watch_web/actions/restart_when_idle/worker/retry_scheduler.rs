use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::Mutex;

use super::RestartWorkerContext;
use super::process_pending_with_retry;

#[derive(Clone)]
struct CodexRetryState {
    updated_at: DateTime<Utc>,
    retries: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct RetryContext {
    pub(super) codex_retries: u8,
    pub(super) claude_grace_elapsed_for: Option<DateTime<Utc>>,
}

#[derive(Clone, Default)]
pub(in crate::commands::agent::watch_web) struct RetryScheduler {
    pending: Arc<Mutex<HashMap<String, u64>>>,
    codex_retries: Arc<Mutex<HashMap<String, CodexRetryState>>>,
    next_token: Arc<AtomicU64>,
}

impl RetryScheduler {
    pub(super) async fn schedule(
        &self,
        delay: Duration,
        worker_context: RestartWorkerContext,
        session_id: String,
        context: RetryContext,
    ) -> bool {
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        {
            let mut pending = self.pending.lock().await;
            if pending.contains_key(&session_id) {
                return false;
            }
            pending.insert(session_id.clone(), token);
        }

        let scheduler = self.clone();
        tokio::spawn(async move {
            let mut shutdown = worker_context.shutdown.clone();
            if let Some(signal) = shutdown.as_mut() {
                tokio::select! {
                    () = tokio::time::sleep(delay) => {}
                    _ = signal.changed() => {
                        scheduler.remove_if_current(&session_id, token).await;
                        return;
                    }
                }
            } else {
                tokio::time::sleep(delay).await;
            }

            if !scheduler.remove_if_current(&session_id, token).await
                || shutdown
                    .as_ref()
                    .is_some_and(|signal| signal.has_changed().is_err() || *signal.borrow())
            {
                return;
            }

            if let Err(error) =
                process_pending_with_retry(worker_context, session_id, context).await
            {
                tracing::warn!(error = %format!("{error:#}"), "failed to retry restart-when-idle request");
            }
        });
        true
    }

    async fn remove_if_current(&self, session_id: &str, token: u64) -> bool {
        let mut pending = self.pending.lock().await;
        if pending.get(session_id) != Some(&token) {
            return false;
        }
        pending.remove(session_id);
        true
    }

    pub(super) async fn cancel(&self, session_id: &str) {
        self.pending.lock().await.remove(session_id);
        self.codex_retries.lock().await.remove(session_id);
    }

    pub(super) async fn retry_count(&self, session_id: &str, updated_at: DateTime<Utc>) -> u8 {
        let mut codex_retries = self.codex_retries.lock().await;
        let state = codex_retries
            .entry(session_id.to_string())
            .or_insert_with(|| CodexRetryState {
                updated_at,
                retries: 0,
            });
        if state.updated_at != updated_at {
            state.updated_at = updated_at;
            state.retries = 0;
        }
        state.retries
    }

    pub(super) async fn set_retry_count(
        &self,
        session_id: &str,
        updated_at: DateTime<Utc>,
        retries: u8,
    ) {
        self.codex_retries.lock().await.insert(
            session_id.to_string(),
            CodexRetryState {
                updated_at,
                retries,
            },
        );
    }

    pub(super) async fn retain_pending(&self, session_ids: &[String]) {
        let pending_session_ids = session_ids.iter().cloned().collect::<HashSet<_>>();
        self.pending
            .lock()
            .await
            .retain(|session_id, _| pending_session_ids.contains(session_id));
        self.codex_retries
            .lock()
            .await
            .retain(|session_id, _| pending_session_ids.contains(session_id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn retry_count_resets_after_session_activity_changes() {
        let scheduler = RetryScheduler::default();
        let stopped_at = Utc::now();
        scheduler
            .set_retry_count("fixture-session", stopped_at, 3)
            .await;

        let actual = (
            scheduler.retry_count("fixture-session", stopped_at).await,
            scheduler
                .retry_count("fixture-session", stopped_at + chrono::Duration::seconds(1))
                .await,
        );

        assert_eq!(actual, (3, 0));
    }
}
