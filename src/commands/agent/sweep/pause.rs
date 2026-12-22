//! The auto-pause pass: requests shutdown of idle sessions and confirms them as
//! `Paused` once their agent process is gone.

use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, TimeDelta, Utc};

use super::super::auto_pause::{self, PauseDecision};
use super::super::graceful_quit::GracefulQuitRequester;
use super::super::signal::SignalSender;
use super::super::store;
use super::super::tmux_sync::TmuxStatusSyncer;
use super::super::types::{Engine, Session, SessionStatus};
use super::{SessionProbe, pending_tasks};
use crate::shared::active_session::effective_updated_at_from_observation;

/// Delay before looking again at something that may clear, or need another
/// try, without any session record changing.
pub(super) const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

/// Returns `None` when the result is out of range, i.e. never comes due.
pub(super) fn after(from: DateTime<Utc>, duration: Duration) -> Option<DateTime<Utc>> {
    from.checked_add_signed(TimeDelta::from_std(duration).ok()?)
}

/// What makes a session worth evaluating again while its record stays the same.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Wait {
    /// Wall-clock time, so that it still comes due after the machine slept.
    pub(super) at: Option<DateTime<Utc>>,
    /// Process whose exit unblocks the session.
    pub(super) exit: Option<u32>,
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
pub(super) struct Evaluation {
    /// The record as the evaluation left it, including its own writes.
    pub(super) session: Session,
    pub(super) wait: Wait,
}

/// What evaluating a session reads and acts through.
pub(super) struct PauseContext<'a, S, P, T> {
    pub(super) sessions_dir: &'a Path,
    pub(super) timeout: Duration,
    pub(super) sender: &'a S,
    pub(super) probe: &'a P,
    pub(super) syncer: &'a T,
    pub(super) dry_run: bool,
}

/// Result of the pause pass. Exposed for tests and for the CLI summary.
///
/// These counters explain why each non-ended session was or was not paused.
/// Ended sessions are not counted, matching `a agent list`'s view of the
/// store. Codex failure detections are counted separately.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SweepReport {
    /// Number of non-ended session records scanned.
    pub scanned: usize,
    /// Sessions confirmed as `Paused` (or that would have been, in
    /// --dry-run) this run. This means a prior sweep's SIGTERM (or the
    /// process exiting on its own) has actually taken effect, including a
    /// Codex process that exits within this run's graceful shutdown window.
    pub paused: usize,
    /// Sessions that received a shutdown request this run but still have a
    /// live agent pid. This includes sessions already recorded as `Paused`.
    pub signaled: usize,
    /// Stopped sessions whose timeout has not yet elapsed.
    pub waiting: usize,
    /// Sessions in an active state, with a detached background command
    /// pending, or with a Remote Control connection.
    pub active: usize,
}

#[derive(Debug, PartialEq, Eq)]
enum ShutdownOutcome {
    Exited,
    StillRunning,
    SessionChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PausedProcessStart {
    BeforePause,
    AfterPause,
    Ambiguous,
    Unknown,
}

fn classify_paused_process_start(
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

/// Testable core of `run`. Reads sessions under `sessions_dir`, evaluates
/// `decide_pause`, and pauses sessions whose timeout has elapsed. Ended
/// sessions are ignored entirely so that the counts match `a agent list`.
pub(crate) fn sweep_impl<S, P, T>(
    sessions_dir: &Path,
    timeout: Duration,
    sender: &S,
    probe: &P,
    syncer: &T,
    dry_run: bool,
) -> Result<SweepReport>
where
    S: SignalSender + GracefulQuitRequester,
    P: SessionProbe,
    T: TmuxStatusSyncer,
{
    let ctx = PauseContext {
        sessions_dir,
        timeout,
        sender,
        probe,
        syncer,
        dry_run,
    };
    let mut report = SweepReport::default();

    let now = Utc::now();

    for listed_session in store::list_all_sessions_from(sessions_dir)? {
        evaluate(&ctx, &listed_session.session_id, now, &mut report)?;
    }

    Ok(report)
}

/// Pauses one session if it is due, and tells when to look at it again.
/// Returns `None` for a session that is never paused: missing, archived, or
/// ended.
pub(super) fn evaluate<S, P, T>(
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
        return Ok(None);
    };
    // Skip ended sessions so the scanned count lines up with `a agent list`.
    // Ended sessions are retained on disk only so that `claude -c` can
    // restore their label / ancestor chain -- they never need pausing.
    if session.archived_at.is_some() || session.status == SessionStatus::Ended {
        return Ok(None);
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
        timeout,
        sender,
        probe,
        syncer,
        dry_run,
    } = ctx;
    let retry = Wait::until(after(now, RETRY_AFTER));
    // For a blocker that usually lasts, such as a background command or an
    // unsent draft.
    let blocked = Wait::until(after(now, timeout.max(RETRY_AFTER)));

    if probe.has_pending_bg_run(session) {
        tracing::info!(
            event = "agent.sweep.bg_run_pending",
            session = %session.session_id,
        );
        report.active += 1;
        return Ok(blocked);
    }

    // A resumed process may miss `SessionStart`, so a process started
    // after `session.updated_at` cannot own these pending task ids.
    if session.has_pending_bg_tasks() {
        let pid = match probe.resolve_pid(session) {
            Ok(pid) => pid,
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.pane_query_failed",
                    session = %session.session_id,
                    error = %error,
                );
                report.active += 1;
                return Ok(retry);
            }
        };
        let process = pid.map_or(pending_tasks::PendingTaskProcess::Missing, |pid| {
            pending_tasks::PendingTaskProcess::Running(probe.process_started_at(pid))
        });
        if matches!(
            pending_tasks::clear_if_stale(sessions_dir, session, process, dry_run)?,
            pending_tasks::ClearPendingTasksOutcome::SessionChanged,
        ) {
            return Ok(Wait::default());
        }
        if session.has_pending_bg_tasks() {
            report.active += 1;
            return Ok(Wait {
                at: None,
                exit: pid,
            });
        }
    }

    if session.status == SessionStatus::Paused {
        if !auto_pause::has_timeout_elapsed(session.updated_at, now, timeout) {
            tracing::info!(
                event = "agent.sweep.paused_session_within_idle_timeout",
                session = %session.session_id,
            );
            report.active += 1;
            return Ok(Wait::until(after(session.updated_at, timeout)));
        }
        let pid = match probe.resolve_pid_for_paused(session) {
            Ok(Some(pid)) => pid,
            Ok(None) => {
                report.active += 1;
                return Ok(Wait::default());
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
        };
        let process_started_at = probe.process_started_at(pid);
        let process_start_time_resolution = probe.process_start_time_resolution();
        match classify_paused_process_start(
            process_started_at,
            session.updated_at,
            process_start_time_resolution,
        ) {
            PausedProcessStart::BeforePause => {}
            PausedProcessStart::AfterPause => {
                let latest_started_at = process_started_at.and_then(|started_at| {
                    started_at.checked_add_signed(process_start_time_resolution)
                });
                if !latest_started_at.is_some_and(|latest_started_at| {
                    auto_pause::has_timeout_elapsed(latest_started_at, now, timeout)
                }) {
                    tracing::info!(
                        event = "agent.sweep.paused_process_started_after_pause",
                        session = %session.session_id,
                        pid = pid,
                    );
                    report.active += 1;
                    return Ok(Wait::until(
                        latest_started_at.and_then(|started_at| after(started_at, timeout)),
                    ));
                }
            }
            PausedProcessStart::Ambiguous => {
                tracing::info!(
                    event = "agent.sweep.paused_process_start_time_ambiguous",
                    session = %session.session_id,
                    pid = pid,
                );
                report.active += 1;
                return Ok(Wait::default());
            }
            PausedProcessStart::Unknown => {
                tracing::info!(
                    event = "agent.sweep.paused_process_start_time_unavailable",
                    session = %session.session_id,
                    pid = pid,
                );
                report.active += 1;
                return Ok(Wait::default());
            }
        }
        if probe.observe_draft(session, now).observed_at.is_some() {
            report.active += 1;
            return Ok(blocked);
        }
        if probe.has_remote_control(session, pid) {
            tracing::info!(
                event = "agent.sweep.remote_control_active",
                session = %session.session_id,
                pid = pid,
            );
            report.active += 1;
            return Ok(blocked);
        }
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
        return Ok(
            match signal_session(sessions_dir, session, pid, probe, sender)? {
                ShutdownOutcome::Exited => {
                    tracing::info!(
                        event = "agent.sweep.paused_process_exited",
                        session = %session.session_id,
                    );
                    report.paused += 1;
                    Wait::default()
                }
                ShutdownOutcome::StillRunning => {
                    report.signaled += 1;
                    Wait::for_shutdown(pid, now)
                }
                ShutdownOutcome::SessionChanged => Wait::default(),
            },
        );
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
            // Still resolves to a live agent pid -- a shutdown request
            // does not guarantee prompt exit (see module docs), so we
            // cannot confirm Paused yet. Request shutdown and leave
            // status as Stopped unless graceful exit is observed.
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

/// Requests shutdown without changing the session status. Stopped sessions
/// are marked `sweep_signaled`; Paused sessions keep their existing flag.
/// A request is not proof the process has exited (see module docs), so a
/// Stopped session stays that way until a later sweep observes no live pid.
///
/// Codex first receives Ctrl+D through tmux when its pid is still a descendant
/// of the recorded pane, so its normal exit path restores terminal modes. If it
/// remains alive after a short grace period, or the pid belongs elsewhere,
/// SIGTERM guarantees the pause can still make progress.
/// Claude Code continues to receive SIGTERM immediately.
///
/// `sweep_signaled` lets the `SessionEnd` hook (in `hook.rs`) recognize a
/// process that exits in response to this request instead of misreading the
/// still-`Stopped` status as the user manually ending the session.
fn signal_session<S: SignalSender + GracefulQuitRequester, P: SessionProbe>(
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
            Err(e) => {
                tracing::warn!(
                    event = "agent.sweep.ctrl_d_failed",
                    session = %session.session_id,
                    pane_id,
                    error = %e,
                );
            }
        }
    }

    // Best-effort SIGTERM. ESRCH (process already gone) is not fatal --
    // resolve_pid raced with the process exiting; the next sweep will find
    // no resolvable pid and confirm the pause then.
    if let Err(e) = sender.send(pid, libc::SIGTERM)
        && e.raw_os_error() != Some(libc::ESRCH)
    {
        tracing::warn!(
            event = "agent.sweep.sigterm_failed",
            session = %session.session_id,
            pid = pid,
            error = %e,
        );
    }

    Ok(ShutdownOutcome::StillRunning)
}

