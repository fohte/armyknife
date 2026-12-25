//! Messages kept until the session is idle: saving, delivering, and cancelling them. Also
//! "Send now", which covers the messages already handed to the agent too.

use std::path::PathBuf;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::sync::OwnedMutexGuard;

use super::super::super::store::{self, WatchWebPromptHold, WatchWebQueuedPrompt, held_prompts};
use super::super::super::types::{Engine, Session, SessionStatus};
use super::super::attachments;
use super::super::messages::{self as conversation, queued_prompt, queued_prompt_delivery};
use super::interrupt::{Interruption, interrupt_running_turn};
use super::messages::{self, lock_session_action};
use super::{
    ActionRuntime, ActionState, ApiError, PendingSessionResumes, Success, codex_rush,
    delivery_record, load_session, queued_prompts, resolve_sessions_dir, restart_when_idle,
    run_blocking,
};

/// Saves a message for later and starts idle processing, since an already idle session may emit
/// no further event.
pub(super) async fn hold(
    state: &ActionState,
    sessions_dir: PathBuf,
    session_id: String,
    message_id: String,
    content: String,
    attachments: Vec<attachments::Attachment>,
) -> Result<(), ApiError> {
    let attachment_dir = state.attachment_dir.clone();
    let insert_dir = sessions_dir.clone();
    let insert_session_id = session_id.clone();
    run_blocking(move || {
        let saved = attachments::save(attachments, attachment_dir)?;
        held_prompts::insert(
            &insert_dir,
            &insert_session_id,
            &message_id,
            &content,
            &attachments::queued_attachments(&saved),
            Utc::now(),
        )
        .inspect_err(|_| {
            let paths = saved
                .iter()
                .map(|saved| saved.path.clone())
                .collect::<Vec<_>>();
            attachments::remove(&paths);
        })
    })
    .await?;
    process_if_idle(state, sessions_dir, session_id);
    Ok(())
}

fn process_if_idle(state: &ActionState, sessions_dir: PathBuf, session_id: String) {
    tokio::spawn(restart_when_idle::process_pending(
        sessions_dir,
        state.runtime.clone(),
        state.resume_pending.clone(),
        state.session_action_locks.clone(),
        state.restart_retries.clone(),
        state.restart_shutdown.clone(),
        session_id,
    ));
}

/// Delivers a held message. Returns false when it was no longer held.
///
/// Runs on its own task so that a dropped request cannot abandon the delivery halfway.
pub(super) async fn deliver(
    sessions_dir: PathBuf,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session: Session,
    prompt: WatchWebQueuedPrompt,
    session_action_guard: OwnedMutexGuard<()>,
) -> Result<bool, ApiError> {
    tokio::spawn(async move {
        let _session_action_guard = session_action_guard;
        let session_id = session.session_id.clone();
        let _delivery_lock = run_blocking({
            let sessions_dir = sessions_dir.clone();
            let session_id = session_id.clone();
            move || held_prompts::lock_delivery(&sessions_dir, &session_id)
        })
        .await?;
        let sent_at = Utc::now();
        let claimed = run_blocking({
            let sessions_dir = sessions_dir.clone();
            let session_id = session_id.clone();
            let id = prompt.id;
            move || held_prompts::claim(&sessions_dir, &session_id, id, sent_at)
        })
        .await?;
        if !claimed {
            return Ok(false);
        }
        // From here on every path must take the row out of `delivering`.
        match send(&sessions_dir, runtime, resume_pending, &session, &prompt).await {
            Ok(receiver_pid) => {
                run_blocking({
                    let sessions_dir = sessions_dir.clone();
                    let session_id = session_id.clone();
                    let id = prompt.id;
                    move || held_prompts::finish(&sessions_dir, &session_id, id, true)
                })
                .await?;
                record_delivery(sessions_dir, &session_id, prompt.id, receiver_pid, sent_at).await;
                Ok(true)
            }
            Err(error) => {
                // `settle` can fail too, and its error would then replace this one.
                tracing::warn!(
                    session_id,
                    error = %error.message,
                    "failed to send a held watch-web message"
                );
                settle(sessions_dir, session, prompt, sent_at).await?;
                Err(error)
            }
        }
    })
    .await
    .map_err(ApiError::internal)?
}

