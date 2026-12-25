use std::sync::Arc;
use std::time::Duration;

use tokio::time::{Instant, sleep, sleep_until};

use super::super::interrupted::{TurnEndWatch, is_waiting_after_user_interrupt};
use super::support::{require_tmux, run_blocking, send_claude_escape};
use super::{ActionRuntime, ActionState, ApiError};
use crate::commands::agent::claude_registry::TurnStatus;
use crate::commands::agent::types::{Engine, Session, SessionStatus};

// Two Escapes less than this apart open Claude Code's Rewind menu while it is idle.
const ESCAPE_INTERVAL: Duration = Duration::from_secs(1);
const POLL_INTERVAL: Duration = Duration::from_millis(100);
// With vim in INSERT mode and slash command suggestions open, the third one stops the turn.
const MAX_ESCAPES: usize = 3;

const STILL_RUNNING: &str =
    "Claude Code is still running after the interrupt. Try again, or open it in the terminal.";
const UNCONFIRMED: &str =
    "Could not confirm that Claude Code stopped. Open it in the terminal to check.";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Interruption {
    Stopped,
    /// No turn was running, so nothing was sent.
    NotRunning,
}

pub(super) async fn interrupt_running_turn(
    state: &ActionState,
    session: &Session,
) -> Result<Interruption, ApiError> {
    if session.status != SessionStatus::Running {
        return Ok(Interruption::NotRunning);
    }
    let _guard = state
        .interrupt_locks
        .try_acquire(&session.session_id)
        .await
        .ok_or_else(|| ApiError::conflict("interrupt is already in progress"))?;

    let runtime = state.runtime.clone();
    match session.engine {
        Engine::Codex => {
            let thread_id = session.session_id.clone();
            run_blocking(move || runtime.interrupt_codex(&thread_id)).await?;
            Ok(Interruption::Stopped)
        }
        Engine::Claude => interrupt_claude_turn(runtime, session).await,
    }
}

/// In vim INSERT mode the first Escape only leaves the mode, so Escape is
/// repeated, but only while nothing shows that the turn ended.
async fn interrupt_claude_turn(
    runtime: Arc<dyn ActionRuntime>,
    session: &Session,
) -> Result<Interruption, ApiError> {
    let tmux_info = require_tmux(session)?;
    let turn = match turn_status(&runtime, &session.session_id).await? {
        Some(turn @ TurnStatus::Busy { .. }) => turn,
        Some(TurnStatus::Idle | TurnStatus::Other) => return Ok(Interruption::NotRunning),
        None => {
            send_claude_escape(runtime, tmux_info).await?;
            return Err(fail_after_escape(Instant::now(), UNCONFIRMED).await);
        }
    };
    let watched = session.clone();
    let (already_interrupted, watch) = run_blocking(move || {
        let watch = TurnEndWatch::start(&watched);
        Ok((is_waiting_after_user_interrupt(&watched), watch))
    })
    .await?;
    if already_interrupted {
        return Ok(Interruption::NotRunning);
    }

    for _ in 0..MAX_ESCAPES {
        send_claude_escape(runtime.clone(), tmux_info).await?;
        let sent_at = Instant::now();
        while sent_at.elapsed() < ESCAPE_INTERVAL {
            // This polls Claude Code's registry entry and transcript; a file watcher can detect
            // their updates.
            // ast-grep-ignore: no-polling-timer
            sleep(POLL_INTERVAL).await;
            if let Some(watch) = watch.clone()
                && run_blocking(move || Ok(watch.turn_ended())).await?
            {
                return Ok(Interruption::Stopped);
            }
            match turn_status(&runtime, &session.session_id).await? {
                Some(current) if current == turn => {}
                Some(TurnStatus::Idle | TurnStatus::Busy { .. }) => {
                    return Ok(Interruption::Stopped);
                }
                Some(TurnStatus::Other) => {
                    return Err(fail_after_escape(sent_at, STILL_RUNNING).await);
                }
                None => return Err(fail_after_escape(sent_at, UNCONFIRMED).await),
            }
        }
    }
    // While a subagent runs, the registry stays the same even after the turn ends.
    Err(ApiError::operation(
        if session.pending_agent_task_ids.is_empty() {
            STILL_RUNNING
        } else {
            UNCONFIRMED
        },
    ))
}

/// Holds the interrupt lock until another request can safely send Escape.
async fn fail_after_escape(sent_at: Instant, message: &str) -> ApiError {
    sleep_until(sent_at + ESCAPE_INTERVAL).await;
    ApiError::operation(message)
}

async fn turn_status(
    runtime: &Arc<dyn ActionRuntime>,
    session_id: &str,
) -> Result<Option<TurnStatus>, ApiError> {
    let runtime = runtime.clone();
    let session_id = session_id.to_string();
    run_blocking(move || Ok(runtime.claude_turn_status(&session_id))).await
}
