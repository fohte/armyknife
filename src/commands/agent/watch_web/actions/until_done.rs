use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use tokio::sync::{Mutex, OwnedMutexGuard, broadcast};

use super::super::super::store;
use super::super::super::types::{Engine, Session, SessionStatus};
use super::ActionRuntime;
use super::messages::{self, QueuedPromptDelivery};
use super::resume::{
    PendingSessionResumes, RESUME_START_TIMEOUT, ResumeStartupStatus, is_awaiting_session_start,
};

pub(in crate::commands::agent::watch_web) struct UntilDoneContinuation<'a> {
    pub(in crate::commands::agent::watch_web) sessions_dir: &'a Path,
    pub(in crate::commands::agent::watch_web) session: Session,
    pub(in crate::commands::agent::watch_web) task_id: &'a str,
    pub(in crate::commands::agent::watch_web) targets: &'a [String],
    pub(in crate::commands::agent::watch_web) message: &'a str,
    pub(in crate::commands::agent::watch_web) session_store_events: broadcast::Receiver<()>,
    pub(in crate::commands::agent::watch_web) resume_pending: PendingSessionResumes,
    pub(in crate::commands::agent::watch_web) runtime: Arc<dyn ActionRuntime>,
}

pub(in crate::commands::agent::watch_web) async fn continue_until_done(
    continuation: UntilDoneContinuation<'_>,
) -> Result<Option<(DateTime<Utc>, OwnedMutexGuard<()>, std::fs::File)>> {
    let UntilDoneContinuation {
        sessions_dir,
        session,
        task_id,
        targets,
        message,
        session_store_events,
        resume_pending,
        runtime,
    } = continuation;
    let sessions_dir = sessions_dir.to_owned();
    let requested_session_id = session.session_id.clone();
    let current_session_id = tokio::task::spawn_blocking({
        let sessions_dir = sessions_dir.clone();
        move || store::resolve_current_session_id_from(&sessions_dir, &requested_session_id)
    })
    .await??;
    let delivery_lock = tokio::task::spawn_blocking({
        let sessions_dir = sessions_dir.clone();
        let session_id = current_session_id.clone();
        move || store::lock_watch_web_until_done_delivery_from(&sessions_dir, &session_id)
    })
    .await??;
    let session_action_guard = Arc::new(Mutex::new(Some(
        messages::lock_session_action(&current_session_id).await,
    )));
    let current_session =
        load_current_session_status(&sessions_dir, &current_session_id, Arc::clone(&runtime))
            .await?;
    if current_session.archived_at.is_some()
        || store::is_session_closed_from(&sessions_dir, &current_session_id)?
        || !store::watch_web_until_done_wait_matches_from(
            &sessions_dir,
            &current_session_id,
            task_id,
            targets,
        )?
    {
        return Ok(None);
    }
    let delivery_message_id = tokio::task::spawn_blocking({
        let sessions_dir = sessions_dir.clone();
        let session_id = current_session_id.clone();
        let task_id = task_id.to_owned();
        let targets = targets.to_vec();
        move || {
            store::claim_watch_web_until_done_delivery_id_from(
                &sessions_dir,
                &session_id,
                &task_id,
                &targets,
            )
        }
    })
    .await??;
    let Some(delivery_message_id) = delivery_message_id else {
        return Ok(None);
    };
    let sent_at = tokio::task::spawn_blocking({
        let sessions_dir = sessions_dir.clone();
        let session_id = current_session_id.clone();
        let message_id = delivery_message_id.clone();
        move || {
            store::watch_web_until_done_delivery_sent_at_from(
                &sessions_dir,
                &session_id,
                &message_id,
            )
        }
    })
    .await??;
    let task_id = task_id.to_owned();
    let targets = targets.to_vec();
    let sessions_dir_for_delivery = sessions_dir.clone();
    let session_id_for_log = current_session_id.clone();
    let session_action_guard_for_delivery = Arc::clone(&session_action_guard);
    let resumed_at = continue_until_done_if_unsent(sent_at, || async move {
        let session =
            load_current_session_status(&sessions_dir, &current_session_id, Arc::clone(&runtime))
                .await?;
        let marker = if session.engine == Engine::Claude {
            let marker_sessions_dir = sessions_dir.clone();
            let marker_session_id = session.session_id.clone();
            Some(
                tokio::task::spawn_blocking(move || {
                    store::ensure_watch_web_user_marker_from(
                        &marker_sessions_dir,
                        &marker_session_id,
                    )
                })
                .await??,
            )
        } else {
            None
        };
        let resumed_at = continue_until_done_with(
            &session,
            message,
            delivery_message_id.clone(),
            {
                let runtime = Arc::clone(&runtime);
                let resume_sessions_dir = sessions_dir.clone();
                let resume_pending = resume_pending.clone();
                let guard_for_resume = Arc::clone(&session_action_guard_for_delivery);
                move |session| {
                    let mut session_store_events = session_store_events;
                    Box::pin(async move {
                        let session_id = session.session_id.clone();
                        let current_session = load_current_session_status(
                            &resume_sessions_dir,
                            &session_id,
                            Arc::clone(&runtime),
                        )
                        .await?;
                        let current_generation = {
                            let sessions_dir = resume_sessions_dir.clone();
                            let session_id = session_id.clone();
                            tokio::task::spawn_blocking(move || {
                                store::watch_web_session_start_generation_from(
                                    &sessions_dir,
                                    &session_id,
                                )
                            })
                            .await??
                        };
                        let startup_status = resume_pending
                            .startup_status(&session_id, current_session.status, current_generation)
                            .await;
                        let mut wait_for_start = false;
                        let resumed_pane_id = match startup_status {
                            Some((ResumeStartupStatus::Pending, _)) => {
                                wait_for_start = true;
                                current_session.tmux_info.map(|tmux_info| tmux_info.pane_id)
                            }
                            Some((ResumeStartupStatus::Stuck, _)) => {
                                anyhow::bail!("session startup is stuck");
                            }
                            None if matches!(
                                current_session.status,
                                SessionStatus::Ended | SessionStatus::Paused
                            ) =>
                            {
                                let runtime = Arc::clone(&runtime);
                                let pane_id = tokio::task::spawn_blocking(move || {
                                    runtime.resume_session(&current_session)
                                })
                                .await
                                .map_err(anyhow::Error::from)?
                                .map_err(|error| {
                                    anyhow::anyhow!(
                                        "failed to resume the waiting session: {error:#}"
                                    )
                                })?;
                                resume_pending
                                    .mark_pending(session_id.clone(), current_generation)
                                    .await;
                                wait_for_start = true;
                                pane_id
                            }
                            None => current_session.tmux_info.map(|tmux_info| tmux_info.pane_id),
                        };
                        if let Some(pane_id) = &resumed_pane_id {
                            let pane_id = pane_id.clone();
                            let persisted_session_id = session_id.clone();
                            let persisted_sessions_dir = resume_sessions_dir.clone();
                            let persist_result = tokio::task::spawn_blocking(move || {
                                store::update_session_in(
                                    &persisted_sessions_dir,
                                    &persisted_session_id,
                                    |session| {
                                        let Some(tmux_info) = session.tmux_info.as_mut() else {
                                            return false;
                                        };
                                        tmux_info.pane_id = pane_id;
                                        true
                                    },
                                )
                            })
                            .await
                            .map_err(anyhow::Error::from)
                            .and_then(|result| result);
                            if let Err(error) = persist_result {
                                tracing::warn!(
                                    %error,
                                    session_id = %session_id,
                                    "failed to persist resumed session pane ID"
                                );
                            }
                        }
                        if wait_for_start {
                            drop(guard_for_resume.lock().await.take());
                            let (generation, status) = wait_for_session_start(
                                &resume_sessions_dir,
                                &session_id,
                                current_generation,
                                &mut session_store_events,
                            )
                            .await
                            .context("failed waiting for the resumed session to start")?;
                            *guard_for_resume.lock().await =
                                Some(messages::lock_session_action(&session_id).await);
                            let _ = resume_pending
                                .startup_status(&session_id, status, generation)
                                .await;
                        }
                        Ok(resumed_pane_id)
                    })
                }
            },
            {
                let runtime = Arc::clone(&runtime);
                let send_sessions_dir = sessions_dir.clone();
                let send_session_id = current_session_id.clone();
                let send_task_id = task_id.clone();
                let send_targets = targets.clone();
                let action_guard = Arc::clone(&session_action_guard_for_delivery);
                move |_session, message, message_id| {
                    Box::pin(async move {
                        let guard =
                            action_guard.lock().await.take().ok_or_else(|| {
                                anyhow::anyhow!("session action lock is unavailable")
                            })?;
                        let session = load_current_session_status(
                            &send_sessions_dir,
                            &send_session_id,
                            Arc::clone(&runtime),
                        )
                        .await?;
                        if session.archived_at.is_some()
                            || store::is_session_closed_from(&send_sessions_dir, &send_session_id)?
                            || !store::watch_web_until_done_wait_matches_from(
                                &send_sessions_dir,
                                &send_session_id,
                                &send_task_id,
                                &send_targets,
                            )?
                        {
                            anyhow::bail!("until-done wait was cancelled before delivery");
                        }
                        messages::send_queued_prompt(QueuedPromptDelivery {
                            runtime,
                            sessions_dir: send_sessions_dir,
                            session,
                            marker,
                            message_id: Some(message_id),
                            action_event_kind: Some(
                                store::WatchWebActionEventKind::UntilDoneContinue,
                            ),
                            queued_content: String::new(),
                            message_content: message,
                            queued_attachments: Vec::new(),
                            attachment_paths: Vec::new(),
                            cleanup_attachments_on_failure: false,
                        })
                        .await
                        .map(|_| ())
                        .map_err(|error| {
                            anyhow::anyhow!("failed to send continuation: {}", error.message)
                        })?;
                        *action_guard.lock().await = Some(guard);
                        Ok(())
                    })
                }
            },
        )
        .await?;
        let session_id_for_sent = current_session_id.clone();
        let sent = tokio::task::spawn_blocking(move || {
            store::mark_watch_web_until_done_delivery_sent_from(
                &sessions_dir_for_delivery,
                &session_id_for_sent,
                &task_id,
                &targets,
                &delivery_message_id,
                resumed_at,
            )
        })
        .await;
        match sent {
            Ok(Ok(true)) => {}
            Ok(Ok(false)) => tracing::debug!(
                session_id = %session_id_for_log,
                "until-done delivery was sent after its wait was cleared"
            ),
            Ok(Err(error)) => tracing::warn!(
                %error,
                session_id = %session_id_for_log,
                "failed to record sent until-done delivery"
            ),
            Err(error) => tracing::warn!(
                %error,
                session_id = %session_id_for_log,
                "failed to join sent until-done delivery record"
            ),
        }
        Ok(resumed_at)
    })
    .await?;
    let session_action_guard =
        session_action_guard.lock().await.take().ok_or_else(|| {
            anyhow::anyhow!("session action lock was not retained after delivery")
        })?;
    Ok(Some((resumed_at, session_action_guard, delivery_lock)))
}