async fn send(
    sessions_dir: &std::path::Path,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session: &Session,
    prompt: &WatchWebQueuedPrompt,
) -> Result<Option<u32>, ApiError> {
    let message_id = prompt
        .message_id
        .clone()
        .ok_or_else(|| ApiError::internal("held message has no ID"))?;
    let attachment_paths = queued_prompts::resend_attachment_paths(prompt)?;
    let (marker, generation) = run_blocking({
        let sessions_dir = sessions_dir.to_path_buf();
        let session_id = session.session_id.clone();
        let engine = session.engine;
        move || {
            let marker = (engine == Engine::Claude)
                .then(|| store::ensure_watch_web_user_marker_from(&sessions_dir, &session_id))
                .transpose()?;
            let generation =
                store::watch_web_session_start_generation_from(&sessions_dir, &session_id)?;
            Ok((marker, generation))
        }
    })
    .await?;
    let content = attachments::append_paths_to_message(prompt.content.clone(), &attachment_paths);
    let content = messages::watch_web_message_content(session, marker.as_deref(), &content);
    let content = queued_prompt::add_id_marker(&content, &message_id);
    let pending_attempt = if session.status == SessionStatus::Paused {
        Some(
            resume_pending
                .mark_pending(session.session_id.clone(), generation)
                .await,
        )
    } else {
        None
    };
    let send_session = session.clone();
    let result = run_blocking(move || {
        codex_rush::send_message(runtime.as_ref(), &send_session, Some(&message_id), &content)
    })
    .await;
    if result.is_err()
        && let Some(attempt_id) = pending_attempt
    {
        resume_pending
            .mark_stuck(&session.session_id, attempt_id)
            .await;
    }
    result
}

/// Decides an unconfirmed delivery from the transcript. The message is never sent again.
async fn settle(
    sessions_dir: PathBuf,
    session: Session,
    prompt: WatchWebQueuedPrompt,
    sent_at: DateTime<Utc>,
) -> Result<(), ApiError> {
    let session_id = session.session_id.clone();
    let id = prompt.id;
    let delivered = run_blocking({
        let sessions_dir = sessions_dir.clone();
        move || {
            let delivered = prompt
                .message_id
                .as_deref()
                .is_some_and(|message_id| transcript_shows(&session, message_id));
            held_prompts::finish(&sessions_dir, &session.session_id, id, delivered)?;
            Ok(delivered)
        }
    })
    .await?;
    if delivered {
        record_delivery(sessions_dir, &session_id, id, None, sent_at).await;
    }
    Ok(())
}

/// Keeps a sent message whose delivery failed after its requester had gone, so that the text is
/// not lost: as undelivered, unless the transcript shows that the agent received it.
pub(super) async fn keep_abandoned(
    sessions_dir: PathBuf,
    session: Session,
    id: i64,
    message_id: String,
    sent_at: DateTime<Utc>,
) -> Result<(), ApiError> {
    let session_id = session.session_id.clone();
    let delivered = run_blocking({
        let sessions_dir = sessions_dir.clone();
        move || {
            let delivered = transcript_shows(&session, &message_id);
            if !delivered {
                held_prompts::mark_undelivered(&sessions_dir, &session.session_id, id)?;
            }
            Ok(delivered)
        }
    })
    .await?;
    if delivered {
        record_delivery(sessions_dir, &session_id, id, None, sent_at).await;
    }
    Ok(())
}

fn transcript_shows(session: &Session, message_id: &str) -> bool {
    queued_prompt_delivery::transcript_has_id_marker(session, message_id).unwrap_or_else(|error| {
        tracing::warn!(
            session_id = %session.session_id,
            error = %format!("{error:#}"),
            "failed to check the transcript for a watch-web message"
        );
        false
    })
}

async fn record_delivery(
    sessions_dir: PathBuf,
    session_id: &str,
    prompt_id: i64,
    receiver_pid: Option<u32>,
    sent_at: DateTime<Utc>,
) {
    delivery_record::record_delivery(
        sessions_dir.clone(),
        session_id,
        prompt_id,
        receiver_pid,
        sent_at,
    )
    .await;
    delivery_record::clear_until_done_wait(sessions_dir, session_id).await;
}

/// Settles the deliveries that a stopped process left unfinished.
pub(super) async fn recover(sessions_dir: PathBuf, session: Session) -> Result<(), ApiError> {
    let (_delivery_lock, abandoned) = run_blocking({
        let sessions_dir = sessions_dir.clone();
        let session_id = session.session_id.clone();
        move || {
            let lock = held_prompts::lock_delivery(&sessions_dir, &session_id)?;
            let mut prompts = store::watch_web_queued_prompts_from(&sessions_dir, &session_id)?;
            prompts.retain(|prompt| prompt.hold == Some(WatchWebPromptHold::Delivering));
            Ok((lock, prompts))
        }
    })
    .await?;
    for prompt in abandoned {
        let sent_at = prompt.sent_at;
        settle(sessions_dir.clone(), session.clone(), prompt, sent_at).await?;
    }
    Ok(())
}

