use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::{Mutex, watch};

use super::process_pending_with_retry;
use super::{ActionRuntime, PendingSessionResumes, SessionActionLocks};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct RetryContext {
    pub(super) codex_retries: u8,
    pub(super) claude_grace_elapsed_for: Option<DateTime<Utc>>,
}

#[derive(Clone, Default)]
pub(super) struct RetryScheduler {
    pending: Arc<Mutex<HashMap<String, u64>>>,
    codex_retries: Arc<Mutex<HashMap<String, u8>>>,
    next_token: Arc<AtomicU64>,
}

impl RetryScheduler {
    pub(super) async fn schedule(
        &self,
        delay: Duration,
        sessions_dir: PathBuf,
        runtime: Arc<dyn ActionRuntime>,
        resume_pending: PendingSessionResumes,
        session_action_locks: SessionActionLocks,
        session_id: String,
        context: RetryContext,
        shutdown: Option<watch::Receiver<bool>>,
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
            let mut shutdown = shutdown;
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

            if let Err(error) = process_pending_with_retry(
                sessions_dir,
                runtime,
                resume_pending,
                session_action_locks,
                session_id,
                context,
                scheduler,
                shutdown,
            )
            .await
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

    pub(super) async fn retry_count(&self, session_id: &str) -> u8 {
        self.codex_retries
            .lock()
            .await
            .get(session_id)
            .copied()
            .unwrap_or_default()
    }

    pub(super) async fn set_retry_count(&self, session_id: &str, retries: u8) {
        self.codex_retries
            .lock()
            .await
            .insert(session_id.to_string(), retries);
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
