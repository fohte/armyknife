use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use tokio::sync::{broadcast, watch};

use super::super::{
    ActionRuntime, PendingSessionResumes, SessionActionLocks, held_prompts as held_prompts_actions,
    live_until_done_runtime,
};
use crate::commands::agent::store::{self, WatchWebPromptHold, held_prompts};
use crate::commands::agent::types::{Engine, Session, SessionStatus};

mod held;
mod retry_scheduler;

use retry_scheduler::RetryContext;
pub(in crate::commands::agent::watch_web) use retry_scheduler::RetryScheduler;

const CODEX_RETRY_INTERVAL: Duration = Duration::from_secs(3);
const MAX_CODEX_RETRIES: u8 = 5;

enum IdleDecision {
    Wait,
    RetryCodex(RetryContext),
    RetryClaude {
        delay: Duration,
        context: RetryContext,
    },
    WaitForStoreEvent {
        retry_count: u8,
    },
    Ready,
}

#[derive(Clone)]
struct RestartWorkerContext {
    sessions_dir: PathBuf,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    retries: RetryScheduler,
    shutdown: Option<watch::Receiver<bool>>,
}

pub(in crate::commands::agent::watch_web) fn spawn_restart_when_idle(
    sessions_dir: PathBuf,
    events: broadcast::Receiver<()>,
    shutdown: watch::Receiver<bool>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    retries: RetryScheduler,
) {
    tokio::spawn(run(
        sessions_dir,
        events,
        shutdown,
        live_until_done_runtime(),
        resume_pending,
        session_action_locks,
        retries,
    ));
}

async fn run(
    sessions_dir: PathBuf,
    mut events: broadcast::Receiver<()>,
    mut shutdown: watch::Receiver<bool>,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    retries: RetryScheduler,
) {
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
        let mut ids = store::pending_watch_web_restart_when_idle_session_ids_from(&path)?;
        ids.extend(held_prompts::pending_session_ids(&path)?);
        ids.sort();
        ids.dedup();
        Ok::<_, anyhow::Error>(ids)
    })
    .await
    {
        Ok(Ok(session_ids)) => session_ids,
        Ok(Err(error)) => {
            tracing::warn!(error = %format!("{error:#}"), "failed to load sessions waiting for idle");
            return;
        }
        Err(error) => {
            tracing::warn!(error = %format!("{error:#}"), "idle wait query worker failed");
            return;
        }
    };
    retries.retain_pending(&session_ids).await;
    let worker_context = RestartWorkerContext {
        sessions_dir: sessions_dir.to_path_buf(),
        runtime,
        resume_pending,
        session_action_locks,
        retries,
        shutdown: Some(shutdown),
    };

    for session_id in session_ids {
        if let Err(error) =
            process_pending_with_retry(worker_context.clone(), session_id, RetryContext::default())
                .await
        {
            tracing::warn!(error = %format!("{error:#}"), "failed to process idle session");
        }
    }
}

pub(in crate::commands::agent::watch_web) async fn process_pending(
    sessions_dir: PathBuf,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    retries: RetryScheduler,
    shutdown: Option<watch::Receiver<bool>>,
    session_id: String,
) -> Result<bool> {
    let worker_context = RestartWorkerContext {
        sessions_dir,
        runtime,
        resume_pending,
        session_action_locks,
        retries,
        shutdown,
    };
    let result = process_pending_inner(worker_context, session_id, RetryContext::default()).await;
    if let Err(error) = &result {
        tracing::warn!(error = %format!("{error:#}"), "failed to process idle session");
    }
    result
}

fn process_pending_with_retry(
    worker_context: RestartWorkerContext,
    session_id: String,
    context: RetryContext,
) -> BoxFuture<'static, Result<()>> {
    Box::pin(async move {
        process_pending_inner(worker_context, session_id, context)
            .await
            .map(|_| ())
    })
}