pub(super) async fn send_now(
    State(state): State<ActionState>,
    RoutePath((id, message_id)): RoutePath<(String, String)>,
) -> Result<Json<Success>, ApiError> {
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let (_, prompt) = load_for_send_now(&state, &sessions_dir, &id, &message_id).await?;
    if prompt.hold == Some(WatchWebPromptHold::Held) {
        let guard = lock_session_action(&state.session_action_locks, &id).await;
        let (session, prompt) = load_for_send_now(&state, &sessions_dir, &id, &message_id).await?;
        match prompt.hold {
            Some(WatchWebPromptHold::Held) => {
                let delivered = deliver(
                    sessions_dir,
                    state.runtime,
                    state.resume_pending,
                    session,
                    prompt,
                    guard,
                )
                .await?;
                if !delivered {
                    return Err(not_held());
                }
            }
            // Handed over while this request waited for the lock. The running turn may be the
            // one that has just started on it, so it is left running.
            None | Some(WatchWebPromptHold::Delivering) => {}
            Some(WatchWebPromptHold::Undelivered | WatchWebPromptHold::Cancelled) => {
                return Err(not_held());
            }
        }
        return Ok(Json(Success::new()));
    }
    // Outside the session action lock, which a Codex sender holds until its message is read.
    interrupt_for_queued(&state, sessions_dir, id, message_id, &prompt).await?;
    Ok(Json(Success::new()))
}

async fn load_for_send_now(
    state: &ActionState,
    sessions_dir: &std::path::Path,
    id: &str,
    message_id: &str,
) -> Result<(Session, WatchWebQueuedPrompt), ApiError> {
    let session = load_session(state.clone(), id.to_owned()).await?;
    if session.status == SessionStatus::Ended {
        return Err(ApiError::conflict("session has ended"));
    }
    if session.sweep_signaled {
        return Err(ApiError::conflict("session is being stopped"));
    }
    let prompt = find(
        sessions_dir.to_path_buf(),
        session.session_id.clone(),
        message_id.to_owned(),
    )
    .await?;
    Ok((session, prompt))
}

/// Stops the running turn, so that a message already handed to the agent is read at once. Stops
/// nothing for a message that was read.
async fn interrupt_for_queued(
    state: &ActionState,
    sessions_dir: PathBuf,
    id: String,
    message_id: String,
    prompt: &WatchWebQueuedPrompt,
) -> Result<(), ApiError> {
    if prompt.action_event_kind.is_some()
        || matches!(
            prompt.hold,
            Some(WatchWebPromptHold::Undelivered | WatchWebPromptHold::Cancelled)
        )
    {
        return Err(not_held());
    }
    let deliveries = state.runtime.codex_deliveries();
    // A sender may finish between the reading of the conversation and the check for it, so a
    // missing sender is confirmed by reading again.
    for _ in 0..2 {
        let loaders = state.message_loaders.clone();
        let queued = run_blocking({
            let sessions_dir = sessions_dir.clone();
            let id = id.clone();
            move || {
                conversation::handed_over_queued_messages(
                    &id,
                    |id| store::load_session_from(&sessions_dir, id),
                    |id| store::watch_web_user_marker_from(&sessions_dir, id),
                    &loaders,
                )
            }
        })
        .await?;
        match queued
            .iter()
            .find(|(queued_id, _)| *queued_id == message_id)
        {
            None => return Ok(()),
            Some((_, true)) => return Err(not_held()),
            Some((_, false)) => {}
        }
        // Reading the conversation takes a while, so the status is read after it.
        let session = load_session(state.clone(), id.clone()).await?;
        if session.status == SessionStatus::WaitingInput {
            return Err(ApiError::conflict("session is waiting for an answer"));
        }
        let rushed = if session.engine == Engine::Codex && session.status == SessionStatus::Running
        {
            // The interrupt drops every unread message, so each of them needs a sender.
            let waiting = queued
                .iter()
                .filter(|(_, undelivered)| !undelivered)
                .map(|(queued_id, _)| queued_id.as_str())
                .collect::<Vec<_>>();
            let Some(rushed) = deliveries.rush(&session.session_id, &waiting) else {
                continue;
            };
            Some(rushed)
        } else {
            None
        };
        let interruption = interrupt_running_turn(state, &session).await;
        if !matches!(interruption, Ok(Interruption::Stopped))
            && let Some(rushed) = rushed
        {
            deliveries.unrush(&rushed);
        }
        return interruption.map(|_| ());
    }
    Err(ApiError::conflict(
        "cannot send now because watch-web restarted; the agent will still read the message",
    ))
}

