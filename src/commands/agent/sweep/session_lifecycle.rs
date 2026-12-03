use std::path::Path;

use anyhow::Result;
use chrono::Utc;

use super::session_probe::SessionProbe;
use super::{Session, SessionStatus};
use crate::commands::agent::graceful_quit::GracefulQuitRequester;
use crate::commands::agent::signal::SignalSender;
use crate::commands::agent::store;
use crate::commands::agent::tmux_sync::TmuxStatusSyncer;
use crate::commands::agent::types::Engine;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ShutdownOutcome {
    Exited,
    StillRunning,
    SessionChanged,
}

/// Requests shutdown without changing the session status. Stopped sessions
/// are marked `sweep_signaled`; Paused sessions keep their existing flag.
/// A request is not proof the process has exited, so a Stopped session stays
/// that way until a later sweep observes no live pid.
///
/// Codex first receives Ctrl+D through tmux when its pid is still a descendant
/// of the recorded pane, so its normal exit path restores terminal modes. If it
/// remains alive after a short grace period, or the pid belongs elsewhere,
/// SIGTERM guarantees the pause can still make progress. Claude Code continues
/// to receive SIGTERM immediately.
///
/// `sweep_signaled` lets the `SessionEnd` hook recognize a process that exits
/// in response to this request instead of misreading it as a manual session end.
pub(super) fn signal_session<S: SignalSender + GracefulQuitRequester, P: SessionProbe>(
    sessions_dir: &Path,
    session: &mut Session,
    pid: u32,
    probe: &P,
    sender: &S,
) -> Result<ShutdownOutcome> {
    let first_request = !session.sweep_signaled;
    let expected_status = session.status;
    let expected_updated_at = session.updated_at;
    let expected_sweep_signaled = session.sweep_signaled;
    let mut signaled_session = None;
    store::update_session_in(sessions_dir, &session.session_id, |current| {
        if current.status != expected_status
            || current.updated_at != expected_updated_at
            || current.sweep_signaled != expected_sweep_signaled
        {
            return false;
        }
        if current.status == SessionStatus::Stopped {
            current.sweep_signaled = true;
        }
        signaled_session = Some(current.clone());
        true
    })?;
    let Some(signaled_session) = signaled_session else {
        return Ok(ShutdownOutcome::SessionChanged);
    };
    *session = signaled_session;

    if session.engine == Engine::Codex
        && first_request
        && probe.pid_is_in_session_pane(session, pid)
        && let Some(tmux_info) = session.tmux_info.as_ref()
    {
        let pane_id = &tmux_info.pane_id;
        match sender.request_and_wait(tmux_info.socket_path.as_deref(), pane_id, pid) {
            Ok(true) => return Ok(ShutdownOutcome::Exited),
            Ok(false) => {
                tracing::info!(
                    event = "agent.sweep.ctrl_d_timeout",
                    session = %session.session_id,
                    pane_id,
                    pid,
                );
            }
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.ctrl_d_failed",
                    session = %session.session_id,
                    pane_id,
                    error = %error,
                );
            }
        }
    }

    if let Err(error) = sender.send(pid, libc::SIGTERM)
        && error.raw_os_error() != Some(libc::ESRCH)
    {
        tracing::warn!(
            event = "agent.sweep.sigterm_failed",
            session = %session.session_id,
            pid,
            error = %error,
        );
    }

    Ok(ShutdownOutcome::StillRunning)
}

/// Marks a Stopped session Paused after its process can no longer be resolved.
pub(super) fn confirm_paused<T: TmuxStatusSyncer>(
    sessions_dir: &Path,
    session: Session,
    syncer: &T,
) -> Result<bool> {
    let expected_updated_at = session.updated_at;
    let mut paused_session = None;
    store::update_session_in(sessions_dir, &session.session_id, |current| {
        if current.status != SessionStatus::Stopped || current.updated_at != expected_updated_at {
            return false;
        }
        current.status = SessionStatus::Paused;
        current.sweep_signaled = false;
        current.updated_at = Utc::now();
        paused_session = Some(current.clone());
        true
    })?;
    let Some(session) = paused_session else {
        return Ok(false);
    };

    syncer.sync(
        session.tmux_info.as_ref().map(|info| info.pane_id.as_str()),
        Some(session.status),
        Some(&session),
        None,
        sessions_dir,
    );

    Ok(true)
}
