use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::Utc;
use futures_util::future::BoxFuture;
use tokio::sync::{broadcast, watch};

use super::super::{
    ActionRuntime, PendingSessionResumes, SessionActionLocks, held_prompts as held_prompts_actions,
    live_until_done_runtime,
};
use crate::commands::agent::store::{self, WatchWebPromptHold, held_prompts};
use crate::commands::agent::types::{Engine, Session, SessionStatus};

mod decision;
mod held;
mod retry_scheduler;

use decision::{IdleDecision, decide_when_idle};
use retry_scheduler::RetryContext;
pub(in crate::commands::agent::watch_web) use retry_scheduler::RetryScheduler;

const CODEX_RETRY_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Clone)]
struct RestartWorkerContext {
    sessions_dir: PathBuf,
    read_store: store::WatchWebReadStore,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    retries: RetryScheduler,
    shutdown: Option<watch::Receiver<bool>>,
}

pub(in crate::commands::agent::watch_web) fn spawn_restart_when_idle(
    sessions_dir: PathBuf,
    read_store: store::WatchWebReadStore,
    events: broadcast::Receiver<()>,
    shutdown: watch::Receiver<bool>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    retries: RetryScheduler,
) {
    tokio::spawn(run(
        sessions_dir,
        read_store,
        events,
        shutdown,
        live_until_done_runtime(),
        resume_pending,
        session_action_locks,
        retries,
    ));
}