/// Takes back a message the agent has not read. Repeating the request returns the same message.
///
/// Does not wait for the session action lock, which a Codex delivery keeps until the message is
/// read.
pub(super) async fn cancel(
    State(state): State<ActionState>,
    RoutePath((id, message_id)): RoutePath<(String, String)>,
) -> Result<Json<CancelSuccess>, ApiError> {
    let session = load_session(state.clone(), id).await?;
    let sessions_dir =
        resolve_sessions_dir(state.sessions_dir.clone()).map_err(ApiError::internal)?;
    let session_id = session.session_id;
    let prompt = find(sessions_dir.clone(), session_id.clone(), message_id.clone()).await?;
    let cancellable = match prompt.hold {
        Some(WatchWebPromptHold::Held | WatchWebPromptHold::Cancelled) => true,
        // Only Claude Code can drop a message it has queued, through its prompt hook.
        None if session.engine == Engine::Claude && prompt.action_event_kind.is_none() => {
            is_queued(&state, sessions_dir.clone(), session_id.clone(), &message_id).await?
                // A concurrent cancel also takes the message off the screen.
                || find(sessions_dir.clone(), session_id.clone(), message_id)
                    .await?
                    .hold
                    == Some(WatchWebPromptHold::Cancelled)
        }
        _ => false,
    };
    if !cancellable {
        return Err(not_held());
    }
    // Read before cancelling, so that an unreadable file leaves the message as it was.
    let stored = prompt.attachments.clone();
    let attachments = tokio::task::spawn_blocking(move || attachments::restore(&stored))
        .await
        .map_err(ApiError::internal)?
        .map_err(|error| {
            ApiError::conflict(format!(
                "cannot cancel because an attachment is unavailable: {error:#}"
            ))
        })?;
    if prompt.hold != Some(WatchWebPromptHold::Cancelled) {
        let prompt_id = prompt.id;
        let handed_over = prompt.hold.is_none();
        let cancelled = run_blocking({
            let sessions_dir = sessions_dir.clone();
            let session_id = session_id.clone();
            move || {
                if handed_over {
                    held_prompts::cancel_handed_over(&sessions_dir, &session_id, prompt_id)
                } else {
                    held_prompts::cancel(&sessions_dir, &session_id, prompt_id)
                }
            }
        })
        .await?;
        if !cancelled {
            return Err(not_held());
        }
        // A cancelled delivery starts no turn, so an idle session may emit no further event.
        process_if_idle(&state, sessions_dir, session_id);
    }
    Ok(Json(CancelSuccess {
        ok: true,
        content: prompt.content,
        attachments,
    }))
}

/// Whether the conversation still shows the message as queued. The transcript can show that the
/// agent read it even when the hook failed to record that.
async fn is_queued(
    state: &ActionState,
    sessions_dir: PathBuf,
    session_id: String,
    message_id: &str,
) -> Result<bool, ApiError> {
    let message_loaders = state.message_loaders.clone();
    let queued = run_blocking(move || {
        conversation::handed_over_queued_messages(
            &session_id,
            |id| store::load_session_from(&sessions_dir, id),
            |id| store::watch_web_user_marker_from(&sessions_dir, id),
            &message_loaders,
        )
    })
    .await?;
    Ok(queued
        .iter()
        .any(|(queued_id, undelivered)| queued_id == message_id && !undelivered))
}

async fn find(
    sessions_dir: PathBuf,
    session_id: String,
    message_id: String,
) -> Result<WatchWebQueuedPrompt, ApiError> {
    run_blocking(move || held_prompts::find(&sessions_dir, &session_id, &message_id))
        .await?
        .ok_or_else(|| ApiError::not_found_with("queued prompt not found"))
}

fn not_held() -> ApiError {
    ApiError::conflict("queued prompt is not held")
}

#[derive(Serialize)]
pub(super) struct CancelSuccess {
    ok: bool,
    content: String,
    attachments: Vec<attachments::Request>,
}
