use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use tokio::sync::{Mutex, broadcast, watch};

use super::super::{
    ActionRuntime, PendingSessionResumes, SessionActionLocks, live_until_done_runtime,
};
use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, Session, SessionStatus};

const CODEX_RETRY_INTERVAL: Duration = Duration::from_secs(3);
const MAX_CODEX_RETRIES: u8 = 5;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RetryContext {
    codex_retries: u8,
    claude_grace_elapsed_for: Option<DateTime<Utc>>,
}

enum RestartDecision {
    Wait,
    RetryCodex(RetryContext),
    RetryClaude {
        delay: Duration,
        context: RetryContext,
    },
    WaitForStoreEvent {
        retry_count: u8,
    },
    Restart,
}

#[derive(Clone, Default)]
struct RetryScheduler {
    pending: Arc<Mutex<HashMap<String, u64>>>,
    codex_retries: Arc<Mutex<HashMap<String, u8>>>,
    next_token: Arc<AtomicU64>,
}

impl RetryScheduler {
    async fn schedule(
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

    async fn cancel(&self, session_id: &str) {
        self.pending.lock().await.remove(session_id);
        self.codex_retries.lock().await.remove(session_id);
    }

    async fn retry_count(&self, session_id: &str) -> u8 {
        self.codex_retries
            .lock()
            .await
            .get(session_id)
            .copied()
            .unwrap_or_default()
    }

    async fn set_retry_count(&self, session_id: &str, retries: u8) {
        self.codex_retries
            .lock()
            .await
            .insert(session_id.to_string(), retries);
    }

    async fn retain_pending(&self, session_ids: &[String]) {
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

pub(in crate::commands::agent::watch_web) fn spawn_restart_when_idle(
    sessions_dir: PathBuf,
    events: broadcast::Receiver<()>,
    shutdown: watch::Receiver<bool>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
) {
    tokio::spawn(run(
        sessions_dir,
        events,
        shutdown,
        live_until_done_runtime(),
        resume_pending,
        session_action_locks,
    ));
}

pub(in crate::commands::agent::watch_web) async fn run(
    sessions_dir: PathBuf,
    mut events: broadcast::Receiver<()>,
    mut shutdown: watch::Receiver<bool>,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
) {
    let retries = RetryScheduler::default();
    process_all(
        &sessions_dir,
        runtime.clone(),
        resume_pending.clone(),
        session_action_locks.clone(),
        retries.clone(),
        shutdown.clone(),
    )
    .await;
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            event = events.recv() => match event {
                Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) => {
                    process_all(
                        &sessions_dir,
                        runtime.clone(),
                        resume_pending.clone(),
                        session_action_locks.clone(),
                        retries.clone(),
                        shutdown.clone(),
                    )
                    .await;
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
        }
    }
}

async fn process_all(
    sessions_dir: &Path,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    retries: RetryScheduler,
    shutdown: watch::Receiver<bool>,
) {
    let path = sessions_dir.to_path_buf();
    let session_ids = match tokio::task::spawn_blocking(move || {
        store::pending_watch_web_restart_when_idle_session_ids_from(&path)
    })
    .await
    {
        Ok(Ok(session_ids)) => session_ids,
        Ok(Err(error)) => {
            tracing::warn!(error = %format!("{error:#}"), "failed to load pending restart-when-idle requests");
            return;
        }
        Err(error) => {
            tracing::warn!(error = %format!("{error:#}"), "pending restart-when-idle query worker failed");
            return;
        }
    };
    retries.retain_pending(&session_ids).await;

    for session_id in session_ids {
        let context = RetryContext {
            codex_retries: retries.retry_count(&session_id).await,
            claude_grace_elapsed_for: None,
        };
        if let Err(error) = process_pending_with_retry(
            sessions_dir.to_path_buf(),
            runtime.clone(),
            resume_pending.clone(),
            session_action_locks.clone(),
            session_id,
            context,
            retries.clone(),
            Some(shutdown.clone()),
        )
        .await
        {
            tracing::warn!(error = %format!("{error:#}"), "failed to restart idle session");
        }
    }
}

pub(in crate::commands::agent::watch_web) async fn process_pending(
    sessions_dir: PathBuf,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    session_id: String,
) -> Result<()> {
    let retries = RetryScheduler::default();
    let result = process_pending_inner(
        sessions_dir,
        runtime,
        resume_pending,
        session_action_locks,
        session_id,
        RetryContext::default(),
        retries,
        None,
    )
    .await;
    if let Err(error) = &result {
        tracing::warn!(error = %format!("{error:#}"), "failed to restart idle session");
    }
    result
}

async fn process_pending_with_retry(
    sessions_dir: PathBuf,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    session_id: String,
    context: RetryContext,
    retries: RetryScheduler,
    shutdown: Option<watch::Receiver<bool>>,
) -> Result<()> {
    process_pending_inner(
        sessions_dir,
        runtime,
        resume_pending,
        session_action_locks,
        session_id,
        context,
        retries,
        shutdown,
    )
    .await
}

async fn process_pending_inner(
    sessions_dir: PathBuf,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    session_id: String,
    context: RetryContext,
    retries: RetryScheduler,
    shutdown: Option<watch::Receiver<bool>>,
) -> Result<()> {
    let _guard =
        super::super::messages::lock_session_action(&session_action_locks, &session_id).await;
    let load_path = sessions_dir.clone();
    let load_id = session_id.clone();
    let loaded = tokio::task::spawn_blocking(move || {
        let session = store::load_session_from(&load_path, &load_id)?;
        let restart_pending = store::watch_web_restart_when_idle_from(&load_path, &load_id)?;
        Ok::<_, anyhow::Error>((session, restart_pending))
    })
    .await
    .context("pending restart lookup worker failed")??;
    if !loaded.1 {
        retries.cancel(&session_id).await;
        return Ok(());
    }
    let Some(session) = loaded.0 else {
        clear_pending(&sessions_dir, &session_id, &retries).await?;
        return Ok(());
    };
    if session.status == SessionStatus::Ended || session.archived_at.is_some() {
        clear_pending(&sessions_dir, &session_id, &retries).await?;
        return Ok(());
    }
    if !super::should_restart_when_idle_except_codex(&session) {
        return Ok(());
    }

    let runtime_for_status = runtime.clone();
    let mut session_with_pending = session.clone();
    let (session_with_pending, codex_idle) = tokio::task::spawn_blocking(move || {
        runtime_for_status.include_pending_status(&mut session_with_pending);
        let should_check_codex = session_with_pending.engine == Engine::Codex
            && session_with_pending.status != SessionStatus::Paused;
        let codex_idle = !should_check_codex
            || runtime_for_status.codex_thread_is_idle(&session_with_pending.session_id);
        (session_with_pending, codex_idle)
    })
    .await
    .context("pending session status worker failed")?;
    match decide_restart(&session_with_pending, codex_idle, context, Utc::now()) {
        RestartDecision::Wait => Ok(()),
        RestartDecision::WaitForStoreEvent { retry_count } => {
            tracing::info!(
                event = "agent.watch_web.restart_when_idle.codex_retry_limit_reached",
                session_id,
                retry_count,
                "deferred restart is waiting for another session-store event"
            );
            Ok(())
        }
        RestartDecision::RetryCodex(next_context) => {
            if schedule_retry(
                &retries,
                CODEX_RETRY_INTERVAL,
                &sessions_dir,
                runtime,
                resume_pending,
                session_action_locks,
                session_id.clone(),
                next_context.clone(),
                shutdown,
            )
            .await
            {
                retries
                    .set_retry_count(&session_id, next_context.codex_retries)
                    .await;
            }
            Ok(())
        }
        RestartDecision::RetryClaude { delay, context } => {
            schedule_retry(
                &retries,
                delay,
                &sessions_dir,
                runtime,
                resume_pending,
                session_action_locks,
                session_id,
                context,
                shutdown,
            )
            .await;
            Ok(())
        }
        RestartDecision::Restart => {
            execute_deferred_restart(
                sessions_dir,
                runtime,
                resume_pending,
                session_id,
                retries,
                session_with_pending,
            )
            .await
        }
    }
}

fn decide_restart(
    session: &Session,
    codex_idle: bool,
    context: RetryContext,
    now: DateTime<Utc>,
) -> RestartDecision {
    if !super::should_restart_when_idle_except_codex(session) {
        return RestartDecision::Wait;
    }
    if session.engine == Engine::Codex && !codex_idle {
        let retry_count = context.codex_retries;
        return match next_codex_retry_context(context) {
            Some(context) => RestartDecision::RetryCodex(context),
            None => RestartDecision::WaitForStoreEvent { retry_count },
        };
    }
    if let Some(delay) = claude_restart_grace_delay(session, context.clone(), now)
        && !delay.is_zero()
    {
        return RestartDecision::RetryClaude {
            delay,
            context: RetryContext {
                codex_retries: context.codex_retries,
                claude_grace_elapsed_for: Some(session.updated_at.clone()),
            },
        };
    }
    RestartDecision::Restart
}

async fn schedule_retry(
    retries: &RetryScheduler,
    delay: Duration,
    sessions_dir: &Path,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    session_id: String,
    context: RetryContext,
    shutdown: Option<watch::Receiver<bool>>,
) -> bool {
    retries
        .schedule(
            delay,
            sessions_dir.to_path_buf(),
            runtime,
            resume_pending,
            session_action_locks,
            session_id,
            context,
            shutdown,
        )
        .await
}

async fn execute_deferred_restart(
    sessions_dir: PathBuf,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_id: String,
    retries: RetryScheduler,
    session: Session,
) -> Result<()> {
    let session_start_generation = tokio::task::spawn_blocking({
        let sessions_dir = sessions_dir.clone();
        let session_id = session_id.clone();
        move || store::watch_web_session_start_generation_from(&sessions_dir, &session_id)
    })
    .await
    .context("session generation lookup worker failed")??;
    if resume_pending
        .is_pending(&session_id, session.status, session_start_generation)
        .await
    {
        return Ok(());
    }

    let restart_path = sessions_dir.clone();
    let restart_result = tokio::task::spawn_blocking(move || {
        runtime.restart_session_when_idle(&restart_path, &session)
    })
    .await
    .context("session restart worker failed")?;
    match restart_result {
        Ok(false) => Ok(()),
        Ok(true) => {
            clear_pending(&sessions_dir, &session_id, &retries).await?;
            resume_pending
                .mark_pending(session_id, session_start_generation)
                .await;
            Ok(())
        }
        Err(error) => {
            if let Err(clear_error) = clear_pending(&sessions_dir, &session_id, &retries).await {
                return Err(error).context(format!(
                    "could not clear the restart request after restart failed: {clear_error:#}"
                ));
            }
            Err(error)
        }
    }
}

async fn clear_pending(
    sessions_dir: &Path,
    session_id: &str,
    retries: &RetryScheduler,
) -> Result<()> {
    set_pending(sessions_dir, session_id, false).await?;
    retries.cancel(session_id).await;
    Ok(())
}

async fn set_pending(sessions_dir: &Path, session_id: &str, pending: bool) -> Result<()> {
    let sessions_dir = sessions_dir.to_path_buf();
    let session_id = session_id.to_owned();
    tokio::task::spawn_blocking(move || {
        store::set_watch_web_restart_when_idle(&sessions_dir, &session_id, pending)
    })
    .await
    .context("restart-when-idle persistence worker failed")??;
    Ok(())
}

fn claude_restart_grace_delay(
    session: &Session,
    context: RetryContext,
    now: DateTime<Utc>,
) -> Option<Duration> {
    if session.engine != Engine::Claude
        || session.status != SessionStatus::Stopped
        || context.claude_grace_elapsed_for.as_ref() == Some(&session.updated_at)
    {
        return None;
    }
    super::super::super::session_restart::stopped_restart_grace_remaining(
        session.updated_at.clone(),
        now,
    )
}

fn next_codex_retry_context(context: RetryContext) -> Option<RetryContext> {
    let next_retry = context.codex_retries.saturating_add(1);
    (next_retry <= MAX_CODEX_RETRIES).then_some(RetryContext {
        codex_retries: next_retry,
        claude_grace_elapsed_for: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_idle_rechecks_stop_after_the_retry_limit() {
        let retry_count = (0..=MAX_CODEX_RETRIES + 1)
            .map(|codex_retries| {
                next_codex_retry_context(RetryContext {
                    codex_retries,
                    claude_grace_elapsed_for: None,
                })
                .map(|context| context.codex_retries)
            })
            .collect::<Vec<_>>();

        assert_eq!(
            retry_count,
            vec![Some(1), Some(2), Some(3), Some(4), Some(5), None, None]
        );
    }
}
