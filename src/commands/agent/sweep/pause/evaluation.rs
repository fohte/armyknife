//! Evaluates one session for auto-pause: requests its shutdown when it is due,
//! and tells what it waits for otherwise.

use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, TimeDelta, Utc};

use super::super::{SessionProbe, paused_process, pending_tasks};
use super::{ShutdownOutcome, SweepReport, confirm_paused, signal_session};
use crate::commands::agent::auto_pause::{self, PauseDecision};
use crate::commands::agent::graceful_quit::GracefulQuitRequester;
use crate::commands::agent::signal::SignalSender;
use crate::commands::agent::store;
use crate::commands::agent::tmux_sync::TmuxStatusSyncer;
use crate::commands::agent::types::{Session, SessionStatus};
use crate::shared::active_session::effective_updated_at_from_observation;

/// Delay before looking again at something that may clear, or need another
/// try, without any session record changing.
pub(crate) const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

/// Returns `None` when the result is out of range, i.e. never comes due.
pub(crate) fn after(from: DateTime<Utc>, duration: Duration) -> Option<DateTime<Utc>> {
    from.checked_add_signed(TimeDelta::from_std(duration).ok()?)
}

/// What makes a session worth evaluating again while its record stays the same.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Wait {
    /// Wall-clock time, so that time spent asleep counts toward it.
    pub(crate) at: Option<DateTime<Utc>>,
    /// Process whose exit unblocks the session.
    pub(crate) exit: Option<u32>,
}

impl Wait {
    fn until(at: Option<DateTime<Utc>>) -> Self {
        Self { at, exit: None }
    }

    /// For a process asked to shut down. It may ignore the request, so the
    /// request is repeated if it has not exited after a while.
    fn for_shutdown(pid: u32, now: DateTime<Utc>) -> Self {
        Self {
            at: after(now, RETRY_AFTER),
            exit: Some(pid),
        }
    }
}

#[derive(Debug)]
pub(crate) struct Evaluation {
    /// The record as the evaluation left it, including its own writes.
    pub(crate) session: Session,
    pub(crate) wait: Wait,
}

/// What evaluating a session reads and acts through.
pub(crate) struct PauseContext<'a, S, P, T> {
    pub(crate) sessions_dir: &'a Path,
    pub(crate) stopped_timeout: Option<Duration>,
    pub(crate) sender: &'a S,
    pub(crate) probe: &'a P,
    pub(crate) syncer: &'a T,
    pub(crate) dry_run: bool,
}

enum PendingTaskCheck {
    Cleared,
    Pending(Option<u32>),
    SessionChanged,
    Unresolved,
}

fn clear_stale_pending_tasks<P: SessionProbe>(
    sessions_dir: &Path,
    session: &mut Session,
    probe: &P,
    dry_run: bool,
) -> Result<PendingTaskCheck> {
    let pid = match probe.resolve_pid(session) {
        Ok(pid) => pid,
        Err(error) => {
            tracing::warn!(
                event = "agent.sweep.pane_query_failed",
                session = %session.session_id,
                error = %error,
            );
            return Ok(PendingTaskCheck::Unresolved);
        }
    };
    let process = pid.map_or(pending_tasks::PendingTaskProcess::Missing, |pid| {
        pending_tasks::PendingTaskProcess::Running(probe.process_started_at(pid))
    });
    if matches!(
        pending_tasks::clear_if_stale(sessions_dir, session, process, dry_run)?,
        pending_tasks::ClearPendingTasksOutcome::SessionChanged,
    ) {
        return Ok(PendingTaskCheck::SessionChanged);
    }
    if session.has_pending_bg_tasks() {
        Ok(PendingTaskCheck::Pending(pid))
    } else {
        Ok(PendingTaskCheck::Cleared)
    }
}

