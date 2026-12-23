use anyhow::Result;
use chrono::{DateTime, Utc};
use std::path::Path;

use super::pause::{RETRY_AFTER, SweepReport, Wait, after};
use super::probe::SessionProbe;
use crate::commands::agent::signal::SignalSender;
use crate::commands::agent::types::{Session, SessionStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PausedProcessSignalOutcome {
    Signaled,
    ProcessChanged,
    SessionChanged,
}

pub(super) fn clear_paused_reap_marker(sessions_dir: &Path, session: &Session) -> Result<()> {
    super::paused_reap_grace::clear(sessions_dir, &session.session_id)?;
    if !session.sweep_signaled {
        return Ok(());
    }
    super::super::store::update_session_in(sessions_dir, &session.session_id, |current| {
        if current.status != SessionStatus::Paused
            || current.updated_at != session.updated_at
            || !current.sweep_signaled
        {
            return false;
        }
        current.sweep_signaled = false;
        true
    })
}

pub(super) fn clear_grace_marker_if_not_dry_run(
    sessions_dir: &Path,
    session_id: &str,
    dry_run: bool,
) -> Result<()> {
    if dry_run {
        return Ok(());
    }
    super::paused_reap_grace::clear(sessions_dir, session_id)
}

fn count_active_once(report: &mut SweepReport, active_reported: &mut bool) {
    if !*active_reported {
        report.active += 1;
        *active_reported = true;
    }
}

fn defer_for_recent_redelivery<P: SessionProbe>(
    sessions_dir: &Path,
    session: &Session,
    probe: &P,
    dry_run: bool,
) -> Result<bool> {
    let should_defer = match probe.has_recent_undelivered_notification(session) {
        Ok(should_defer) => should_defer,
        Err(error) => {
            tracing::warn!(
                event = "agent.sweep.paused_redelivery_scan_failed",
                session = %session.session_id,
                error = %format!("{error:#}"),
            );
            true
        }
    };
    if should_defer {
        tracing::info!(
            event = "agent.sweep.paused_redelivery_pending",
            session = %session.session_id,
            dry_run,
        );
    }
    if should_defer && !dry_run {
        clear_paused_reap_marker(sessions_dir, session)?;
    }
    Ok(should_defer)
}

/// Checks the record under its lock before signaling a previously observed paused process.
fn signal_paused_process<S: SignalSender, P: SessionProbe>(
    sessions_dir: &Path,
    session: &Session,
    pid: u32,
    expected_start_token: &str,
    probe: &P,
    sender: &S,
) -> Result<PausedProcessSignalOutcome> {
    let lock = super::super::store::lock_session_for_update(sessions_dir, &session.session_id)?;
    let Some(current) = lock.load()? else {
        return Ok(PausedProcessSignalOutcome::SessionChanged);
    };
    if current.status != SessionStatus::Paused || current.updated_at != session.updated_at {
        return Ok(PausedProcessSignalOutcome::SessionChanged);
    }

    if !probe.process_start_info_matches(pid, expected_start_token) {
        tracing::warn!(
            event = "agent.sweep.paused_process_identity_recheck_failed",
            session = %session.session_id,
            pid,
        );
        return Ok(PausedProcessSignalOutcome::ProcessChanged);
    }

    if !current.sweep_signaled {
        let mut current = current;
        current.sweep_signaled = true;
        lock.save(&current)?;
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
    Ok(PausedProcessSignalOutcome::Signaled)
}

pub(super) fn reap_paused_session<S: SignalSender, P: SessionProbe>(
    sessions_dir: &Path,
    session: &Session,
    now: DateTime<Utc>,
    sender: &S,
    probe: &P,
    dry_run: bool,
    report: &mut SweepReport,
) -> Result<Wait> {
    let retry = Wait {
        at: after(now, RETRY_AFTER),
        exit: None,
    };
    if session.has_pending_bg_tasks() {
        report.active += 1;
        if !dry_run {
            clear_paused_reap_marker(sessions_dir, session)?;
        }
        return Ok(retry);
    }

    match probe.resolve_pids_for_paused(session) {
        Ok(None) => {
            if defer_for_recent_redelivery(sessions_dir, session, probe, dry_run)? {
                report.active += 1;
                return Ok(retry);
            }
            if !dry_run {
                clear_paused_reap_marker(sessions_dir, session)?;
            }
            tracing::info!(
                event = "agent.sweep.process_unresolved",
                session = %session.session_id,
            );
            report.active += 1;
            return Ok(retry);
        }
        Ok(Some(pids)) if pids.is_empty() => {
            if !dry_run {
                clear_paused_reap_marker(sessions_dir, session)?;
            }
            return Ok(retry);
        }
        Ok(Some(pids)) => {
            if defer_for_recent_redelivery(sessions_dir, session, probe, dry_run)? {
                report.active += 1;
                return Ok(retry);
            }
            let mut active_reported = false;
            if probe.observe_draft(session, now).observed_at.is_some() {
                count_active_once(report, &mut active_reported);
                if !dry_run {
                    clear_paused_reap_marker(sessions_dir, session)?;
                }
                return Ok(retry);
            }

            let mut eligible_pids = Vec::new();
            let mut protected_process = false;
            for pid in pids {
                let Some(start_info) = probe.process_start_info(pid) else {
                    tracing::info!(
                        event = "agent.sweep.paused_process_start_identity_unavailable",
                        session = %session.session_id,
                        pid,
                    );
                    protected_process = true;
                    continue;
                };
                if probe.has_remote_control(session, pid) {
                    tracing::info!(
                        event = "agent.sweep.remote_control_active",
                        session = %session.session_id,
                        pid,
                    );
                    protected_process = true;
                } else {
                    eligible_pids.push((pid, start_info.token, start_info.started_at));
                }
            }
            if protected_process {
                count_active_once(report, &mut active_reported);
                if !dry_run {
                    clear_paused_reap_marker(sessions_dir, session)?;
                }
                return Ok(retry);
            }

            if eligible_pids.is_empty() {
                return Ok(Wait::default());
            }
            let process_start_times = eligible_pids
                .iter()
                .map(|(_, _, started_at)| started_at.to_owned())
                .collect::<Vec<_>>();

            if dry_run {
                match super::paused_reap_grace::inspect_with_process_start_times(
                    sessions_dir,
                    session,
                    now,
                    &process_start_times,
                )? {
                    super::paused_reap_grace::Grace::Armed
                    | super::paused_reap_grace::Grace::Waiting(_) => {
                        tracing::info!(
                            event = "agent.sweep.dry_run_paused_process_wait_for_hook",
                            session = %session.session_id,
                        );
                        count_active_once(report, &mut active_reported);
                        return Ok(retry);
                    }
                    super::paused_reap_grace::Grace::Ready => {
                        for (pid, _, _) in &eligible_pids {
                            tracing::info!(
                                event = "agent.sweep.dry_run_paused_process_signal",
                                session = %session.session_id,
                                pid,
                            );
                            eprintln!(
                                "[armyknife] agent sweep (dry-run): would signal paused {} (pid={pid})",
                                session.session_id,
                            );
                        }
                        report.signaled += 1;
                        return Ok(retry);
                    }
                    super::paused_reap_grace::Grace::SessionChanged => {
                        return Ok(Wait::default());
                    }
                }
            } else {
                match super::paused_reap_grace::prepare_with_process_start_times(
                    sessions_dir,
                    session,
                    now,
                    &process_start_times,
                )? {
                    super::paused_reap_grace::Grace::Armed => {
                        tracing::info!(
                            event = "agent.sweep.paused_process_waiting_for_hook",
                            session = %session.session_id,
                        );
                        count_active_once(report, &mut active_reported);
                        return Ok(retry);
                    }
                    super::paused_reap_grace::Grace::Waiting(deadline) => {
                        count_active_once(report, &mut active_reported);
                        return Ok(Wait {
                            at: Some(deadline),
                            exit: None,
                        });
                    }
                    super::paused_reap_grace::Grace::Ready => {
                        let mut first_signaled_pid = None;
                        let mut session_changed = false;
                        let mut process_changed = false;
                        for (pid, start_token, _) in eligible_pids {
                            match signal_paused_process(
                                sessions_dir,
                                session,
                                pid,
                                &start_token,
                                probe,
                                sender,
                            )? {
                                PausedProcessSignalOutcome::Signaled => {
                                    tracing::info!(
                                        event = "agent.sweep.paused_process_signaled",
                                        session = %session.session_id,
                                        pid,
                                    );
                                    first_signaled_pid.get_or_insert(pid);
                                }
                                PausedProcessSignalOutcome::ProcessChanged => {
                                    count_active_once(report, &mut active_reported);
                                    process_changed = true;
                                }
                                PausedProcessSignalOutcome::SessionChanged => {
                                    session_changed = true;
                                    break;
                                }
                            }
                        }
                        if session_changed {
                            return Ok(Wait::default());
                        }
                        if process_changed {
                            clear_paused_reap_marker(sessions_dir, session)?;
                            return Ok(retry);
                        }
                        if let Some(pid) = first_signaled_pid {
                            super::paused_reap_grace::clear(sessions_dir, &session.session_id)?;
                            report.signaled += 1;
                            return Ok(Wait {
                                at: retry.at,
                                exit: Some(pid),
                            });
                        }
                        return Ok(retry);
                    }
                    super::paused_reap_grace::Grace::SessionChanged => {
                        return Ok(Wait::default());
                    }
                }
            }
        }
        Err(error) => {
            tracing::warn!(
                event = "agent.sweep.process_query_failed",
                session = %session.session_id,
                error = %error,
            );
            report.active += 1;
            return Ok(retry);
        }
    }
}