async fn process_pending_inner(
    worker_context: RestartWorkerContext,
    session_id: String,
    mut context: RetryContext,
) -> Result<bool> {
    let guard = super::super::messages::lock_session_action(
        &worker_context.session_action_locks,
        &session_id,
    )
    .await;
    let load_path = worker_context.sessions_dir.clone();
    let load_id = session_id.clone();
    let (session, turn_ended_at, restart_pending, mut unsent) =
        tokio::task::spawn_blocking(move || {
            let session = store::load_session_from(&load_path, &load_id)?;
            // Subagent hooks keep moving `updated_at` after the turn has ended.
            let turn_ended_at = match &session {
                Some(session) if !session.pending_agent_task_ids.is_empty() => {
                    store::WatchWebReadStore::open(&load_path)
                        .agent_response_timestamps()?
                        .remove(&load_id)
                }
                _ => None,
            };
            let restart_pending = store::watch_web_restart_when_idle_from(&load_path, &load_id)?;
            let mut unsent = store::watch_web_queued_prompts_from(&load_path, &load_id)?;
            unsent.retain(|prompt| {
                matches!(
                    prompt.hold,
                    Some(WatchWebPromptHold::Held | WatchWebPromptHold::Delivering)
                )
            });
            Ok::<_, anyhow::Error>((session, turn_ended_at, restart_pending, unsent))
        })
        .await
        .context("pending idle lookup worker failed")??;
    if !restart_pending && unsent.is_empty() {
        worker_context.retries.cancel(&session_id).await;
        return Ok(false);
    }
    let Some(session) = session else {
        if restart_pending {
            clear_pending(
                &worker_context.sessions_dir,
                &session_id,
                &worker_context.retries,
            )
            .await?;
        }
        return Ok(false);
    };
    if unsent
        .iter()
        .any(|prompt| prompt.hold == Some(WatchWebPromptHold::Delivering))
    {
        held_prompts_actions::recover(worker_context.sessions_dir.clone(), session.clone())
            .await
            .map_err(|error| anyhow::anyhow!(error.message))?;
        unsent.retain(|prompt| prompt.hold == Some(WatchWebPromptHold::Held));
    }
    context.codex_retries = worker_context
        .retries
        .retry_count(&session_id, session.updated_at)
        .await;
    if context.claude_grace_elapsed_for != Some(session.updated_at) {
        context.claude_grace_elapsed_for = None;
    }
    if session.status == SessionStatus::Ended || session.archived_at.is_some() {
        let sessions_dir = worker_context.sessions_dir.clone();
        let give_up_id = session_id.clone();
        tokio::task::spawn_blocking(move || held_prompts::give_up(&sessions_dir, &give_up_id))
            .await
            .context("held message worker failed")??;
        if restart_pending {
            clear_pending(
                &worker_context.sessions_dir,
                &session_id,
                &worker_context.retries,
            )
            .await?;
        }
        return Ok(false);
    }
    if !super::accepts_held_message_except_codex(&session) {
        return Ok(false);
    }

    let runtime_for_status = worker_context.runtime.clone();
    let mut session_with_pending = session.clone();
    let (session_with_pending, codex_idle) = tokio::task::spawn_blocking(move || {
        runtime_for_status.include_restart_blocking_status(&mut session_with_pending);
        let should_check_codex = session_with_pending.engine == Engine::Codex
            && session_with_pending.status != SessionStatus::Paused;
        let codex_idle = !should_check_codex
            || runtime_for_status.codex_thread_is_idle(&session_with_pending.session_id);
        (session_with_pending, codex_idle)
    })
    .await
    .context("pending session status worker failed")?;
    // A pending restart goes first. Held messages go out while background work keeps it waiting.
    let restart =
        restart_pending && super::should_restart_when_idle_except_codex(&session_with_pending);
    let next_held = if restart {
        None
    } else {
        held::next(&worker_context.sessions_dir, &session_id, unsent).await?
    };
    if !restart && next_held.is_none() {
        return Ok(false);
    }
    let grace_since = turn_ended_at.unwrap_or(session_with_pending.updated_at);
    match decide_when_idle(
        &session_with_pending,
        codex_idle,
        context,
        grace_since,
        Utc::now(),
    ) {
        IdleDecision::Wait => Ok(false),
        IdleDecision::WaitForStoreEvent { retry_count } => {
            tracing::info!(
                event = "agent.watch_web.restart_when_idle.codex_retry_limit_reached",
                session_id,
                retry_count,
                restart,
                "idle session processing is waiting for another session-store event"
            );
            Ok(false)
        }
        IdleDecision::RetryCodex(next_context) => {
            if schedule_retry(
                &worker_context,
                CODEX_RETRY_INTERVAL,
                session_id.clone(),
                next_context.clone(),
            )
            .await
            {
                worker_context
                    .retries
                    .set_retry_count(
                        &session_id,
                        session_with_pending.updated_at,
                        next_context.codex_retries,
                    )
                    .await;
            }
            Ok(false)
        }
        IdleDecision::RetryClaude { delay, context } => {
            schedule_retry(&worker_context, delay, session_id, context).await;
            Ok(false)
        }
        IdleDecision::Ready => match next_held {
            Some(prompt) => {
                held::deliver(
                    worker_context,
                    session_id,
                    session_with_pending,
                    prompt,
                    guard,
                )
                .await?;
                Ok(false)
            }
            None => {
                execute_deferred_restart(worker_context, session_id, session_with_pending).await
            }
        },
    }
}