/// Pauses one session if it is due, and tells when to look at it again.
/// Returns `None` for a session that is never paused: missing, archived, or
/// ended.
pub(crate) fn evaluate<S, P, T>(
    ctx: &PauseContext<'_, S, P, T>,
    session_id: &str,
    now: DateTime<Utc>,
    report: &mut SweepReport,
) -> Result<Option<Evaluation>>
where
    S: SignalSender + GracefulQuitRequester,
    P: SessionProbe,
    T: TmuxStatusSyncer,
{
    let Some(mut session) = store::load_session_from(ctx.sessions_dir, session_id)? else {
        paused_process::clear_grace_marker_if_not_dry_run(
            ctx.sessions_dir,
            session_id,
            ctx.dry_run,
        )?;
        return Ok(None);
    };
    // Skip ended sessions so the scanned count lines up with `a agent list`.
    // Ended sessions are retained on disk only so that `claude -c` can
    // restore their label / ancestor chain -- they never need pausing.
    if session.archived_at.is_some() || session.status == SessionStatus::Ended {
        paused_process::clear_grace_marker_if_not_dry_run(
            ctx.sessions_dir,
            session_id,
            ctx.dry_run,
        )?;
        return Ok(None);
    }
    if session.status != SessionStatus::Paused {
        paused_process::clear_grace_marker_if_not_dry_run(
            ctx.sessions_dir,
            session_id,
            ctx.dry_run,
        )?;
    }
    report.scanned += 1;

    let wait = evaluate_live(ctx, &mut session, now, report)?;
    // Only an idle session has anything to do without a change to its record.
    let idle = matches!(
        session.status,
        SessionStatus::Stopped | SessionStatus::Paused
    );
    Ok(Some(Evaluation {
        wait: if idle { wait } else { Wait::default() },
        session,
    }))
}