/// Flips the session status to Paused now that sweep can no longer resolve a
/// live `claude` process for it.
///
/// Also pushes the new status into the pane / window tmux options because the
/// (presumably already SIGTERM'd) Claude Code will not fire a follow-up hook
/// to do it.
fn confirm_paused<T: TmuxStatusSyncer>(
    sessions_dir: &Path,
    session: &mut Session,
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
    let Some(paused_session) = paused_session else {
        return Ok(false);
    };
    *session = paused_session;

    syncer.sync(
        session.tmux_info.as_ref().map(|info| info.pane_id.as_str()),
        Some(session.status),
        Some(&*session),
        None,
        sessions_dir,
    );

    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;

    use chrono::{DateTime, TimeDelta, Utc};
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use crate::commands::agent::signal::test_support::RecordingSender;
    use crate::commands::agent::store::save_session_to;
    use crate::commands::agent::tmux_sync::test_support::RecordingTmuxStatusSyncer;
    use crate::commands::agent::types::{Session, SessionStatus, TmuxInfo};
    use crate::shared::active_session::{DraftObservation, DraftProbe};

    use super::*;

    struct TestDir {
        #[expect(dead_code, reason = "kept alive until test ends")]
        temp: TempDir,
        path: PathBuf,
    }

    #[fixture]
    fn test_dir() -> TestDir {
        let temp = TempDir::new().expect("temp dir");
        let path = temp.path().to_path_buf();
        TestDir { temp, path }
    }

    /// Test double: maps session IDs to pids and draft presence without
    /// spawning processes or touching tmux.
    #[derive(Default)]
    struct FakeProbe {
        pids: RefCell<HashMap<String, u32>>,
        process_start_times: HashMap<u32, DateTime<Utc>>,
        process_start_time_resolution: TimeDelta,
        drafts: RefCell<HashSet<String>>,
        codex_process_states: RefCell<HashMap<String, bool>>,
        failed_queries: RefCell<HashSet<String>>,
        remote_control_pids: HashSet<u32>,
        outside_pane_pids: HashSet<u32>,
    }

    struct ResumingProbe {
        sessions_dir: PathBuf,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum PendingTaskProcessState {
        Missing,
        StartedBeforeRecord,
        StartedWithinGrace,
        StartedAfterRecord,
        StartTimeUnavailable,
    }

    impl FakeProbe {
        fn with_pids(pairs: &[(&str, u32)]) -> Self {
            let r = Self::default();
            for (id, pid) in pairs {
                r.pids.borrow_mut().insert((*id).to_string(), *pid);
            }
            r
        }

        fn with_process_start_times(mut self, pairs: &[(u32, DateTime<Utc>)]) -> Self {
            self.process_start_times.extend(
                pairs
                    .iter()
                    .map(|(pid, started_at)| (*pid, started_at.to_owned())),
            );
            self
        }

        fn with_process_start_time_resolution(mut self, resolution: TimeDelta) -> Self {
            self.process_start_time_resolution = resolution;
            self
        }

        fn with_drafts(mut self, session_ids: &[&str]) -> Self {
            for session_id in session_ids {
                self.drafts.get_mut().insert((*session_id).to_string());
            }
            self
        }

        fn with_codex_process_states(mut self, states: &[(&str, bool)]) -> Self {
            for (session_id, is_running) in states {
                self.codex_process_states
                    .get_mut()
                    .insert((*session_id).to_string(), *is_running);
            }
            self
        }

        fn with_failed_queries(mut self, session_ids: &[&str]) -> Self {
            for session_id in session_ids {
                self.failed_queries
                    .get_mut()
                    .insert((*session_id).to_string());
            }
            self
        }

        fn with_remote_control(mut self, pids: &[u32]) -> Self {
            self.remote_control_pids.extend(pids);
            self
        }

        fn with_pids_outside_session_pane(mut self, pids: &[u32]) -> Self {
            self.outside_pane_pids.extend(pids);
            self
        }
    }

    impl DraftProbe for FakeProbe {
        fn draft_observed_at(
            &self,
            session: &Session,
            now: DateTime<Utc>,
        ) -> Option<DateTime<Utc>> {
            self.drafts
                .borrow()
                .contains(&session.session_id)
                .then_some(now)
        }

        fn observe_draft(&self, session: &Session, now: DateTime<Utc>) -> DraftObservation {
            let codex_process_running = self
                .codex_process_states
                .borrow()
                .get(&session.session_id)
                .copied();
            DraftObservation {
                observed_at: if codex_process_running == Some(false) {
                    None
                } else {
                    self.draft_observed_at(session, now)
                },
                codex_process_running,
            }
        }
    }

    impl SessionProbe for FakeProbe {
        fn resolve_pid(&self, session: &Session) -> Result<Option<u32>> {
            if self.failed_queries.borrow().contains(&session.session_id) {
                return Err(anyhow::anyhow!("fixture tmux query failure"));
            }
            Ok(self.pids.borrow().get(&session.session_id).copied())
        }

        fn process_started_at(&self, pid: u32) -> Option<DateTime<Utc>> {
            self.process_start_times.get(&pid).cloned()
        }

        fn process_start_time_resolution(&self) -> TimeDelta {
            self.process_start_time_resolution
        }

        fn has_remote_control(&self, _session: &Session, pid: u32) -> bool {
            self.remote_control_pids.contains(&pid)
        }

        fn pid_is_in_session_pane(&self, session: &Session, _pid: u32) -> bool {
            session.tmux_info.is_some() && !self.outside_pane_pids.contains(&_pid)
        }
    }

    impl DraftProbe for ResumingProbe {
        fn draft_observed_at(
            &self,
            _session: &Session,
            _now: DateTime<Utc>,
        ) -> Option<DateTime<Utc>> {
            None
        }
    }

    impl SessionProbe for ResumingProbe {
        fn resolve_pid(&self, session: &Session) -> Result<Option<u32>> {
            if session.session_id == "session-first" {
                store::update_session_in(&self.sessions_dir, "session-second", |current| {
                    current.status = SessionStatus::Running;
                    current.updated_at = Utc::now();
                    true
                })?;
                return Ok(Some(4242));
            }

            Ok(None)
        }
    }

    fn make_session(id: &str, status: SessionStatus, updated_at: DateTime<Utc>) -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: id.to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/tmp"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status,
            created_at: updated_at,
            updated_at,
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: std::collections::BTreeSet::new(),
            pending_agent_task_ids: std::collections::BTreeSet::new(),
            pending_permission_agent_ids: std::collections::BTreeSet::new(),
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            agent_status: None,
            agent_status_clear_pending: false,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    fn make_codex_session(id: &str, updated_at: DateTime<Utc>) -> Session {
        Session {
            engine: Engine::Codex,
            tmux_info: Some(TmuxInfo {
                session_name: "example-session".to_string(),
                window_name: "example-window".to_string(),
                window_index: 1,
                pane_id: "%42".to_string(),
                socket_path: None,
            }),
            ..make_session(id, SessionStatus::Stopped, updated_at)
        }
    }

    type SweepObservation = (
        SweepReport,
        Vec<(Option<String>, String)>,
        Vec<(u32, i32)>,
        SessionStatus,
        bool,
    );

    fn observe_codex_sweep(
        test_dir: &TestDir,
        sender: &RecordingSender,
        session: Session,
        dry_run: bool,
    ) -> SweepObservation {
        let session_id = session.session_id.clone();
        save_session_to(&test_dir.path, &session).expect("save");
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            sender,
            &FakeProbe::with_pids(&[(&session_id, 4242)]),
            &RecordingTmuxStatusSyncer::default(),
            dry_run,
        )
        .expect("sweep");
        let reloaded = store::load_session_from(&test_dir.path, &session_id)
            .expect("load")
            .expect("session exists");

        (
            report,
            sender.ctrl_d_calls.borrow().clone(),
            sender.calls.borrow().clone(),
            reloaded.status,
            reloaded.sweep_signaled,
        )
    }

    #[rstest]
    fn codex_graceful_exit_restores_terminal_before_pause(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let sender = RecordingSender::default();
        sender.graceful_exit_result.replace(true);
        let mut session = make_codex_session("codex", old);
        if let Some(tmux_info) = session.tmux_info.as_mut() {
            tmux_info.socket_path = Some("/tmp/armyknife-test/server.sock".to_string());
        }
        let actual = observe_codex_sweep(&test_dir, &sender, session, false);

        assert_eq!(
            actual,
            (
                SweepReport {
                    scanned: 1,
                    paused: 1,
                    signaled: 0,
                    waiting: 0,
                    active: 0,
                },
                vec![(
                    Some("/tmp/armyknife-test/server.sock".to_string()),
                    "%42".to_string(),
                )],
                Vec::new(),
                SessionStatus::Paused,
                false,
            )
        );
    }

    #[rstest]
    #[case::grace_period_elapsed(false, false, true)]
    #[case::tmux_request_failed(true, false, true)]
    #[case::already_signaled(false, true, false)]
    #[case::pane_not_recorded(false, false, false)]
    fn codex_falls_back_to_sigterm(
        test_dir: TestDir,
        #[case] ctrl_d_fails: bool,
        #[case] already_signaled: bool,
        #[case] has_tmux_info: bool,
    ) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_codex_session("codex", old);
        session.sweep_signaled = already_signaled;
        if !has_tmux_info {
            session.tmux_info = None;
        }

        let sender = RecordingSender::default();
        sender.fail_ctrl_d.replace(ctrl_d_fails);
        let actual = observe_codex_sweep(&test_dir, &sender, session, false);
        let expected_ctrl_d_calls = has_tmux_info
            .then(|| (None, "%42".to_string()))
            .filter(|_| !already_signaled)
            .into_iter()
            .collect::<Vec<_>>();

        assert_eq!(
            actual,
            (
                SweepReport {
                    scanned: 1,
                    paused: 0,
                    signaled: 1,
                    waiting: 0,
                    active: 0,
                },
                expected_ctrl_d_calls,
                vec![(4242, libc::SIGTERM)],
                SessionStatus::Stopped,
                true,
            )
        );
    }

    #[rstest]
    fn sends_codex_sigterm_without_ctrl_d_when_pid_is_outside_recorded_pane(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_codex_session("codex-session", old);
        save_session_to(&test_dir.path, &session).expect("save");
        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("codex-session", 4242)])
            .with_pids_outside_session_pane(&[4242]);

        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");
        let reloaded = store::load_session_from(&test_dir.path, "codex-session")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                sender.ctrl_d_calls.borrow().clone(),
                sender.calls.borrow().clone(),
                reloaded.status,
                reloaded.sweep_signaled,
            ),
            (
                SweepReport {
                    scanned: 1,
                    signaled: 1,
                    ..SweepReport::default()
                },
                Vec::new(),
                vec![(4242, libc::SIGTERM)],
                SessionStatus::Stopped,
                true,
            ),
        );
    }

    #[rstest]
    fn dry_run_does_not_request_codex_shutdown(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let sender = RecordingSender::default();
        let actual =
            observe_codex_sweep(&test_dir, &sender, make_codex_session("codex", old), true);

        assert_eq!(
            actual,
            (
                SweepReport {
                    scanned: 1,
                    paused: 0,
                    signaled: 1,
                    waiting: 0,
                    active: 0,
                },
                Vec::new(),
                Vec::new(),
                SessionStatus::Stopped,
                false,
            )
        );
    }

    #[rstest]
    fn signals_elapsed_stopped_session_with_live_pid(test_dir: TestDir) {
        // resolve_pid still finds a live claude process, so this run can
        // only (re-)send SIGTERM -- it cannot confirm the process has
        // actually exited yet.
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-a", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("sess-a", 4242)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(
            report,
            SweepReport {
                scanned: 1,
                paused: 0,
                signaled: 1,
                waiting: 0,
                active: 0,
            }
        );
        assert_eq!(*sender.calls.borrow(), vec![(4242, libc::SIGTERM)]);

        let reloaded = store::load_session_from(&test_dir.path, "sess-a")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Stopped);
        assert!(
            reloaded.sweep_signaled,
            "signaling should mark sweep_signaled so hook.rs's SessionEnd \
             handler can recognize this shutdown as sweep's own"
        );
    }

    #[rstest]
    fn remote_control_blocks_pause(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        for id in ["remote", "local"] {
            save_session_to(
                &test_dir.path,
                &make_session(id, SessionStatus::Stopped, old),
            )
            .expect("save");
        }

        let sender = RecordingSender::default();
        let probe =
            FakeProbe::with_pids(&[("remote", 1111), ("local", 2222)]).with_remote_control(&[1111]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        let state = |id: &str| {
            let session = store::load_session_from(&test_dir.path, id)
                .expect("load")
                .expect("session exists");
            (session.status, session.sweep_signaled)
        };
        assert_eq!(
            (
                report,
                sender.calls.borrow().clone(),
                state("remote"),
                state("local"),
            ),
            (
                SweepReport {
                    scanned: 2,
                    paused: 0,
                    signaled: 1,
                    waiting: 0,
                    active: 1,
                },
                vec![(2222, libc::SIGTERM)],
                (SessionStatus::Stopped, false),
                (SessionStatus::Stopped, true),
            ),
        );
    }

    #[rstest]
    fn reloads_each_session_before_deciding_to_pause(test_dir: TestDir) {
        let first_updated_at = Utc::now() - TimeDelta::minutes(50);
        let second_updated_at = Utc::now() - TimeDelta::hours(2);
        save_session_to(
            &test_dir.path,
            &make_session("session-first", SessionStatus::Stopped, first_updated_at),
        )
        .expect("save first session");
        save_session_to(
            &test_dir.path,
            &make_session("session-second", SessionStatus::Stopped, second_updated_at),
        )
        .expect("save second session");

        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &RecordingSender::default(),
            &ResumingProbe {
                sessions_dir: test_dir.path.clone(),
            },
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");
        let second = store::load_session_from(&test_dir.path, "session-second")
            .expect("load second session")
            .expect("second session exists");

        assert_eq!(
            (report, second.status),
            (
                SweepReport {
                    scanned: 2,
                    paused: 0,
                    signaled: 1,
                    waiting: 0,
                    active: 1,
                },
                SessionStatus::Running,
            )
        );
    }

    #[rstest]
    fn confirms_paused_once_second_sweep_finds_no_resolvable_pid(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-a", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();

        let first_pass = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &FakeProbe::with_pids(&[("sess-a", 4242)]),
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("first sweep");
        assert_eq!(
            first_pass,
            SweepReport {
                scanned: 1,
                paused: 0,
                signaled: 1,
                waiting: 0,
                active: 0,
            }
        );

        // The process has since exited -- resolve_pid no longer finds it.
        let second_pass = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &FakeProbe::default(),
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("second sweep");
        assert_eq!(
            second_pass,
            SweepReport {
                scanned: 1,
                paused: 1,
                signaled: 0,
                waiting: 0,
                active: 0,
            }
        );
        assert_eq!(*sender.calls.borrow(), vec![(4242, libc::SIGTERM)]);

        let reloaded = store::load_session_from(&test_dir.path, "sess-a")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Paused);
        assert!(
            !reloaded.sweep_signaled,
            "confirming Paused should clear sweep_signaled"
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running)]
    #[case::waiting(SessionStatus::WaitingInput)]
    #[case::already_paused(SessionStatus::Paused)]
    fn counts_active_sessions(test_dir: TestDir, #[case] status: SessionStatus) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-b", status, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(report.scanned, 1);
        assert_eq!(report.paused, 0);
        assert_eq!(report.active, 1);
        assert!(sender.calls.borrow().is_empty());

        let reloaded = store::load_session_from(&test_dir.path, "sess-b")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, status);
    }

    #[rstest]
    fn signals_live_process_for_already_paused_session(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        save_session_to(
            &test_dir.path,
            &make_session("sess-paused", SessionStatus::Paused, old),
        )
        .expect("save");

        let sender = RecordingSender::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &FakeProbe::with_pids(&[("sess-paused", 4242)])
                .with_process_start_times(&[(4242, old - TimeDelta::minutes(1))]),
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");
        let reloaded = store::load_session_from(&test_dir.path, "sess-paused")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                sender.calls.borrow().clone(),
                reloaded.status,
                reloaded.sweep_signaled
            ),
            (
                SweepReport {
                    scanned: 1,
                    signaled: 1,
                    active: 0,
                    ..SweepReport::default()
                },
                vec![(4242, libc::SIGTERM)],
                SessionStatus::Paused,
                false,
            ),
        );
    }

    #[rstest]
    #[case::remote_control_keeps_session_active(
        SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
        true,
        false,
        false,
        false,
        false,
    )]
    #[case::dry_run_only_reports_the_signal(
        SweepReport { scanned: 1, signaled: 1, ..SweepReport::default() },
        false,
        true,
        false,
        false,
        false,
    )]
    #[case::ambiguous_start_time_keeps_session_active(
        SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
        false,
        false,
        true,
        false,
        false,
    )]
    #[case::unknown_start_time_keeps_session_active(
        SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
        false,
        false,
        false,
        true,
        false,
    )]
    #[case::draft_keeps_session_active(
        SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
        false,
        false,
        false,
        false,
        true,
    )]
    fn preserves_paused_process_protections(
        test_dir: TestDir,
        #[case] expected_report: SweepReport,
        #[case] remote_control: bool,
        #[case] dry_run: bool,
        #[case] process_start_ambiguous: bool,
        #[case] process_start_unavailable: bool,
        #[case] draft_observed: bool,
    ) {
        let updated_at = Utc::now() - TimeDelta::hours(1);
        let process_started_at = if process_start_ambiguous {
            updated_at
        } else {
            updated_at - TimeDelta::minutes(1)
        };
        save_session_to(
            &test_dir.path,
            &make_session("sess-paused-protected", SessionStatus::Paused, updated_at),
        )
        .expect("save");

        let sender = RecordingSender::default();
        let syncer = RecordingTmuxStatusSyncer::default();
        let process_start_times = if process_start_unavailable {
            Vec::new()
        } else {
            vec![(4242, process_started_at)]
        };
        let probe = FakeProbe::with_pids(&[("sess-paused-protected", 4242)])
            .with_process_start_times(&process_start_times)
            .with_drafts(if draft_observed {
                &["sess-paused-protected"]
            } else {
                &[]
            })
            .with_remote_control(if remote_control { &[4242] } else { &[] });
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &syncer,
            dry_run,
        )
        .expect("sweep");
        let reloaded = store::load_session_from(&test_dir.path, "sess-paused-protected")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                sender.calls.borrow().clone(),
                syncer.calls.borrow().clone(),
                (
                    reloaded.status,
                    reloaded.sweep_signaled,
                    reloaded.updated_at,
                ),
            ),
            (
                expected_report,
                Vec::new(),
                Vec::new(),
                (SessionStatus::Paused, false, updated_at),
            ),
        );
    }

    #[rstest]
    #[case::process_idle_for_timeout(
        TimeDelta::hours(1),
        TimeDelta::seconds(1),
        60,
        TimeDelta::zero(),
        SweepReport { scanned: 1, signaled: 1, ..SweepReport::default() },
        vec![(4242, libc::SIGTERM)],
    )]
    #[case::process_within_timeout(
        TimeDelta::minutes(1),
        TimeDelta::seconds(59),
        10,
        TimeDelta::zero(),
        SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
        Vec::new(),
    )]
    #[case::process_start_time_resolution_has_not_elapsed(
        TimeDelta::minutes(10),
        TimeDelta::seconds(538),
        60,
        TimeDelta::seconds(10),
        SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
        Vec::new(),
    )]
    fn handles_paused_process_started_after_pause(
        test_dir: TestDir,
        #[case] session_idle_age: TimeDelta,
        #[case] process_started_after_pause: TimeDelta,
        #[case] timeout_seconds: u64,
        #[case] process_start_time_resolution: TimeDelta,
        #[case] expected_report: SweepReport,
        #[case] expected_signals: Vec<(u32, i32)>,
    ) {
        let now = Utc::now();
        let updated_at = now - session_idle_age;
        let process_started_at = updated_at + process_started_after_pause;
        save_session_to(
            &test_dir.path,
            &make_session("sess-paused-restored", SessionStatus::Paused, updated_at),
        )
        .expect("save");

        let sender = RecordingSender::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(timeout_seconds),
            &sender,
            &FakeProbe::with_pids(&[("sess-paused-restored", 4242)])
                .with_process_start_times(&[(4242, process_started_at)])
                .with_process_start_time_resolution(process_start_time_resolution),
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(
            (report, sender.calls.borrow().clone()),
            (expected_report, expected_signals),
        );
    }

    #[rstest]
    fn paused_process_waits_for_idle_timeout_after_late_hook(test_dir: TestDir) {
        let now = Utc::now();
        let updated_at = now - TimeDelta::seconds(30);
        save_session_to(
            &test_dir.path,
            &make_session("sess-paused-recent-hook", SessionStatus::Paused, updated_at),
        )
        .expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("sess-paused-recent-hook", 4242)])
            .with_process_start_times(&[(4242, updated_at - TimeDelta::minutes(1))]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(60),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");
        let reloaded = store::load_session_from(&test_dir.path, "sess-paused-recent-hook")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                sender.calls.borrow().clone(),
                reloaded.status,
                reloaded.updated_at,
            ),
            (
                SweepReport {
                    scanned: 1,
                    active: 1,
                    ..SweepReport::default()
                },
                Vec::new(),
                SessionStatus::Paused,
                updated_at,
            ),
        );
    }

    #[rstest]
    #[case::older_than_resolution(Some(-11), PausedProcessStart::BeforePause)]
    #[case::at_resolution_boundary(Some(-10), PausedProcessStart::Ambiguous)]
    #[case::same_timestamp(Some(0), PausedProcessStart::Ambiguous)]
    #[case::newer(Some(1), PausedProcessStart::AfterPause)]
    #[case::unavailable(None, PausedProcessStart::Unknown)]
    fn classifies_paused_process_start_time(
        #[case] offset_milliseconds: Option<i64>,
        #[case] expected: PausedProcessStart,
    ) {
        let paused_at = DateTime::from_timestamp(1_000_000, 0).expect("valid timestamp");
        let started_at =
            offset_milliseconds.map(|offset| paused_at + TimeDelta::milliseconds(offset));

        assert_eq!(
            classify_paused_process_start(started_at, paused_at, TimeDelta::milliseconds(10),),
            expected,
        );
    }

    #[rstest]
    fn ended_sessions_are_not_scanned(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-ended", SessionStatus::Ended, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        // Ended sessions are skipped entirely so the scanned count matches
        // what `a agent list` displays.
        assert_eq!(report, SweepReport::default());
        assert!(sender.calls.borrow().is_empty());
    }

    #[rstest]
    fn replaced_sessions_are_not_sweep_targets(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut previous = make_session("rewound-session", SessionStatus::Ended, old);
        let mut replacement =
            make_session("replacement-session", SessionStatus::Stopped, Utc::now());
        previous.ancestor_session_ids = vec!["fixture-parent".to_string()];
        replacement.ancestor_session_ids = previous.ancestor_session_ids.clone();
        crate::commands::agent::store::save_rewind_sessions(
            &test_dir.path,
            &previous,
            &replacement,
        )
        .expect("replacement sessions should save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("rewound-session", 4242)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(
            report,
            SweepReport {
                scanned: 1,
                waiting: 1,
                ..SweepReport::default()
            },
        );
        assert!(sender.calls.borrow().is_empty());
    }

    #[rstest]
    fn counts_stopped_session_that_has_not_elapsed(test_dir: TestDir) {
        let recent = Utc::now();
        let session = make_session("sess-c", SessionStatus::Stopped, recent);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("sess-c", 4242)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(3600),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(report.scanned, 1);
        assert_eq!(report.paused, 0);
        assert_eq!(report.waiting, 1);
        assert!(sender.calls.borrow().is_empty());

        let reloaded = store::load_session_from(&test_dir.path, "sess-c")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Stopped);
    }

    #[rstest]
    fn confirms_paused_when_pid_no_longer_resolves(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-no-pid", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        // Resolver returns None -- simulates a tmux pane that no longer
        // hosts claude (or a session without tmux_info at all), i.e. the
        // process has actually exited. No SIGTERM needed; confirm Paused.
        let sender = RecordingSender::default();
        let probe = FakeProbe::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(
            report,
            SweepReport {
                scanned: 1,
                paused: 1,
                signaled: 0,
                waiting: 0,
                active: 0,
            }
        );
        assert!(sender.calls.borrow().is_empty());

        let reloaded = store::load_session_from(&test_dir.path, "sess-no-pid")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Paused);
    }

    #[rstest]
    fn keeps_stopped_session_when_tmux_server_query_fails(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("sess-server-error", SessionStatus::Stopped, old);
        session.tmux_info = Some(TmuxInfo {
            session_name: "fixture-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%731".to_string(),
            socket_path: Some("/tmp/armyknife-test/private".to_string()),
        });
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &FakeProbe::default().with_failed_queries(&["sess-server-error"]),
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep should continue after a server query failure");
        let reloaded = store::load_session_from(&test_dir.path, "sess-server-error")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                reloaded.status,
                reloaded.sweep_signaled,
                sender.calls.borrow().clone(),
            ),
            (
                SweepReport {
                    scanned: 1,
                    paused: 0,
                    signaled: 0,
                    waiting: 0,
                    active: 1,
                },
                SessionStatus::Stopped,
                false,
                Vec::new(),
            ),
        );
    }

    #[rstest]
    fn keeps_pending_task_ids_when_tmux_server_query_fails(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("sess-pending-query-error", SessionStatus::Stopped, old);
        session
            .pending_bg_task_ids
            .insert("bg-query-pending".to_string());
        session
            .pending_agent_task_ids
            .insert("agent-query-pending".to_string());
        session.tmux_info = Some(TmuxInfo {
            session_name: "fixture-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%812347".to_string(),
            socket_path: Some("/tmp/armyknife-test/pending.sock".to_string()),
        });
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &FakeProbe::default().with_failed_queries(&["sess-pending-query-error"]),
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep should keep pending task state after a server query failure");
        let reloaded = store::load_session_from(&test_dir.path, "sess-pending-query-error")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                reloaded.status,
                reloaded.pending_bg_task_ids,
                reloaded.pending_agent_task_ids,
                reloaded.sweep_signaled,
                sender.calls.borrow().clone(),
            ),
            (
                SweepReport {
                    scanned: 1,
                    paused: 0,
                    signaled: 0,
                    waiting: 0,
                    active: 1,
                },
                SessionStatus::Stopped,
                std::collections::BTreeSet::from(["bg-query-pending".to_string()]),
                std::collections::BTreeSet::from(["agent-query-pending".to_string()]),
                false,
                Vec::new(),
            ),
        );
    }

    #[rstest]
    fn esrch_does_not_confirm_paused(test_dir: TestDir) {
        // resolve_pid still finds a pid, but the SIGTERM races with the
        // process actually exiting and comes back ESRCH. Confirmation is
        // driven by resolve_pid, not by the signal outcome, so status stays
        // Stopped until a later sweep observes resolve_pid returning None.
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-d", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        sender.fail_with_esrch.replace(true);
        let probe = FakeProbe::with_pids(&[("sess-d", 4242)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(
            report,
            SweepReport {
                scanned: 1,
                paused: 0,
                signaled: 1,
                waiting: 0,
                active: 0,
            }
        );
        assert_eq!(*sender.calls.borrow(), vec![(4242, libc::SIGTERM)]);

        let reloaded = store::load_session_from(&test_dir.path, "sess-d")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Stopped);
    }

    #[rstest]
    fn composer_draft_blocks_pause(test_dir: TestDir) {
        // Session was marked Stopped an hour ago, so the naive timeout
        // check would pause it, but its composer still contains a draft.
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("typing", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("typing", 4242)]).with_drafts(&["typing"]);

        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(60),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(report.paused, 0);
        assert_eq!(report.waiting, 1);
        assert!(
            sender.calls.borrow().is_empty(),
            "active user must not be SIGTERM'd"
        );

        let reloaded = store::load_session_from(&test_dir.path, "typing")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Stopped);
    }

    #[rstest]
    fn stale_snapshot_does_not_signal_codex_after_fresh_exit_observation(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_codex_session("codex-exited", old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("codex-exited", 4242)])
            .with_drafts(&["codex-exited"])
            .with_codex_process_states(&[("codex-exited", false)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");
        let reloaded = store::load_session_from(&test_dir.path, "codex-exited")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                sender.ctrl_d_calls.borrow().clone(),
                sender.calls.borrow().clone(),
                reloaded.status,
                reloaded.sweep_signaled,
            ),
            (
                SweepReport {
                    scanned: 1,
                    paused: 1,
                    signaled: 0,
                    waiting: 0,
                    active: 0,
                },
                Vec::new(),
                Vec::new(),
                SessionStatus::Paused,
                false,
            )
        );
    }

    #[rstest]
    // Stopped well past the timeout, but a background task launched earlier
    // in the turn -- a Bash bg shell or a Task-tool subagent, per the most
    // recent Stop hook's `background_tasks` (populated by `hook.rs`; sweep
    // does not probe task liveness itself) -- has not reported completion.
    // Pausing here would SIGTERM the live claude and kill the task with it
    // -- sweep must leave it alone and count it as active.
    #[case::bash_bg_task(|s: &mut Session| { s.pending_bg_task_ids.insert("bg-1".to_string()); })]
    #[case::agent_task(|s: &mut Session| {
        s.pending_agent_task_ids.insert("agent-task-1".to_string());
    })]
    fn pending_task_blocks_pause(test_dir: TestDir, #[case] populate: fn(&mut Session)) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("task-busy", SessionStatus::Stopped, old);
        populate(&mut session);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("task-busy", 4242)])
            .with_process_start_times(&[(4242, old - TimeDelta::hours(1))]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(60),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(report.paused, 0);
        assert_eq!(report.active, 1);
        assert!(
            sender.calls.borrow().is_empty(),
            "session with a pending background task must not be SIGTERM'd"
        );

        let reloaded = store::load_session_from(&test_dir.path, "task-busy")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Stopped);
    }

    #[rstest]
    #[case::bash_task_process_missing(
        |s: &mut Session| { s.pending_bg_task_ids.insert("bg-1".to_string()); },
        PendingTaskProcessState::Missing,
    )]
    #[case::agent_task_process_missing(
        |s: &mut Session| { s.pending_agent_task_ids.insert("agent-task-1".to_string()); },
        PendingTaskProcessState::Missing,
    )]
    #[case::bash_task_started_before_record(
        |s: &mut Session| { s.pending_bg_task_ids.insert("bg-1".to_string()); },
        PendingTaskProcessState::StartedBeforeRecord,
    )]
    #[case::agent_task_started_before_record(
        |s: &mut Session| { s.pending_agent_task_ids.insert("agent-task-1".to_string()); },
        PendingTaskProcessState::StartedBeforeRecord,
    )]
    #[case::bash_task_started_within_clock_grace(
        |s: &mut Session| { s.pending_bg_task_ids.insert("bg-1".to_string()); },
        PendingTaskProcessState::StartedWithinGrace,
    )]
    #[case::agent_task_started_within_clock_grace(
        |s: &mut Session| { s.pending_agent_task_ids.insert("agent-task-1".to_string()); },
        PendingTaskProcessState::StartedWithinGrace,
    )]
    #[case::bash_task_started_after_record(
        |s: &mut Session| { s.pending_bg_task_ids.insert("bg-1".to_string()); },
        PendingTaskProcessState::StartedAfterRecord,
    )]
    #[case::agent_task_started_after_record(
        |s: &mut Session| { s.pending_agent_task_ids.insert("agent-task-1".to_string()); },
        PendingTaskProcessState::StartedAfterRecord,
    )]
    #[case::bash_task_start_time_unavailable(
        |s: &mut Session| { s.pending_bg_task_ids.insert("bg-1".to_string()); },
        PendingTaskProcessState::StartTimeUnavailable,
    )]
    #[case::agent_task_start_time_unavailable(
        |s: &mut Session| { s.pending_agent_task_ids.insert("agent-task-1".to_string()); },
        PendingTaskProcessState::StartTimeUnavailable,
    )]
    fn pending_tasks_are_cleared_only_for_stale_processes(
        test_dir: TestDir,
        #[case] populate: fn(&mut Session),
        #[case] process_state: PendingTaskProcessState,
    ) {
        let updated_at = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("task-pending", SessionStatus::Stopped, updated_at);
        populate(&mut session);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = match process_state {
            PendingTaskProcessState::Missing => FakeProbe::default(),
            PendingTaskProcessState::StartedBeforeRecord => {
                FakeProbe::with_pids(&[("task-pending", 4242)])
                    .with_process_start_times(&[(4242, updated_at - TimeDelta::minutes(1))])
            }
            PendingTaskProcessState::StartedAfterRecord => {
                FakeProbe::with_pids(&[("task-pending", 4242)])
                    .with_process_start_times(&[(4242, updated_at + TimeDelta::minutes(2))])
            }
            PendingTaskProcessState::StartedWithinGrace => {
                FakeProbe::with_pids(&[("task-pending", 4242)])
                    .with_process_start_times(&[(4242, updated_at + TimeDelta::seconds(30))])
            }
            PendingTaskProcessState::StartTimeUnavailable => {
                FakeProbe::with_pids(&[("task-pending", 4242)])
            }
        };
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(60),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        let reloaded = store::load_session_from(&test_dir.path, "task-pending")
            .expect("load")
            .expect("session exists");
        let should_clear = matches!(
            process_state,
            PendingTaskProcessState::Missing | PendingTaskProcessState::StartedAfterRecord
        );
        let process_is_live = process_state != PendingTaskProcessState::Missing;
        let expected_report = match process_state {
            PendingTaskProcessState::Missing => SweepReport {
                scanned: 1,
                paused: 1,
                signaled: 0,
                waiting: 0,
                active: 0,
            },
            PendingTaskProcessState::StartedAfterRecord => SweepReport {
                scanned: 1,
                paused: 0,
                signaled: 1,
                waiting: 0,
                active: 0,
            },
            PendingTaskProcessState::StartedBeforeRecord
            | PendingTaskProcessState::StartedWithinGrace
            | PendingTaskProcessState::StartTimeUnavailable => SweepReport {
                scanned: 1,
                paused: 0,
                signaled: 0,
                waiting: 0,
                active: 1,
            },
        };
        let mut expected_session = make_session("task-pending", SessionStatus::Stopped, updated_at);
        populate(&mut expected_session);
        if should_clear {
            expected_session.pending_bg_task_ids.clear();
            expected_session.pending_agent_task_ids.clear();
        }
        assert_eq!(
            (
                report,
                sender.calls.borrow().clone(),
                reloaded.status,
                reloaded.pending_bg_task_ids,
                reloaded.pending_agent_task_ids,
                reloaded.sweep_signaled,
            ),
            (
                expected_report,
                if process_state == PendingTaskProcessState::StartedAfterRecord {
                    vec![(4242, libc::SIGTERM)]
                } else {
                    Vec::new()
                },
                if process_is_live {
                    SessionStatus::Stopped
                } else {
                    SessionStatus::Paused
                },
                expected_session.pending_bg_task_ids,
                expected_session.pending_agent_task_ids,
                process_state == PendingTaskProcessState::StartedAfterRecord,
            )
        );
    }

    #[rstest]
    fn dry_run_does_not_signal_or_save(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-dry", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("sess-dry", 4242)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            true,
        )
        .expect("sweep");

        assert_eq!(report.signaled, 1);
        assert!(
            sender.calls.borrow().is_empty(),
            "dry-run must not send signals"
        );

        let reloaded = store::load_session_from(&test_dir.path, "sess-dry")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            reloaded.status,
            SessionStatus::Stopped,
            "dry-run must not update session status"
        );
    }

    #[rstest]
    fn dry_run_does_not_confirm_paused(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-dry-confirm", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            true,
        )
        .expect("sweep");

        assert_eq!(
            report,
            SweepReport {
                scanned: 1,
                paused: 1,
                signaled: 0,
                waiting: 0,
                active: 0,
            }
        );

        let reloaded = store::load_session_from(&test_dir.path, "sess-dry-confirm")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            reloaded.status,
            SessionStatus::Stopped,
            "dry-run must not update session status"
        );
    }

    #[rstest]
    fn handles_mixed_directory(test_dir: TestDir) {
        let now = Utc::now();
        let old = now - TimeDelta::hours(1);

        let pausable = make_session("pausable", SessionStatus::Stopped, old);
        let running = make_session("running", SessionStatus::Running, now);
        let recent_stop = make_session("recent", SessionStatus::Stopped, now);
        let no_pid = make_session("no-pid", SessionStatus::Stopped, old);
        let ended = make_session("ended", SessionStatus::Ended, old);

        for s in [&pausable, &running, &recent_stop, &no_pid, &ended] {
            save_session_to(&test_dir.path, s).expect("save");
        }

        let sender = RecordingSender::default();
        // Only `pausable` has a resolvable pid; `no-pid` is deliberately
        // absent from the map to simulate a session whose process has
        // already exited.
        let probe = FakeProbe::with_pids(&[("pausable", 4242), ("running", 4243)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(60),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        // Ended is filtered before counting; the remaining 4 break down into
        // one signaled (pid still resolves), one confirmed paused (no
        // resolvable pid), one waiting (not elapsed), one active.
        assert_eq!(
            report,
            SweepReport {
                scanned: 4,
                paused: 1,
                signaled: 1,
                waiting: 1,
                active: 1,
            }
        );
        assert_eq!(*sender.calls.borrow(), vec![(4242, libc::SIGTERM)]);
    }

    #[rstest]
    fn pause_pushes_tmux_status_for_pane(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("sess-tmux", SessionStatus::Stopped, old);
        session.tmux_info = Some(TmuxInfo {
            session_name: "main".to_string(),
            window_name: "claude".to_string(),
            window_index: 0,
            pane_id: "%42".to_string(),
            socket_path: None,
        });
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        // No resolvable pid -- this run confirms Paused and must sync tmux.
        let probe = FakeProbe::default();
        let syncer = RecordingTmuxStatusSyncer::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &syncer,
            false,
        )
        .expect("sweep");

        assert_eq!(report.paused, 1);
        assert_eq!(
            *syncer.calls.borrow(),
            vec![(
                Some("%42".to_string()),
                Some(SessionStatus::Paused),
                Some("sess-tmux".to_string()),
                test_dir.path.clone(),
            )],
        );
    }

    #[rstest]
    fn confirm_paused_keeps_a_newer_ended_session(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut stale_session = make_session("fixture-session", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &stale_session).expect("save stale session");
        let mut rewound_session = stale_session.clone();
        rewound_session.status = SessionStatus::Ended;
        rewound_session.updated_at = old + TimeDelta::seconds(1);
        save_session_to(&test_dir.path, &rewound_session).expect("save rewound session");
        let syncer = RecordingTmuxStatusSyncer::default();

        let result =
            confirm_paused(&test_dir.path, &mut stale_session, &syncer).expect("confirm pause");
        let current_session = store::load_session_from(&test_dir.path, "fixture-session")
            .expect("load session")
            .map(|session| serde_json::to_value(session).expect("serialize session"));
        let expected_session = serde_json::to_value(rewound_session).expect("serialize session");

        assert_eq!(
            (result, current_session, syncer.calls.borrow().clone()),
            (false, Some(expected_session), Vec::new()),
        );
    }

    #[rstest]
    fn signal_session_does_not_signal_a_newer_ended_session(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut stale_session = make_session("fixture-session", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &stale_session).expect("save stale session");
        let mut rewound_session = stale_session.clone();
        rewound_session.status = SessionStatus::Ended;
        rewound_session.updated_at = old + TimeDelta::seconds(1);
        save_session_to(&test_dir.path, &rewound_session).expect("save rewound session");
        let sender = RecordingSender::default();

        let result = signal_session(
            &test_dir.path,
            &mut stale_session,
            4242,
            &FakeProbe::default(),
            &sender,
        )
        .expect("signal stale session");
        let current_session = store::load_session_from(&test_dir.path, "fixture-session")
            .expect("load session")
            .map(|session| serde_json::to_value(session).expect("serialize session"));
        let expected_session = serde_json::to_value(rewound_session).expect("serialize session");

        assert_eq!(
            (result, current_session, sender.calls.borrow().clone()),
            (
                ShutdownOutcome::SessionChanged,
                Some(expected_session),
                Vec::new()
            ),
        );
    }

    #[rstest]
    fn signal_only_does_not_push_tmux_status(test_dir: TestDir) {
        // While sweep can still resolve a live pid, it must not update the
        // pane status -- only confirming Paused does that.
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("sess-tmux-signal", SessionStatus::Stopped, old);
        session.tmux_info = Some(TmuxInfo {
            session_name: "main".to_string(),
            window_name: "claude".to_string(),
            window_index: 0,
            pane_id: "%42".to_string(),
            socket_path: None,
        });
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("sess-tmux-signal", 4242)]);
        let syncer = RecordingTmuxStatusSyncer::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &syncer,
            false,
        )
        .expect("sweep");

        assert_eq!(
            report,
            SweepReport {
                scanned: 1,
                paused: 0,
                signaled: 1,
                waiting: 0,
                active: 0,
            }
        );
        assert!(syncer.calls.borrow().is_empty());
    }

    #[rstest]
    fn pause_without_tmux_info_still_calls_syncer_with_none(test_dir: TestDir) {
        // Sessions without tmux_info (claude run outside tmux) must still go
        // through the confirm-paused flow; syncer receives pane_id=None.
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-no-tmux", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        // No resolvable pid -- this run confirms Paused.
        let probe = FakeProbe::default();
        let syncer = RecordingTmuxStatusSyncer::default();
        sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &syncer,
            false,
        )
        .expect("sweep");

        assert_eq!(
            *syncer.calls.borrow(),
            vec![(
                None,
                Some(SessionStatus::Paused),
                Some("sess-no-tmux".to_string()),
                test_dir.path.clone(),
            )],
        );
    }

    #[rstest]
    fn missing_sessions_dir_is_not_an_error(test_dir: TestDir) {
        let sender = RecordingSender::default();
        let probe = FakeProbe::default();
        let nonexistent = test_dir.path.join("does-not-exist");
        let report = sweep_impl(
            &nonexistent,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep should succeed even if dir is missing");
        assert_eq!(report, SweepReport::default());
    }
}
