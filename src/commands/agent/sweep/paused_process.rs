use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, TimeDelta, Utc};

use super::session_probe::SessionProbe;
use super::{Session, SessionStatus, SweepReport};
use crate::commands::agent::signal::SignalSender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PausedReapPreparation {
    Armed,
    Ready,
    SessionChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PausedProcessSignalOutcome {
    Signaled,
    ProcessChanged,
    SessionChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PausedProcessStart {
    BeforePause,
    AfterPause,
    Ambiguous,
    Unknown,
}

pub(super) fn classify_paused_process_start(
    started_at: Option<DateTime<Utc>>,
    paused_at: DateTime<Utc>,
    resolution: TimeDelta,
) -> PausedProcessStart {
    let Some(started_at) = started_at else {
        return PausedProcessStart::Unknown;
    };
    if started_at > paused_at {
        return PausedProcessStart::AfterPause;
    }
    let Some(definitely_before) = paused_at.checked_sub_signed(resolution) else {
        return PausedProcessStart::Ambiguous;
    };
    if started_at >= definitely_before {
        PausedProcessStart::Ambiguous
    } else {
        PausedProcessStart::BeforePause
    }
}

/// Gives a resume hook one sweep interval to move a live process out of Paused.
fn prepare_paused_reap(sessions_dir: &Path, session: &Session) -> Result<PausedReapPreparation> {
    let mut preparation = PausedReapPreparation::SessionChanged;
    super::super::store::update_session_in(sessions_dir, &session.session_id, |current| {
        if current.status != SessionStatus::Paused || current.updated_at != session.updated_at {
            return false;
        }
        if current.sweep_signaled {
            preparation = PausedReapPreparation::Ready;
            return false;
        }
        current.sweep_signaled = true;
        preparation = PausedReapPreparation::Armed;
        true
    })?;
    Ok(preparation)
}

fn clear_paused_reap_marker(sessions_dir: &Path, session: &Session) -> Result<()> {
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

fn count_active_once(report: &mut SweepReport, active_reported: &mut bool) {
    if !*active_reported {
        report.active += 1;
        *active_reported = true;
    }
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
    if current.status != SessionStatus::Paused
        || current.updated_at != session.updated_at
        || !current.sweep_signaled
    {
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
    timeout: Duration,
    sender: &S,
    probe: &P,
    dry_run: bool,
    report: &mut SweepReport,
) -> Result<()> {
    if !super::auto_pause::has_timeout_elapsed(session.updated_at, now, timeout) {
        tracing::info!(
            event = "agent.sweep.paused_session_within_idle_timeout",
            session = %session.session_id,
        );
        report.active += 1;
        return Ok(());
    }

    match probe.resolve_pids_for_paused(session) {
        Ok(None) => {
            tracing::warn!(
                event = "agent.sweep.process_unresolved",
                session = %session.session_id,
            );
            report.active += 1;
        }
        Ok(Some(pids)) if pids.is_empty() => {
            if !dry_run {
                clear_paused_reap_marker(sessions_dir, session)?;
            }
        }
        Ok(Some(pids)) => {
            let mut active_reported = false;
            if probe.observe_draft(session, now).observed_at.is_some() {
                count_active_once(report, &mut active_reported);
                return Ok(());
            }

            let mut eligible_pids = Vec::new();
            let mut protected_process = false;
            let process_start_time_resolution = probe.process_start_time_resolution();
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
                match classify_paused_process_start(
                    Some(start_info.started_at),
                    session.updated_at,
                    process_start_time_resolution,
                ) {
                    PausedProcessStart::BeforePause => {
                        if probe.has_remote_control(session, pid) {
                            tracing::info!(
                                event = "agent.sweep.remote_control_active",
                                session = %session.session_id,
                                pid,
                            );
                            protected_process = true;
                        } else {
                            eligible_pids.push((pid, start_info.token));
                        }
                    }
                    PausedProcessStart::AfterPause => {
                        let process_idle_timeout_elapsed = start_info
                            .started_at
                            .checked_add_signed(process_start_time_resolution)
                            .is_some_and(|latest_started_at| {
                                super::auto_pause::has_timeout_elapsed(
                                    latest_started_at,
                                    now,
                                    timeout,
                                )
                            });
                        if process_idle_timeout_elapsed {
                            if probe.has_remote_control(session, pid) {
                                tracing::info!(
                                    event = "agent.sweep.remote_control_active",
                                    session = %session.session_id,
                                    pid,
                                );
                                protected_process = true;
                            } else {
                                eligible_pids.push((pid, start_info.token));
                            }
                        } else {
                            tracing::info!(
                                event = "agent.sweep.paused_process_started_after_pause",
                                session = %session.session_id,
                                pid,
                            );
                            protected_process = true;
                        }
                    }
                    PausedProcessStart::Ambiguous => {
                        tracing::info!(
                            event = "agent.sweep.paused_process_start_time_ambiguous",
                            session = %session.session_id,
                            pid,
                        );
                        protected_process = true;
                    }
                    PausedProcessStart::Unknown => {
                        tracing::info!(
                            event = "agent.sweep.paused_process_start_time_unavailable",
                            session = %session.session_id,
                            pid,
                        );
                        protected_process = true;
                    }
                }
            }
            if protected_process {
                count_active_once(report, &mut active_reported);
            }
            if eligible_pids.is_empty() {
                return Ok(());
            }

            if dry_run {
                if !session.sweep_signaled {
                    tracing::info!(
                        event = "agent.sweep.dry_run_paused_process_wait_for_hook",
                        session = %session.session_id,
                    );
                    count_active_once(report, &mut active_reported);
                } else {
                    for (pid, _) in &eligible_pids {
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
                }
            } else {
                match prepare_paused_reap(sessions_dir, session)? {
                    PausedReapPreparation::Armed => {
                        tracing::info!(
                            event = "agent.sweep.paused_process_waiting_for_hook",
                            session = %session.session_id,
                        );
                        count_active_once(report, &mut active_reported);
                    }
                    PausedReapPreparation::Ready => {
                        let mut signaled = false;
                        for (pid, start_token) in eligible_pids {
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
                                    signaled = true;
                                }
                                PausedProcessSignalOutcome::ProcessChanged => {
                                    count_active_once(report, &mut active_reported);
                                }
                                PausedProcessSignalOutcome::SessionChanged => break,
                            }
                        }
                        if signaled {
                            report.signaled += 1;
                        }
                    }
                    PausedReapPreparation::SessionChanged => {}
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
        }
    }

    Ok(())
}