async fn continue_until_done_if_unsent<F, Fut>(
    sent_at: Option<DateTime<Utc>>,
    deliver: F,
) -> Result<DateTime<Utc>>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<DateTime<Utc>>>,
{
    match sent_at {
        Some(sent_at) => Ok(sent_at),
        None => deliver().await,
    }
}

async fn load_current_session_status(
    sessions_dir: &std::path::Path,
    session_id: &str,
    runtime: Arc<dyn ActionRuntime>,
) -> Result<Session> {
    let sessions_dir = sessions_dir.to_owned();
    let session_id = session_id.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut session =
            store::load_session_from(&sessions_dir, &session_id)?.ok_or_else(|| {
                anyhow::anyhow!("session {session_id} disappeared before continuation")
            })?;
        if let Some(active) = runtime
            .list_sessions_with_bg_run_status()?
            .into_iter()
            .find(|active| active.session_id == session_id)
        {
            session = active;
        } else {
            runtime.include_pending_status(&mut session);
        }
        Ok(session)
    })
    .await?
}

async fn wait_for_session_start(
    sessions_dir: &std::path::Path,
    session_id: &str,
    start_generation: i64,
    session_store_events: &mut broadcast::Receiver<()>,
) -> Result<(i64, SessionStatus)> {
    let sessions_dir = sessions_dir.to_owned();
    let session_id = session_id.to_owned();
    tokio::time::timeout(RESUME_START_TIMEOUT, async {
        loop {
            let sessions_dir = sessions_dir.clone();
            let session_id = session_id.clone();
            let (current_generation, status, started) = tokio::task::spawn_blocking(move || {
                let current_generation =
                    store::watch_web_session_start_generation_from(&sessions_dir, &session_id)?;
                let session = store::load_session_from(&sessions_dir, &session_id)?;
                let session = session.ok_or_else(|| {
                    anyhow::anyhow!("session {session_id} disappeared while resuming")
                })?;
                Ok::<_, anyhow::Error>((
                    current_generation,
                    session.status,
                    current_generation > start_generation
                        || !is_awaiting_session_start(session.status),
                ))
            })
            .await??;
            if started {
                return Ok((current_generation, status));
            }

            match session_store_events.recv().await {
                Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => {
                    anyhow::bail!("session store watcher stopped before session startup completed");
                }
            }
        }
    })
    .await
    .map_err(|_| anyhow::anyhow!("session startup did not complete within 20 seconds"))?
}