#[expect(
    clippy::too_many_arguments,
    reason = "Keep the worker's event and execution dependencies explicit"
)]
async fn run(
    sessions_dir: PathBuf,
    read_store: store::WatchWebReadStore,
    mut events: broadcast::Receiver<()>,
    mut shutdown: watch::Receiver<bool>,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    retries: RetryScheduler,
) {
    process_all(
        &sessions_dir,
        read_store.clone(),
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
                        read_store.clone(),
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
    read_store: store::WatchWebReadStore,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    retries: RetryScheduler,
    shutdown: watch::Receiver<bool>,
) {
    let query_store = read_store.clone();
    let session_ids = match tokio::task::spawn_blocking(move || {
        let mut ids = query_store.pending_watch_web_restart_when_idle_session_ids()?;
        ids.extend(query_store.pending_held_prompt_session_ids()?);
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
        read_store,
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

#[expect(
    clippy::too_many_arguments,
    reason = "Keep action and retry dependencies explicit at the worker boundary"
)]
pub(in crate::commands::agent::watch_web) async fn process_pending(
    sessions_dir: PathBuf,
    read_store: store::WatchWebReadStore,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    retries: RetryScheduler,
    shutdown: Option<watch::Receiver<bool>>,
    session_id: String,
) -> Result<bool> {
    let worker_context = RestartWorkerContext {
        sessions_dir,
        read_store,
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
    let read_store = worker_context.read_store.clone();
    let load_id = session_id.clone();
    let (session, turn_ended_at, restart_pending, mut unsent) =
        tokio::task::spawn_blocking(move || {
            let session = read_store.load_session(&load_id)?;
            // Subagent hooks keep moving `updated_at` after the turn has ended.
            let turn_ended_at = match &session {
                Some(session)
                    if session.has_turn_ended() && !session.pending_agent_task_ids.is_empty() =>
                {
                    read_store
                        .agent_response_timestamps_for_sessions(std::slice::from_ref(&load_id))?
                        .get(&load_id)
                        .copied()
                }
                _ => None,
            };
            let restart_pending = read_store.watch_web_restart_when_idle(&load_id)?;
            let mut unsent = read_store.watch_web_queued_prompts_for_delivery(&load_id)?;
            unsent.retain(|prompt| {
                prompt
                    .hold
                    .is_some_and(|hold| hold.is_held() || hold == WatchWebPromptHold::Delivering)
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
        unsent.retain(|prompt| prompt.hold.is_some_and(WatchWebPromptHold::is_held));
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
    let accepts_held = super::accepts_held_message_except_codex(&session);
    let failed_restart = restart_pending && session.status == SessionStatus::Failed;
    if !failed_restart && !accepts_held {
        return Ok(false);
    }

    let runtime_for_status = worker_context.runtime.clone();
    let mut session_with_pending = session.clone();
    let session_with_pending = tokio::task::spawn_blocking(move || {
        runtime_for_status.include_restart_blocking_status(&mut session_with_pending);
        session_with_pending
    })
    .await
    .context("pending session status worker failed")?;
    // A pending restart goes first. Held messages go out while background work keeps it waiting.
    let restart =
        restart_pending && super::should_restart_when_idle_except_codex(&session_with_pending);
    let next_held = if restart || !accepts_held {
        None
    } else {
        held::next(worker_context.read_store.clone(), &session_id, unsent).await?
    };
    if !restart && next_held.is_none() {
        return Ok(false);
    }
    // Asks the Codex app server, so only when there is something to do.
    let codex_idle = if session_with_pending.engine == Engine::Codex
        && session_with_pending.status != SessionStatus::Paused
    {
        let runtime = worker_context.runtime.clone();
        let codex_session_id = session_with_pending.session_id.clone();
        tokio::task::spawn_blocking(move || runtime.codex_thread_is_idle(&codex_session_id))
            .await
            .context("codex thread status worker failed")?
    } else {
        true
    };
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
        let read_store = worker_context.read_store.clone();
        let session_id = session_id.clone();
        move || read_store.watch_web_session_start_generation(&session_id)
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

#[cfg(test)]
mod tests {
    use super::super::super::tests::{ActionContext, action_context, session};
    use super::*;
    use crate::commands::agent::store;

    fn has_pending_restart(context: &ActionContext) -> bool {
        store::watch_web_session_states_from(&context.temp_dir.path().join("sessions"))
            .unwrap()
            .iter()
            .any(|state| state.session_id == "fixture-session" && state.restart_when_idle)
    }

    struct PendingRestart {
        action_context: ActionContext,
        session: Session,
        sessions_dir: PathBuf,
    }

    #[rstest::fixture]
    fn pending_restart(action_context: ActionContext) -> PendingRestart {
        let mut session = session("fixture-session");
        session.status = SessionStatus::Stopped;
        session.updated_at = Utc::now() - chrono::Duration::seconds(11);
        let sessions_dir = action_context.temp_dir.path().join("sessions");
        store::save_session_to(&sessions_dir, &session).unwrap();
        store::set_watch_web_restart_when_idle(&sessions_dir, &session.session_id, true).unwrap();
        PendingRestart {
            action_context,
            session,
            sessions_dir,
        }
    }

    #[rstest::rstest]
    #[tokio::test]
    async fn restart_worker_processes_a_store_event(pending_restart: PendingRestart) {
        let PendingRestart {
            action_context,
            mut session,
            sessions_dir,
        } = pending_restart;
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
            store::WatchWebReadStore::open(&sessions_dir),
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
                vec![serde_json::json!({
                    "kind": "restart",
                    "sessionId": "fixture-session",
                    "engine": crate::commands::agent::types::Engine::Claude,
                })],
            ),
        );
    }

    #[rstest::rstest]
    #[tokio::test]
    async fn restart_worker_reuses_its_connection_after_the_database_path_changes(
        pending_restart: PendingRestart,
    ) {
        let PendingRestart {
            action_context,
            session,
            sessions_dir,
        } = pending_restart;
        let read_store = store::WatchWebReadStore::open(&sessions_dir);
        let verify_read_store = read_store.clone();
        *action_context
            .runtime
            .include_pending_permission_request
            .lock()
            .unwrap() = true;

        let (events_sender, events_receiver) = broadcast::channel(8);
        let (shutdown_sender, shutdown_receiver) = watch::channel(false);
        let pending_status_checked = action_context.runtime.pending_status_checks.notified();
        let worker = tokio::spawn(run(
            sessions_dir.clone(),
            read_store,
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

        let event_status_checked = action_context.runtime.pending_status_checks.notified();
        events_sender.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), event_status_checked)
            .await
            .unwrap();

        let database_path = sessions_dir.join("sessions.db");
        let renamed_database_path = sessions_dir.join("sessions.db.fixture-renamed");
        std::fs::rename(&database_path, &renamed_database_path).unwrap();
        std::fs::create_dir(&database_path).unwrap();
        let fresh_connection_failed =
            store::load_session_from(&sessions_dir, &session.session_id).is_err();

        let second_event_status_checked = action_context.runtime.pending_status_checks.notified();
        events_sender.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), second_event_status_checked)
            .await
            .unwrap();
        shutdown_sender.send(true).unwrap();
        worker.await.unwrap();

        assert_eq!(
            (
                fresh_connection_failed,
                verify_read_store
                    .watch_web_restart_when_idle(&session.session_id)
                    .unwrap(),
                action_context.runtime.calls.lock().unwrap().clone(),
            ),
            (true, true, Vec::new()),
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
        let read_store = store::WatchWebReadStore::open(&sessions_dir);
        let (sent, sent_receiver) = tokio::sync::oneshot::channel();
        action_context.set_after_message(move || {
            let _ = sent.send(());
        });

        let (_events_sender, events_receiver) = broadcast::channel(8);
        let (shutdown_sender, shutdown_receiver) = watch::channel(false);
        let worker = tokio::spawn(run(
            sessions_dir.clone(),
            read_store,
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
            store::WatchWebReadStore::open(&sessions_dir)
                .pending_held_prompt_session_ids()
                .unwrap(),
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
        let read_store = store::WatchWebReadStore::open(&sessions_dir);
        let (_events_sender, events_receiver) = broadcast::channel(8);
        let (shutdown_sender, shutdown_receiver) = watch::channel(false);
        // The worker returns right after its startup scan.
        shutdown_sender.send(true).unwrap();

        run(
            sessions_dir.clone(),
            read_store,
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