fn evaluate_live<S, P, T>(
    ctx: &PauseContext<'_, S, P, T>,
    session: &mut Session,
    now: DateTime<Utc>,
    report: &mut SweepReport,
) -> Result<Wait>
where
    S: SignalSender + GracefulQuitRequester,
    P: SessionProbe,
    T: TmuxStatusSyncer,
{
    let &PauseContext {
        sessions_dir,
        stopped_timeout,
        sender,
        probe,
        syncer,
        dry_run,
    } = ctx;
    let retry = Wait::until(after(now, RETRY_AFTER));
    // For a blocker that usually lasts, such as a background command or an
    // unsent draft.
    let blocked = Wait::until(after(
        now,
        stopped_timeout.unwrap_or(RETRY_AFTER).max(RETRY_AFTER),
    ));

    if probe.has_pending_bg_run(session) {
        if session.status == SessionStatus::Paused && !dry_run {
            paused_process::clear_paused_reap_marker(sessions_dir, session)?;
        }
        tracing::info!(
            event = "agent.sweep.bg_run_pending",
            session = %session.session_id,
        );
        report.active += 1;
        return Ok(blocked);
    }

    if session.status == SessionStatus::Paused {
        if session.has_pending_bg_tasks() {
            match clear_stale_pending_tasks(sessions_dir, session, probe, dry_run)? {
                PendingTaskCheck::Unresolved => {
                    report.active += 1;
                    return Ok(retry);
                }
                PendingTaskCheck::SessionChanged => return Ok(Wait::default()),
                PendingTaskCheck::Pending(pid) => {
                    if !dry_run {
                        paused_process::clear_paused_reap_marker(sessions_dir, session)?;
                    }
                    report.active += 1;
                    return Ok(Wait {
                        at: retry.at,
                        exit: pid,
                    });
                }
                PendingTaskCheck::Cleared => {}
            }
        }
        return paused_process::reap_paused_session(
            sessions_dir,
            session,
            now,
            sender,
            probe,
            dry_run,
            report,
        );
    }

    let Some(timeout) = stopped_timeout else {
        return Ok(Wait::default());
    };

    // A resumed process may miss `SessionStart`, so a process started
    // after `session.updated_at` cannot own these pending task ids.
    if session.has_pending_bg_tasks() {
        match clear_stale_pending_tasks(sessions_dir, session, probe, dry_run)? {
            PendingTaskCheck::Unresolved => {
                report.active += 1;
                return Ok(retry);
            }
            PendingTaskCheck::SessionChanged => return Ok(Wait::default()),
            PendingTaskCheck::Pending(pid) => {
                report.active += 1;
                return Ok(Wait {
                    at: None,
                    exit: pid,
                });
            }
            PendingTaskCheck::Cleared => {}
        }
    }

    // Use the current time while the composer contains an unsent draft,
    // so sweep cannot terminate a session whose prompt is still being
    // composed.
    // N.B. We intentionally do NOT mutate session.updated_at here --
    // the effective timestamp is only for the timeout decision, not for
    // persisting to disk.
    let draft_observation = probe.observe_draft(session, now);
    let effective = effective_updated_at_from_observation(session, &draft_observation);

    match auto_pause::decide_pause_with_effective(session, now, timeout, effective) {
        PauseDecision::Pause => {}
        PauseDecision::NotYetElapsed => {
            report.waiting += 1;
            return Ok(Wait::until(after(effective, timeout)));
        }
        PauseDecision::NotStopped => {
            report.active += 1;
            return Ok(Wait::default());
        }
        PauseDecision::BgTaskPending => {
            tracing::info!(
                event = "agent.sweep.bg_task_pending",
                session = %session.session_id,
                pending_bg_tasks = session.pending_bg_task_ids.len(),
                pending_agent_tasks = session.pending_agent_task_ids.len(),
            );
            report.active += 1;
            return Ok(Wait::default());
        }
    }

    match probe.resolve_pid_for_pause(session, &draft_observation) {
        Ok(Some(pid)) if probe.has_remote_control(session, pid) => {
            tracing::info!(
                event = "agent.sweep.remote_control_active",
                session = %session.session_id,
                pid = pid,
            );
            report.active += 1;
            return Ok(blocked);
        }
        Ok(Some(pid)) => {
            match probe.has_used_server(sessions_dir, session, pid) {
                Ok(false) => {}
                Ok(true) => {
                    tracing::info!(
                        event = "agent.sweep.server_in_use",
                        session = %session.session_id,
                    );
                    report.active += 1;
                    return Ok(blocked);
                }
                // Stopping a server in use is worse than pausing late.
                Err(error) => {
                    tracing::warn!(
                        event = "agent.sweep.server_check_failed",
                        session = %session.session_id,
                        error = %format!("{error:#}"),
                    );
                    report.active += 1;
                    return Ok(retry);
                }
            }
            // A shutdown request does not guarantee prompt exit (see the `sweep`
            // module docs), so a live pid cannot be confirmed as Paused yet.
            if dry_run {
                tracing::info!(
                    event = "agent.sweep.dry_run_signal",
                    session = %session.session_id,
                    pid = pid,
                );
                eprintln!(
                    "[armyknife] agent sweep (dry-run): would signal {} (pid={pid})",
                    session.session_id,
                );
                report.signaled += 1;
                return Ok(Wait::for_shutdown(pid, now));
            }
            tracing::info!(
                event = "agent.sweep.signaled",
                session = %session.session_id,
                pid = pid,
            );
            match signal_session(sessions_dir, session, pid, probe, sender)? {
                ShutdownOutcome::Exited => {}
                ShutdownOutcome::StillRunning => {
                    report.signaled += 1;
                    return Ok(Wait::for_shutdown(pid, now));
                }
                ShutdownOutcome::SessionChanged => return Ok(Wait::default()),
            }
        }
        // No live claude process found -- the process has actually exited
        // (from an earlier sweep's SIGTERM, or on its own). Confirm the pause
        // now.
        Ok(None) => {
            if dry_run {
                tracing::info!(
                    event = "agent.sweep.dry_run_pause",
                    session = %session.session_id,
                );
                eprintln!(
                    "[armyknife] agent sweep (dry-run): would confirm {} as paused",
                    session.session_id,
                );
                report.paused += 1;
                return Ok(Wait::default());
            }
        }
        Err(error) => {
            tracing::warn!(
                event = "agent.sweep.pane_query_failed",
                session = %session.session_id,
                error = %error,
            );
            report.active += 1;
            return Ok(retry);
        }
    }

    tracing::info!(
        event = "agent.sweep.paused",
        session = %session.session_id,
    );
    if !confirm_paused(sessions_dir, session, syncer)? {
        return Ok(Wait::default());
    }
    report.paused += 1;
    // A resumed process that misses `SessionStart` leaves the record `Paused`.
    Ok(Wait::until(after(session.updated_at, timeout)))
}