type ResumeFuture = Pin<Box<dyn Future<Output = Result<Option<String>>> + Send>>;
type SendFuture = Pin<Box<dyn Future<Output = Result<()>> + Send>>;

async fn continue_until_done_with(
    session: &Session,
    message: &str,
    message_id: String,
    resume: impl FnOnce(Session) -> ResumeFuture,
    send: impl FnOnce(Session, String, String) -> SendFuture,
) -> Result<DateTime<Utc>> {
    let mut session = session.clone();
    if matches!(
        session.status,
        SessionStatus::Ended | SessionStatus::Paused | SessionStatus::Stopped
    ) && let Some(pane_id) = resume(session.clone()).await?
        && let Some(tmux_info) = session.tmux_info.as_mut()
    {
        tmux_info.pane_id = pane_id;
    }
    send(session, message.to_owned(), message_id).await?;
    Ok(Utc::now())
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use chrono::{TimeZone, Utc};
    use serde_json::json;

    use super::{continue_until_done_if_unsent, continue_until_done_with};
    use crate::commands::agent::types::{Engine, Session, SessionStatus, TmuxInfo};

    fn session(session_id: &str) -> Session {
        Session {
            launch_id: None,
            session_id: session_id.to_owned(),
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: BTreeSet::new(),
            web_uis: Vec::new(),
            pending_human_review_ids: BTreeSet::new(),
            cwd: PathBuf::from("."),
            transcript_path: None,
            tty: None,
            tmux_info: Some(TmuxInfo {
                session_name: "fixture".to_owned(),
                window_name: "fixture".to_owned(),
                window_index: 0,
                pane_id: "%4".to_owned(),
                socket_path: None,
            }),
            status: SessionStatus::WaitingInput,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
            pending_permission_request_ids: BTreeMap::new(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            engine: Engine::Claude,
            model: None,
            effort: None,
        }
    }

    #[tokio::test]
    async fn until_done_continuation_resumes_an_ended_session_before_sending() {
        let mut session = session("fixture-session");
        session.status = SessionStatus::Ended;
        let calls = Arc::new(Mutex::new(Vec::new()));
        let resume_calls = Arc::clone(&calls);
        let send_calls = Arc::clone(&calls);

        continue_until_done_with(
            &session,
            "Continue with the sample task.",
            "00000000-0000-4000-8000-000000000001".to_owned(),
            move |session| {
                Box::pin(async move {
                    resume_calls.lock().unwrap().push(json!({
                        "kind": "resume",
                        "sessionId": session.session_id,
                        "status": "ended"
                    }));
                    resume_calls.lock().unwrap().push(json!({
                        "kind": "ready"
                    }));
                    Ok(Some("%9".to_owned()))
                })
            },
            move |session, message, message_id| {
                Box::pin(async move {
                    send_calls.lock().unwrap().push(json!({
                        "kind": "message",
                        "sessionId": session.session_id,
                        "paneId": session.tmux_info.map(|tmux_info| tmux_info.pane_id),
                        "messageId": message_id,
                        "content": message
                    }));
                    Ok(())
                })
            },
        )
        .await
        .expect("continuation should resume and send");

        assert_eq!(
            *calls.lock().unwrap(),
            vec![
                json!({
                    "kind": "resume",
                    "sessionId": "fixture-session",
                    "status": "ended"
                }),
                json!({
                    "kind": "ready"
                }),
                json!({
                    "kind": "message",
                    "sessionId": "fixture-session",
                    "paneId": "%9",
                    "messageId": "00000000-0000-4000-8000-000000000001",
                    "content": "Continue with the sample task."
                }),
            ],
        );
    }

    #[tokio::test]
    async fn sent_until_done_continuation_skips_resume_and_send() {
        let mut session = session("fixture-session");
        session.status = SessionStatus::Ended;
        let calls = Arc::new(Mutex::new(Vec::new()));
        let resume_calls = Arc::clone(&calls);
        let send_calls = Arc::clone(&calls);
        let sent_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();

        let actual = continue_until_done_if_unsent(Some(sent_at), || async move {
            continue_until_done_with(
                &session,
                "Continue with the sample task.",
                "00000000-0000-4000-8000-000000000001".to_owned(),
                move |_| {
                    Box::pin(async move {
                        resume_calls.lock().unwrap().push("resume");
                        Ok(None)
                    })
                },
                move |_, _, _| {
                    Box::pin(async move {
                        send_calls.lock().unwrap().push("send");
                        Ok(())
                    })
                },
            )
            .await
        })
        .await
        .expect("already sent continuation should return its original timestamp");

        assert_eq!(
            (actual, calls.lock().unwrap().clone()),
            (sent_at, Vec::new())
        );
    }
}