fn decide_when_idle(
    session: &Session,
    codex_idle: bool,
    context: RetryContext,
    grace_since: DateTime<Utc>,
    now: DateTime<Utc>,
) -> IdleDecision {
    if !super::accepts_held_message_except_codex(session) {
        return IdleDecision::Wait;
    }
    if session.engine == Engine::Codex && !codex_idle {
        let retry_count = context.codex_retries;
        return match next_codex_retry_context(context) {
            Some(context) => IdleDecision::RetryCodex(context),
            None => IdleDecision::WaitForStoreEvent { retry_count },
        };
    }
    if let Some(delay) = claude_restart_grace_delay(session, context.clone(), grace_since, now)
        && !delay.is_zero()
    {
        return IdleDecision::RetryClaude {
            delay,
            context: RetryContext {
                codex_retries: context.codex_retries,
                claude_grace_elapsed_for: Some(session.updated_at),
            },
        };
    }
    IdleDecision::Ready
}

async fn schedule_retry(
    worker_context: &RestartWorkerContext,
    delay: Duration,
    session_id: String,
    context: RetryContext,
) -> bool {
    worker_context
        .retries
        .schedule(delay, worker_context.clone(), session_id, context)
        .await
}

async fn execute_deferred_restart(
    worker_context: RestartWorkerContext,
    session_id: String,
    session: Session,
) -> Result<bool> {
    let session_start_generation = tokio::task::spawn_blocking({
        let sessions_dir = worker_context.sessions_dir.clone();
        let session_id = session_id.clone();
        move || store::watch_web_session_start_generation_from(&sessions_dir, &session_id)
    })
    .await
    .context("session generation lookup worker failed")??;
    if worker_context
        .resume_pending
        .is_pending(&session_id, session.status, session_start_generation)
        .await
    {
        return Ok(false);
    }

    let restart_path = worker_context.sessions_dir.clone();
    let runtime = worker_context.runtime.clone();
    let restart_result = tokio::task::spawn_blocking(move || {
        runtime.restart_session_when_idle(&restart_path, &session)
    })
    .await
    .context("session restart worker failed")?;
    match restart_result {
        Ok(false) => Ok(false),
        Ok(true) => {
            clear_pending(
                &worker_context.sessions_dir,
                &session_id,
                &worker_context.retries,
            )
            .await?;
            worker_context
                .resume_pending
                .mark_pending(session_id, session_start_generation)
                .await;
            Ok(true)
        }
        Err(error) => {
            if let Err(clear_error) = clear_pending(
                &worker_context.sessions_dir,
                &session_id,
                &worker_context.retries,
            )
            .await
            {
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
    since: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Option<Duration> {
    if session.engine != Engine::Claude
        || session.status != SessionStatus::Stopped
        || context.claude_grace_elapsed_for.as_ref() == Some(&session.updated_at)
    {
        return None;
    }
    super::super::super::session_restart::stopped_restart_grace_remaining(since, now)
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
    use super::super::super::tests::{ActionContext, action_context, session};
    use super::*;
    use crate::commands::agent::store;
    use crate::commands::agent::types::Engine;
    use serde_json::json;

    fn has_pending_restart(context: &ActionContext) -> bool {
        store::watch_web_session_states_from(&context.temp_dir.path().join("sessions"))
            .unwrap()
            .iter()
            .any(|state| state.session_id == "fixture-session" && state.restart_when_idle)
    }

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

    #[rstest::rstest]
    #[tokio::test]
    async fn restart_worker_processes_a_store_event(action_context: ActionContext) {
        let mut session = session("fixture-session");
        session.status = SessionStatus::Stopped;
        session.updated_at = Utc::now() - chrono::Duration::seconds(11);
        let sessions_dir = action_context.temp_dir.path().join("sessions");
        store::save_session_to(&sessions_dir, &session).unwrap();
        store::set_watch_web_restart_when_idle(&sessions_dir, &session.session_id, true).unwrap();
        *action_context
            .runtime
            .include_pending_permission_request
            .lock()
            .unwrap() = true;

        let (events_sender, events_receiver) = broadcast::channel(8);
        let (shutdown_sender, shutdown_receiver) = watch::channel(false);
        let pending_status_checked = action_context.runtime.pending_status_checks.notified();
        let restart_notification = action_context.runtime.restart_notifications.notified();
        let worker = tokio::spawn(run(
            sessions_dir.clone(),
            events_receiver,
            shutdown_receiver,
            action_context.runtime.clone(),
            PendingSessionResumes::new(action_context.resume_updates.clone()),
            action_context.session_action_locks.clone(),
            RetryScheduler::default(),
        ));
        tokio::time::timeout(Duration::from_secs(10), pending_status_checked)
            .await
            .unwrap();

        assert_eq!(
            (
                has_pending_restart(&action_context),
                action_context.runtime.calls.lock().unwrap().clone(),
            ),
            (true, Vec::new()),
        );
        *action_context
            .runtime
            .include_pending_permission_request
            .lock()
            .unwrap() = false;
        session.pending_permission_agent_ids.clear();
        store::save_session_to(&sessions_dir, &session).unwrap();
        events_sender.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), restart_notification)
            .await
            .unwrap();
        shutdown_sender.send(true).unwrap();
        worker.await.unwrap();

        assert_eq!(
            (
                has_pending_restart(&action_context),
                action_context.runtime.calls.lock().unwrap().clone(),
            ),
            (
                false,
                vec![json!({
                    "kind": "restart",
                    "sessionId": "fixture-session",
                    "engine": Engine::Claude,
                })],
            ),
        );
    }

    #[rstest::rstest]
    #[tokio::test]
    async fn worker_delivers_a_held_message_without_a_restart_request(
        action_context: ActionContext,
    ) {
        let mut session = session("fixture-session");
        session.status = SessionStatus::Stopped;
        session.updated_at = Utc::now() - chrono::Duration::seconds(11);
        let sessions_dir = action_context.temp_dir.path().join("sessions");
        store::save_session_to(&sessions_dir, &session).unwrap();
        held_prompts::insert(
            &sessions_dir,
            &session.session_id,
            "00000000-0000-4000-8000-000000000001",
            "first",
            &[],
            Utc::now(),
        )
        .unwrap();
        let (sent, sent_receiver) = tokio::sync::oneshot::channel();
        action_context.set_after_message(move || {
            let _ = sent.send(());
        });

        let (_events_sender, events_receiver) = broadcast::channel(8);
        let (shutdown_sender, shutdown_receiver) = watch::channel(false);
        let worker = tokio::spawn(run(
            sessions_dir.clone(),
            events_receiver,
            shutdown_receiver,
            action_context.runtime.clone(),
            PendingSessionResumes::new(action_context.resume_updates.clone()),
            action_context.session_action_locks.clone(),
            RetryScheduler::default(),
        ));
        tokio::time::timeout(Duration::from_secs(10), sent_receiver)
            .await
            .unwrap()
            .unwrap();
        shutdown_sender.send(true).unwrap();
        worker.await.unwrap();

        assert_eq!(
            held_prompts::pending_session_ids(&sessions_dir).unwrap(),
            Vec::<String>::new(),
        );
    }

    #[rstest::rstest]
    #[tokio::test]
    async fn worker_startup_settles_an_abandoned_delivery_without_sending_it(
        action_context: ActionContext,
    ) {
        let mut session = session("fixture-session");
        session.status = SessionStatus::Stopped;
        session.updated_at = Utc::now() - chrono::Duration::seconds(11);
        let sessions_dir = action_context.temp_dir.path().join("sessions");
        store::save_session_to(&sessions_dir, &session).unwrap();
        held_prompts::insert(
            &sessions_dir,
            &session.session_id,
            "00000000-0000-4000-8000-000000000001",
            "first",
            &[],
            Utc::now(),
        )
        .unwrap();
        // A process that stopped between taking the message and recording the result.
        held_prompts::claim(&sessions_dir, &session.session_id, 1, Utc::now()).unwrap();
        let (_events_sender, events_receiver) = broadcast::channel(8);
        let (shutdown_sender, shutdown_receiver) = watch::channel(false);
        // The worker returns right after its startup scan.
        shutdown_sender.send(true).unwrap();

        run(
            sessions_dir.clone(),
            events_receiver,
            shutdown_receiver,
            action_context.runtime.clone(),
            PendingSessionResumes::new(action_context.resume_updates.clone()),
            action_context.session_action_locks.clone(),
            RetryScheduler::default(),
        )
        .await;

        let holds = store::watch_web_queued_prompts_from(&sessions_dir, &session.session_id)
            .unwrap()
            .into_iter()
            .map(|prompt| prompt.hold)
            .collect::<Vec<_>>();
        assert_eq!(
            (holds, action_context.runtime.calls.lock().unwrap().clone()),
            (vec![Some(WatchWebPromptHold::Undelivered)], Vec::new()),
        );
    }
}
