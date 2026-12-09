//! `a agent sweep` subcommand.
//!
//! Scans session records to mark terminal Codex turns and pause sessions that
//! have been `Stopped` for longer than the configured timeout. Designed to be
//! invoked periodically (e.g., by a launchd agent on a 1-minute interval)
//! rather than spawned on demand from the Stop hook.
//!
//! Claude Code (Node.js) can keep running for a long time after receiving
//! SIGTERM while blocked in known-flaky code paths (a stalled SSE stream, a
//! Bash-tool thread deadlock, or a synchronous CPU spin during context
//! compaction). Sending the signal is not proof the process has exited, so
//! its session stays `Stopped` until a later sweep can no longer resolve the
//! pid. Codex can instead be confirmed `Paused` in the same run when it exits
//! within the graceful Ctrl+D window. Remaining live processes receive
//! SIGTERM again on later runs with no retry limit.
//!
//! While a session waits in that signaled-but-not-yet-Paused window, it is
//! marked `Session::sweep_signaled`. Codex gets one chance to exit through
//! Ctrl+D so it can restore the terminal before the same sweep falls back to
//! SIGTERM. The flag also lets the `SessionEnd` hook (see `hook.rs`) recognize
//! a process exiting in response to sweep's own shutdown request
//! and confirm it as `Paused` there and then, rather than misreading the
//! still-`Stopped` status as the user manually ending the session.
//!
//! Auto-pause only considers Stopped sessions. A separate pass closes idle
//! Stopped or Paused sessions after their linked-worktree pull request merges.
//! Another retries recent background completion notifications that could not be
//! delivered, waking the session when it is Paused.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::{DateTime, TimeDelta, Utc};
use clap::{Args, Subcommand};

use super::auto_pause::{self, PauseDecision};
use super::graceful_quit::GracefulQuitRequester;
use super::signal::{LibcSignalSender, SignalSender};
use super::store;
use super::tmux_sync::{LiveTmuxStatusSyncer, TmuxStatusSyncer};
use super::types::{
    Engine, Session, SessionStatus, TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY, TmuxInfo,
};
use crate::infra::process::ProcessSnapshot;
use crate::shared::active_session::{
    DraftObservation, DraftProbe, TmuxDraftProbe, effective_updated_at_from_observation,
};
use crate::shared::config;
use crate::shared::log::short_run_id;

mod codex_turn_status;
mod crit_cleanup;
mod deferred_stop;
mod merged_close;
mod pending_tasks;
mod service;
mod tmpdir_cleanup;
mod undelivered_redelivery;

#[derive(Args, Clone, PartialEq, Eq)]
pub struct SweepArgs {
    #[command(subcommand)]
    pub command: Option<SweepCommands>,

    /// Override the timeout duration from config (for testing / manual runs).
    /// Accepts human-friendly durations like `30s`, `10m`, `1h30m`.
    /// Only used when running without a subcommand (i.e. a one-shot sweep).
    #[arg(long, global = true)]
    pub timeout: Option<String>,

    /// Dry-run: log what would be paused, marked failed or stopped, closed, or
    /// redelivered without sending signals or updating session records.
    #[arg(long, global = true)]
    pub dry_run: bool,
}

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum SweepCommands {
    /// Run a single sweep pass (default when no subcommand is given).
    Run,

    /// Install the launchd agent that runs sweep periodically (macOS).
    Install,

    /// Remove the launchd agent installed by `install`.
    Uninstall,

    /// Print the launchd agent status (plist path, bootstrapped state).
    Status,
}

/// Entry point for `a agent sweep`.
pub async fn run(args: &SweepArgs) -> Result<()> {
    match args.command.clone().unwrap_or(SweepCommands::Run) {
        SweepCommands::Run => run_sweep(args).await,
        SweepCommands::Install => service::install(),
        SweepCommands::Uninstall => service::uninstall(),
        SweepCommands::Status => service::status(),
    }
}

async fn run_sweep(args: &SweepArgs) -> Result<()> {
    let run_id = short_run_id();
    let span = tracing::info_span!("agent.sweep", run_id = %run_id);
    let _entered = span.enter();

    let config = config::load_config_or_default();

    let pause_enabled = args.timeout.is_some() || config.agent.auto_pause.enabled;
    let timeout_str = args
        .timeout
        .clone()
        .unwrap_or_else(|| config.agent.auto_pause.timeout.clone());
    let orphan_timeout = match auto_pause::parse_duration(&config.agent.auto_pause.timeout) {
        Ok(timeout) => timeout,
        Err(error) => {
            tracing::warn!(
                event = "agent.sweep.auto_pause_timeout_invalid",
                error = %error,
                "Using the default timeout when checking for orphaned Codex sessions"
            );
            Duration::from_secs(30 * 60)
        }
    };
    let sessions_dir = store::sessions_dir()?;
    tracing::info!(
        event = "agent.sweep.start",
        timeout = %timeout_str,
        dry_run = args.dry_run,
        pause_enabled,
    );
    let crit_links_cleared = recover_sweep_pass(
        crit_cleanup::clear_stale_links(&sessions_dir, args.dry_run),
        "agent.sweep.crit_cleanup_failed",
        "stale crit-link cleanup failed",
        &mut |warning| eprintln!("{warning}"),
    );
    let pause_pass = || -> Result<SweepReport> {
        let timeout = auto_pause::parse_duration(&timeout_str)
            .with_context(|| format!("invalid agent.auto_pause.timeout `{timeout_str}`"))?;
        let tasks_dir = super::bg_tasks::tasks_dir()?;
        let sender = LibcSignalSender;
        let snapshot = ProcessSnapshot::capture_with_command_lines();
        let probe = TmuxSessionProbe {
            snapshot: snapshot.as_ref(),
            drafts: TmuxDraftProbe::default(),
            pane_snapshots: RefCell::default(),
            tasks_dir,
        };
        let syncer = LiveTmuxStatusSyncer;
        sweep_impl(
            &sessions_dir,
            timeout,
            &sender,
            &probe,
            &syncer,
            args.dry_run,
        )
    };
    let codex_status_pass = || {
        codex_turn_status::mark_finished_codex_sessions(
            &sessions_dir,
            &LiveTmuxStatusSyncer,
            args.dry_run,
            orphan_timeout,
            &config.agent,
        )
    };
    let (report, codex_updates, merged_closed, redelivery_started) = run_sweep_passes(
        pause_enabled,
        pause_pass,
        codex_status_pass,
        || merged_close::close_merged_sessions(args.dry_run, &config.agent),
        || undelivered_redelivery::spawn_recent(&sessions_dir, args.dry_run),
        |warning| eprintln!("{warning}"),
    )
    .await;
    let agent_tmpdir_cleanup = recover_sweep_pass(
        tmpdir_cleanup::remove_stale_agent_tmpdirs(Path::new("/tmp"), &sessions_dir, args.dry_run),
        "agent.sweep.agent_tmpdir_cleanup_failed",
        "agent temporary directory cleanup failed",
        &mut |warning| eprintln!("{warning}"),
    );
    let deferred_stop_notifications = recover_sweep_pass(
        deferred_stop::notify_ready(
            &sessions_dir,
            config.agent.unreported_stop_notification.as_deref(),
            args.dry_run,
        ),
        "agent.sweep.deferred_unreported_stop_failed",
        "deferred unreported-stop notification failed",
        &mut |warning| eprintln!("{warning}"),
    );
    tracing::info!(
        event = "agent.sweep.summary",
        scanned = report.scanned,
        paused = report.paused,
        signaled = report.signaled,
        waiting = report.waiting,
        active = report.active,
        codex_failed = codex_updates.failed,
        codex_interrupted = codex_updates.interrupted,
        codex_orphaned = codex_updates.orphaned,
        merged_closed,
        agent_tmpdirs_removed = agent_tmpdir_cleanup.removed,
        agent_tmpdirs_would_remove = agent_tmpdir_cleanup.would_remove,
        crit_links_cleared,
        redelivery_started,
        deferred_stop_notifications,
        timeout = %timeout_str,
        dry_run = args.dry_run,
    );

    // Always print a summary in --dry-run so the user can see the reasoning.
    // Otherwise only speak up when a pause, terminal Codex turn, or merged-session close succeeded.
    // A session stuck in the signaled-but-not-Paused window (see module docs) gets
    // re-signaled on every sweep pass with no retry limit, so gating on
    // `signaled` too would flood the log for exactly the stuck-process
    // scenario this module exists to handle; the structured `tracing::info!`
    // above already records every signal for anyone tailing the JSONL log.
    if report.paused > 0
        || codex_updates.total() > 0
        || merged_closed > 0
        || agent_tmpdir_cleanup.removed > 0
        || crit_links_cleared > 0
        || deferred_stop_notifications > 0
        || args.dry_run
    {
        eprintln!(
            "[armyknife] agent sweep: scanned={} paused={} codex_failed={} codex_interrupted={} codex_orphaned={} merged_closed={} agent_tmpdirs_removed={} agent_tmpdirs_would_remove={} crit_links_cleared={} redelivery_started={} deferred_stop_notifications={} signaled={} waiting={} active={} (timeout={})",
            report.scanned,
            report.paused,
            codex_updates.failed,
            codex_updates.interrupted,
            codex_updates.orphaned,
            merged_closed,
            agent_tmpdir_cleanup.removed,
            agent_tmpdir_cleanup.would_remove,
            crit_links_cleared,
            redelivery_started,
            deferred_stop_notifications,
            report.signaled,
            report.waiting,
            report.active,
            timeout_str,
        );
    }

    Ok(())
}

async fn run_sweep_passes<P, C, M, Fut, R, W>(
    pause_enabled: bool,
    pause_pass: P,
    codex_status_pass: C,
    merged_close_pass: M,
    redelivery_pass: R,
    mut on_pass_failure: W,
) -> (
    SweepReport,
    codex_turn_status::CodexTurnUpdates,
    usize,
    usize,
)
where
    P: FnOnce() -> Result<SweepReport>,
    C: FnOnce() -> Result<codex_turn_status::CodexTurnUpdates>,
    M: FnOnce() -> Fut,
    Fut: Future<Output = Result<usize>>,
    R: FnOnce() -> Result<usize>,
    W: FnMut(&str),
{
    let report = if pause_enabled {
        recover_sweep_pass(
            pause_pass(),
            "agent.sweep.auto_pause_failed",
            "auto-pause failed",
            &mut on_pass_failure,
        )
    } else {
        SweepReport::default()
    };
    let codex_updates = recover_sweep_pass(
        codex_status_pass(),
        "agent.sweep.codex_status_failed",
        "Codex status failed",
        &mut on_pass_failure,
    );
    let merged_closed = recover_sweep_pass(
        merged_close_pass().await,
        "agent.sweep.sessions_read_failed",
        "merged-session close failed",
        &mut on_pass_failure,
    );
    // Runs last so it sees the sessions the other passes signaled or closed.
    let redelivery_started = recover_sweep_pass(
        redelivery_pass(),
        "agent.sweep.redelivery_failed",
        "undelivered notification redelivery failed",
        &mut on_pass_failure,
    );
    (report, codex_updates, merged_closed, redelivery_started)
}

fn recover_sweep_pass<T, W>(
    result: Result<T>,
    event: &'static str,
    failure_label: &str,
    on_pass_failure: &mut W,
) -> T
where
    T: Default,
    W: FnMut(&str),
{
    match result {
        Ok(value) => value,
        Err(error) => {
            let error_chain = format!("{error:#}");
            tracing::warn!(event = event, error = %error_chain);
            let warning = format!("[armyknife] agent sweep: {failure_label}: {error_chain}");
            on_pass_failure(&warning);
            T::default()
        }
    }
}

/// Adds sweep-only process signaling and background-run checks to the shared
/// `DraftProbe`.
pub(crate) trait SessionProbe: DraftProbe {
    /// Returns the pid of the live process hosting `session` (per
    /// `session.engine`), using its tmux pane or matching resume command line.
    fn resolve_pid(&self, session: &Session) -> Result<Option<u32>>;

    /// Resolves a process that explicitly names `session` in its resume args.
    fn resolve_pid_for_paused(&self, session: &Session) -> Result<Option<u32>> {
        self.resolve_pid(session)
    }

    /// Returns whether `pid` belongs to the tmux pane recorded for `session`.
    fn pid_is_in_session_pane(&self, _session: &Session, _pid: u32) -> bool {
        false
    }

    /// Returns when the resolved agent process started, when the OS exposes it.
    fn process_started_at(&self, _pid: u32) -> Option<DateTime<Utc>> {
        None
    }

    /// Returns the precision of the OS-provided process start timestamp.
    fn process_start_time_resolution(&self) -> TimeDelta {
        TimeDelta::zero()
    }

    /// A fresh negative result takes precedence over a snapshot that may retain a dead child.
    fn resolve_pid_for_pause(
        &self,
        session: &Session,
        draft_observation: &DraftObservation,
    ) -> Result<Option<u32>> {
        if draft_observation.codex_process_running == Some(false) && session.tmux_info.is_some() {
            return Ok(None);
        }
        self.resolve_pid(session)
    }

    /// Returns whether armyknife is tracking a detached background command
    /// for this session.
    fn has_pending_bg_run(&self, _session: &Session) -> bool {
        false
    }

    /// Returns whether the agent process `pid` has a Claude Code Remote
    /// Control connection, which a pause would take offline.
    fn has_remote_control(&self, _session: &Session, _pid: u32) -> bool {
        false
    }
}

struct TmuxSessionProbe<'a, A: DraftProbe> {
    snapshot: Option<&'a ProcessSnapshot>,
    drafts: A,
    pane_snapshots: RefCell<HashMap<Option<String>, PaneProcessSnapshot>>,
    tasks_dir: PathBuf,
}

type PaneProcessSnapshot =
    std::result::Result<HashMap<String, crate::infra::tmux::PaneProcessInfo>, String>;

/// Descendant walks are bounded to this many processes. A shell hosting
/// claude has at most a handful of children, so this is a safety cap rather
/// than an expected limit.
const MAX_DESCENDANT_NODES: usize = 64;

impl<A: DraftProbe> DraftProbe for TmuxSessionProbe<'_, A> {
    fn draft_observed_at(&self, session: &Session, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.drafts.draft_observed_at(session, now)
    }

    fn observe_draft(&self, session: &Session, now: DateTime<Utc>) -> DraftObservation {
        self.drafts
            .observe_draft_with_process_snapshot(session, now, self.snapshot)
    }
}

impl<A: DraftProbe> TmuxSessionProbe<'_, A> {
    fn pane_process_info(
        &self,
        tmux_info: &TmuxInfo,
    ) -> Result<Option<crate::infra::tmux::PaneProcessInfo>> {
        let socket_key = tmux_info.socket_path.clone();
        if !self.pane_snapshots.borrow().contains_key(&socket_key) {
            let snapshot = crate::infra::tmux::list_all_pane_process_info_for_socket(
                tmux_info.socket_path.as_deref(),
                TMUX_SESSION_OPTION,
                TMUX_SESSION_OPTION_LEGACY,
            )
            .map(|panes| {
                panes
                    .into_iter()
                    .map(|pane| (pane.pane_id.clone(), pane))
                    .collect()
            })
            .map_err(|error| format!("{error:#}"));
            self.pane_snapshots
                .borrow_mut()
                .insert(socket_key.clone(), snapshot);
        }

        let cache = self.pane_snapshots.borrow();
        match cache.get(&socket_key) {
            Some(Ok(panes)) => Ok(panes.get(&tmux_info.pane_id).cloned()),
            Some(Err(error)) => Err(anyhow::anyhow!(error.clone())),
            None => Err(anyhow::anyhow!(
                "Pane process snapshot cache was not populated"
            )),
        }
    }

    fn resume_pid_lookup(
        &self,
        session: &Session,
        snapshot: &ProcessSnapshot,
    ) -> Option<ResumePidLookup> {
        let Some(pid) =
            snapshot.find_resume_process(session.engine.process_name(), &session.session_id)
        else {
            let pids = snapshot
                .find_forked_resume_processes(session.engine.process_name(), &session.session_id);
            return (!pids.is_empty()).then_some(ResumePidLookup::Forked(pids));
        };
        let current_session_id = (session.engine == Engine::Claude)
            .then(|| super::claude_registry::session_id_for_pid(pid))
            .flatten();
        if !resume_pid_matches_session(
            session.engine,
            &session.session_id,
            current_session_id.as_deref(),
        ) {
            tracing::info!(
                event = "agent.sweep.resume_pid_session_mismatch",
                session = %session.session_id,
                current_session = ?current_session_id,
                pid = pid,
            );
            return Some(ResumePidLookup::SessionMismatch);
        }
        Some(ResumePidLookup::Matched(pid))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ResumePidLookup {
    Matched(u32),
    Forked(Vec<u32>),
    SessionMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ResumePidAction {
    UseResumePid(u32),
    LookupPane(Vec<u32>),
    Reject,
}

fn resume_pid_action(lookup: Option<ResumePidLookup>) -> ResumePidAction {
    match lookup {
        Some(ResumePidLookup::Matched(pid)) => ResumePidAction::UseResumePid(pid),
        Some(ResumePidLookup::SessionMismatch) => ResumePidAction::Reject,
        Some(ResumePidLookup::Forked(pids)) => ResumePidAction::LookupPane(pids),
        None => ResumePidAction::LookupPane(Vec::new()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaneProcessIdentity {
    Confirmed,
    DifferentSession,
    Unknown,
}

fn pane_process_identity(
    engine: Engine,
    expected_session_id: &str,
    pane_session_id: Option<&str>,
    current_process_session_id: Option<&str>,
) -> PaneProcessIdentity {
    if engine != Engine::Claude {
        return match pane_session_id {
            Some(session_id) if session_id == expected_session_id => PaneProcessIdentity::Confirmed,
            Some(_) => PaneProcessIdentity::DifferentSession,
            None => PaneProcessIdentity::Unknown,
        };
    }

    match (pane_session_id, current_process_session_id) {
        (Some(pane), Some(process))
            if pane == expected_session_id && process == expected_session_id =>
        {
            PaneProcessIdentity::Confirmed
        }
        (Some(pane), Some(process))
            if process == expected_session_id && pane != expected_session_id =>
        {
            PaneProcessIdentity::Unknown
        }
        (Some(_), Some(process)) if process != expected_session_id => {
            PaneProcessIdentity::DifferentSession
        }
        _ => PaneProcessIdentity::Unknown,
    }
}

fn resume_pid_matches_session(engine: Engine, expected: &str, current: Option<&str>) -> bool {
    engine != Engine::Claude || current.is_none_or(|current| current == expected)
}

impl<A: DraftProbe> SessionProbe for TmuxSessionProbe<'_, A> {
    fn has_pending_bg_run(&self, session: &Session) -> bool {
        match super::bg_tasks::has_pending_in(&self.tasks_dir, &session.session_id) {
            Ok(pending) => pending,
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.bg_run_registry_read_failed",
                    session = %session.session_id,
                    error = %error,
                );
                true
            }
        }
    }

    fn has_remote_control(&self, session: &Session, pid: u32) -> bool {
        match super::claude_registry::has_remote_control(pid) {
            Ok(connected) => connected,
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.remote_control_check_failed",
                    session = %session.session_id,
                    pid = pid,
                    error = %format!("{error:#}"),
                );
                true
            }
        }
    }

    fn resolve_pid(&self, session: &Session) -> Result<Option<u32>> {
        let snapshot = self
            .snapshot
            .context("Could not inspect running processes during agent sweep")?;
        let excluded_forked_pids =
            match resume_pid_action(self.resume_pid_lookup(session, snapshot)) {
                ResumePidAction::UseResumePid(pid) => return Ok(Some(pid)),
                ResumePidAction::Reject => return Ok(None),
                ResumePidAction::LookupPane(excluded_forked_pids) => excluded_forked_pids,
            };
        let forked_resume = !excluded_forked_pids.is_empty();
        let Some(tmux_info) = session.tmux_info.as_ref() else {
            return unresolved_pane_lookup(forked_resume, "session has no tmux pane");
        };
        let Some(pane_process) = self.pane_process_info(tmux_info)? else {
            return unresolved_pane_lookup(forked_resume, "recorded tmux pane was not found");
        };
        let Some(pids) = snapshot.find_self_and_descendants_by_command_excluding(
            pane_process.pane_pid,
            session.engine.process_name(),
            MAX_DESCENDANT_NODES,
            &excluded_forked_pids,
        ) else {
            return Err(anyhow::anyhow!(
                "Could not inspect all agent processes in the recorded pane"
            ));
        };
        if pids.is_empty() {
            return unresolved_pane_lookup(forked_resume, "no agent process was found in the pane");
        }

        let mut unknown_identity = None;
        for pid in pids {
            let current_session_id = (session.engine == Engine::Claude)
                .then(|| super::claude_registry::session_id_for_live_pid(pid))
                .flatten();
            match pane_process_identity(
                session.engine,
                &session.session_id,
                pane_process.session_id.as_deref(),
                current_session_id.as_deref(),
            ) {
                PaneProcessIdentity::Confirmed => return Ok(Some(pid)),
                PaneProcessIdentity::DifferentSession => {}
                PaneProcessIdentity::Unknown => {
                    unknown_identity.get_or_insert((pid, current_session_id));
                }
            }
        }

        if let Some((pid, current_session_id)) = unknown_identity {
            if forked_resume {
                tracing::info!(
                    event = "agent.sweep.forked_resume_pane_identity_unconfirmed",
                    session = %session.session_id,
                    pane_session = ?pane_process.session_id,
                    current_session = ?current_session_id,
                    pid = pid,
                );
            }
            return Err(anyhow::anyhow!(
                "Could not confirm that an agent process in the recorded pane belongs to the session"
            ));
        }

        Ok(None)
    }

    fn resolve_pid_for_paused(&self, session: &Session) -> Result<Option<u32>> {
        let snapshot = self
            .snapshot
            .context("Could not inspect running processes during agent sweep")?;
        Ok(
            match resume_pid_action(self.resume_pid_lookup(session, snapshot)) {
                ResumePidAction::UseResumePid(pid) => Some(pid),
                ResumePidAction::LookupPane(_) | ResumePidAction::Reject => None,
            },
        )
    }

    fn pid_is_in_session_pane(&self, session: &Session, pid: u32) -> bool {
        let Some(tmux_info) = session.tmux_info.as_ref() else {
            return false;
        };
        let Some(snapshot) = self.snapshot else {
            return false;
        };
        let pane_process = match self.pane_process_info(tmux_info) {
            Ok(Some(pane_process)) => pane_process,
            Ok(None) => return false,
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.pane_query_failed",
                    session = %session.session_id,
                    error = %error,
                );
                return false;
            }
        };

        snapshot.ancestors(pid).contains(&pane_process.pane_pid)
    }

    fn process_started_at(&self, pid: u32) -> Option<DateTime<Utc>> {
        crate::infra::process::process_started_at(pid)
    }

    fn process_start_time_resolution(&self) -> TimeDelta {
        crate::infra::process::process_start_time_resolution()
    }
}

fn unresolved_pane_lookup<T>(forked_resume: bool, reason: &str) -> Result<Option<T>> {
    if forked_resume {
        Err(anyhow::anyhow!(
            "Could not resolve a forked resume safely: {reason}"
        ))
    } else {
        Ok(None)
    }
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
    let mut report = SweepReport::default();

    let now = Utc::now();

    for listed_session in store::list_all_sessions_from(sessions_dir)? {
        let Some(mut session) = store::load_session_from(sessions_dir, &listed_session.session_id)?
        else {
            continue;
        };
        if session.archived_at.is_some() {
            continue;
        }

        // Skip ended sessions so the scanned count lines up with `a agent list`.
        // Ended sessions are retained on disk only so that `claude -c` can
        // restore their label / ancestor chain -- they never need pausing.
        if session.status == SessionStatus::Ended {
            continue;
        }

        report.scanned += 1;

        if probe.has_pending_bg_run(&session) {
            tracing::info!(
                event = "agent.sweep.bg_run_pending",
                session = %session.session_id,
            );
            report.active += 1;
            continue;
        }

        // A resumed process may miss `SessionStart`, so a process started
        // after `session.updated_at` cannot own these pending task ids.
        if session.has_pending_bg_tasks() {
            let process = match probe.resolve_pid(&session) {
                Ok(None) => pending_tasks::PendingTaskProcess::Missing,
                Ok(Some(pid)) => {
                    pending_tasks::PendingTaskProcess::Running(probe.process_started_at(pid))
                }
                Err(error) => {
                    tracing::warn!(
                        event = "agent.sweep.pane_query_failed",
                        session = %session.session_id,
                        error = %error,
                    );
                    report.active += 1;
                    continue;
                }
            };
            if matches!(
                pending_tasks::clear_if_stale(sessions_dir, &mut session, process, dry_run)?,
                pending_tasks::ClearPendingTasksOutcome::SessionChanged,
            ) {
                continue;
            }
            if session.has_pending_bg_tasks() {
                report.active += 1;
                continue;
            }
        }

        if session.status == SessionStatus::Paused {
            if !auto_pause::has_timeout_elapsed(session.updated_at, now, timeout) {
                tracing::info!(
                    event = "agent.sweep.paused_session_within_idle_timeout",
                    session = %session.session_id,
                );
                report.active += 1;
                continue;
            }
            match probe.resolve_pid_for_paused(&session) {
                Ok(Some(pid)) => {
                    let process_started_at = probe.process_started_at(pid);
                    let process_start_time_resolution = probe.process_start_time_resolution();
                    match classify_paused_process_start(
                        process_started_at,
                        session.updated_at,
                        process_start_time_resolution,
                    ) {
                        PausedProcessStart::BeforePause => {}
                        PausedProcessStart::AfterPause => {
                            let process_idle_timeout_elapsed = process_started_at
                                .and_then(|started_at| {
                                    started_at.checked_add_signed(process_start_time_resolution)
                                })
                                .is_some_and(|latest_started_at| {
                                    auto_pause::has_timeout_elapsed(latest_started_at, now, timeout)
                                });
                            if !process_idle_timeout_elapsed {
                                tracing::info!(
                                    event = "agent.sweep.paused_process_started_after_pause",
                                    session = %session.session_id,
                                    pid = pid,
                                );
                                report.active += 1;
                                continue;
                            }
                        }
                        PausedProcessStart::Ambiguous => {
                            tracing::info!(
                                event = "agent.sweep.paused_process_start_time_ambiguous",
                                session = %session.session_id,
                                pid = pid,
                            );
                            report.active += 1;
                            continue;
                        }
                        PausedProcessStart::Unknown => {
                            tracing::info!(
                                event = "agent.sweep.paused_process_start_time_unavailable",
                                session = %session.session_id,
                                pid = pid,
                            );
                            report.active += 1;
                            continue;
                        }
                    }
                    if probe.observe_draft(&session, now).observed_at.is_some() {
                        report.active += 1;
                        continue;
                    }
                    if probe.has_remote_control(&session, pid) {
                        tracing::info!(
                            event = "agent.sweep.remote_control_active",
                            session = %session.session_id,
                            pid = pid,
                        );
                        report.active += 1;
                        continue;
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
                        continue;
                    }
                    tracing::info!(
                        event = "agent.sweep.signaled",
                        session = %session.session_id,
                        pid = pid,
                    );
                    match signal_session(sessions_dir, &mut session, pid, probe, sender)? {
                        ShutdownOutcome::Exited => {
                            tracing::info!(
                                event = "agent.sweep.paused_process_exited",
                                session = %session.session_id,
                            );
                            report.paused += 1;
                        }
                        ShutdownOutcome::StillRunning => report.signaled += 1,
                        ShutdownOutcome::SessionChanged => {}
                    }
                }
                Ok(None) => report.active += 1,
                Err(error) => {
                    tracing::warn!(
                        event = "agent.sweep.pane_query_failed",
                        session = %session.session_id,
                        error = %error,
                    );
                    report.active += 1;
                }
            }
            continue;
        }

        // Use the current time while the composer contains an unsent draft,
        // so sweep cannot terminate a session whose prompt is still being
        // composed.
        // N.B. We intentionally do NOT mutate session.updated_at here --
        // the effective timestamp is only for the timeout decision, not for
        // persisting to disk.
        let draft_observation = probe.observe_draft(&session, now);
        let effective = effective_updated_at_from_observation(&session, &draft_observation);

        match auto_pause::decide_pause_with_effective(&session, now, timeout, effective) {
            PauseDecision::Pause => match probe.resolve_pid_for_pause(&session, &draft_observation)
            {
                Ok(Some(pid)) if probe.has_remote_control(&session, pid) => {
                    tracing::info!(
                        event = "agent.sweep.remote_control_active",
                        session = %session.session_id,
                        pid = pid,
                    );
                    report.active += 1;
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
                        continue;
                    }
                    tracing::info!(
                        event = "agent.sweep.signaled",
                        session = %session.session_id,
                        pid = pid,
                    );
                    match signal_session(sessions_dir, &mut session, pid, probe, sender)? {
                        ShutdownOutcome::Exited => {
                            tracing::info!(
                                event = "agent.sweep.paused",
                                session = %session.session_id,
                            );
                            if confirm_paused(sessions_dir, session, syncer)? {
                                report.paused += 1;
                            }
                        }
                        ShutdownOutcome::StillRunning => report.signaled += 1,
                        ShutdownOutcome::SessionChanged => {}
                    }
                }
                Ok(None) => {
                    // No live claude process found -- the process has
                    // actually exited (from an earlier sweep's SIGTERM, or
                    // on its own). Confirm the pause now.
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
                        continue;
                    }
                    tracing::info!(
                        event = "agent.sweep.paused",
                        session = %session.session_id,
                    );
                    if confirm_paused(sessions_dir, session, syncer)? {
                        report.paused += 1;
                    }
                }
                Err(error) => {
                    tracing::warn!(
                        event = "agent.sweep.pane_query_failed",
                        session = %session.session_id,
                        error = %error,
                    );
                    report.active += 1;
                }
            },
            PauseDecision::NotYetElapsed => {
                report.waiting += 1;
            }
            PauseDecision::NotStopped => {
                report.active += 1;
            }
            PauseDecision::BgTaskPending => {
                tracing::info!(
                    event = "agent.sweep.bg_task_pending",
                    session = %session.session_id,
                    pending_bg_tasks = session.pending_bg_task_ids.len(),
                    pending_agent_tasks = session.pending_agent_task_ids.len(),
                );
                report.active += 1;
            }
        }
    }

    Ok(report)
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};
    use std::fs::{self, File, FileTimes};
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    use chrono::{DateTime, TimeDelta, Utc};
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::super::signal::test_support::RecordingSender;
    use super::super::store::save_session_to;
    use super::super::tmux_sync::test_support::RecordingTmuxStatusSyncer;
    use super::super::types::{Session, SessionStatus, TmuxInfo};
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

    #[fixture]
    fn tmpdir_sweep_dirs() -> (TempDir, TempDir) {
        (
            TempDir::new().expect("temporary root"),
            TempDir::new().expect("temporary session store"),
        )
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

    #[rstest]
    fn removes_tmpdir_for_ended_session(tmpdir_sweep_dirs: (TempDir, TempDir)) {
        let (root, sessions_dir) = tmpdir_sweep_dirs;
        let session_id = "session-ended";
        let tmpdir = root.path().join(format!("agent-{session_id}"));
        fs::create_dir(&tmpdir).expect("agent temporary directory");
        save_session_to(
            sessions_dir.path(),
            &make_session(session_id, SessionStatus::Ended, Utc::now()),
        )
        .expect("save session");

        let report = super::tmpdir_cleanup::remove_stale_agent_tmpdirs(
            root.path(),
            sessions_dir.path(),
            false,
        )
        .expect("cleanup");

        assert_eq!(
            (report, tmpdir.exists()),
            (
                super::tmpdir_cleanup::Report {
                    removed: 1,
                    would_remove: 0,
                },
                false,
            ),
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running)]
    #[case::waiting_input(SessionStatus::WaitingInput)]
    #[case::stopped(SessionStatus::Stopped)]
    #[case::failed(SessionStatus::Failed)]
    #[case::paused(SessionStatus::Paused)]
    fn preserves_tmpdir_for_live_session(
        tmpdir_sweep_dirs: (TempDir, TempDir),
        #[case] status: SessionStatus,
    ) {
        let (root, sessions_dir) = tmpdir_sweep_dirs;
        let session_id = "session-live";
        let tmpdir = root.path().join(format!("agent-{session_id}"));
        fs::create_dir(&tmpdir).expect("agent temporary directory");
        save_session_to(
            sessions_dir.path(),
            &make_session(session_id, status, Utc::now()),
        )
        .expect("save session");

        let report = super::tmpdir_cleanup::remove_stale_agent_tmpdirs(
            root.path(),
            sessions_dir.path(),
            false,
        )
        .expect("cleanup");

        assert_eq!((report, tmpdir.exists()), (Default::default(), true));
    }

    #[rstest]
    fn preserves_tmpdir_when_session_row_cannot_be_decoded(tmpdir_sweep_dirs: (TempDir, TempDir)) {
        let (root, sessions_dir) = tmpdir_sweep_dirs;
        let session_id = "session-undecodable";
        let tmpdir = root.path().join(format!("agent-{session_id}"));
        fs::create_dir(&tmpdir).expect("agent temporary directory");
        save_session_to(
            sessions_dir.path(),
            &make_session(session_id, SessionStatus::Ended, Utc::now()),
        )
        .expect("save session");
        store::open_connection(sessions_dir.path())
            .expect("open store")
            .execute(
                "UPDATE sessions SET data = '{' WHERE session_id = ?1",
                [session_id],
            )
            .expect("corrupt stored session");

        let report = super::tmpdir_cleanup::remove_stale_agent_tmpdirs(
            root.path(),
            sessions_dir.path(),
            false,
        )
        .expect("cleanup");

        assert_eq!((report, tmpdir.exists()), (Default::default(), true));
    }

    #[rstest]
    fn removes_old_tmpdir_without_a_session_row(tmpdir_sweep_dirs: (TempDir, TempDir)) {
        let (root, sessions_dir) = tmpdir_sweep_dirs;
        let tmpdir = root.path().join("agent-untracked-session");
        fs::create_dir(&tmpdir).expect("agent temporary directory");
        File::open(&tmpdir)
            .expect("open temporary directory")
            .set_times(
                FileTimes::new()
                    .set_modified(SystemTime::now() - Duration::from_secs(48 * 60 * 60)),
            )
            .expect("set old mtime");

        let report = super::tmpdir_cleanup::remove_stale_agent_tmpdirs(
            root.path(),
            sessions_dir.path(),
            false,
        )
        .expect("cleanup");

        assert_eq!(
            (report, tmpdir.exists()),
            (
                super::tmpdir_cleanup::Report {
                    removed: 1,
                    would_remove: 0,
                },
                false,
            ),
        );
    }

    #[rstest]
    fn preserves_recent_tmpdir_without_a_session_row(tmpdir_sweep_dirs: (TempDir, TempDir)) {
        let (root, sessions_dir) = tmpdir_sweep_dirs;
        let tmpdir = root.path().join("agent-recent-untracked-session");
        fs::create_dir(&tmpdir).expect("agent temporary directory");

        let report = super::tmpdir_cleanup::remove_stale_agent_tmpdirs(
            root.path(),
            sessions_dir.path(),
            false,
        )
        .expect("cleanup");

        assert_eq!((report, tmpdir.exists()), (Default::default(), true));
    }

    #[rstest]
    fn preserves_regular_file_with_agent_tmpdir_name(tmpdir_sweep_dirs: (TempDir, TempDir)) {
        let (root, sessions_dir) = tmpdir_sweep_dirs;
        let file = root.path().join("agent-regular-file");
        fs::write(&file, b"preserve").expect("regular file");

        let report = super::tmpdir_cleanup::remove_stale_agent_tmpdirs(
            root.path(),
            sessions_dir.path(),
            false,
        )
        .expect("cleanup");

        assert_eq!((report, file.is_file()), (Default::default(), true));
    }

    #[cfg(unix)]
    #[rstest]
    fn preserves_symlink_with_agent_tmpdir_name(tmpdir_sweep_dirs: (TempDir, TempDir)) {
        use std::os::unix::fs::symlink;

        let (root, sessions_dir) = tmpdir_sweep_dirs;
        let target = root.path().join("target-directory");
        let link = root.path().join("agent-symlink");
        fs::create_dir(&target).expect("target directory");
        symlink(&target, &link).expect("symlink");

        let report = super::tmpdir_cleanup::remove_stale_agent_tmpdirs(
            root.path(),
            sessions_dir.path(),
            false,
        )
        .expect("cleanup");

        assert_eq!(
            (report, link.is_symlink(), target.is_dir()),
            (Default::default(), true, true)
        );
    }

    #[rstest]
    fn dry_run_reports_tmpdirs_without_removing_them(tmpdir_sweep_dirs: (TempDir, TempDir)) {
        let (root, sessions_dir) = tmpdir_sweep_dirs;
        let session_id = "session-dry-run";
        let tmpdir = root.path().join(format!("agent-{session_id}"));
        fs::create_dir(&tmpdir).expect("agent temporary directory");
        save_session_to(
            sessions_dir.path(),
            &make_session(session_id, SessionStatus::Ended, Utc::now()),
        )
        .expect("save session");

        let report = super::tmpdir_cleanup::remove_stale_agent_tmpdirs(
            root.path(),
            sessions_dir.path(),
            true,
        )
        .expect("cleanup");

        assert_eq!(
            (report, tmpdir.exists()),
            (
                super::tmpdir_cleanup::Report {
                    removed: 0,
                    would_remove: 1,
                },
                true,
            ),
        );
    }

    #[rstest]
    #[case::claude_registry_matches(Engine::Claude, "session-alpha", Some("session-alpha"), true)]
    #[case::claude_registry_changed(Engine::Claude, "session-alpha", Some("session-beta"), false)]
    #[case::claude_registry_missing(Engine::Claude, "session-alpha", None, true)]
    #[case::codex_identity_unavailable(Engine::Codex, "session-alpha", None, true)]
    fn checks_resume_pid_session_identity(
        #[case] engine: Engine,
        #[case] expected: &str,
        #[case] current: Option<&str>,
        #[case] expected_match: bool,
    ) {
        assert_eq!(
            resume_pid_matches_session(engine, expected, current),
            expected_match,
        );
    }

    #[rstest]
    #[case::matched_resume_uses_resume_pid(
        Some(ResumePidLookup::Matched(4242)),
        ResumePidAction::UseResumePid(4242)
    )]
    #[case::forked_resume_uses_pane_lookup(
        Some(ResumePidLookup::Forked(vec![4242, 4343])),
        ResumePidAction::LookupPane(vec![4242, 4343])
    )]
    #[case::session_mismatch_rejects_pane_lookup(
        Some(ResumePidLookup::SessionMismatch),
        ResumePidAction::Reject
    )]
    #[case::no_resume_uses_pane_lookup(None, ResumePidAction::LookupPane(Vec::new()))]
    fn routes_resume_lookup_outcomes(
        #[case] lookup: Option<ResumePidLookup>,
        #[case] expected: ResumePidAction,
    ) {
        assert_eq!(resume_pid_action(lookup), expected);
    }

    #[rstest]
    #[case::claude_matches_both_identities(
        Engine::Claude,
        Some("session-cedar"),
        Some("session-cedar"),
        PaneProcessIdentity::Confirmed
    )]
    #[case::claude_pane_matches_different_process_session(
        Engine::Claude,
        Some("session-cedar"),
        Some("session-maple"),
        PaneProcessIdentity::DifferentSession
    )]
    #[case::claude_process_matches_different_pane_session(
        Engine::Claude,
        Some("session-maple"),
        Some("session-cedar"),
        PaneProcessIdentity::Unknown
    )]
    #[case::claude_both_identities_match_another_session(
        Engine::Claude,
        Some("session-maple"),
        Some("session-maple"),
        PaneProcessIdentity::DifferentSession
    )]
    #[case::claude_process_identity_unavailable(
        Engine::Claude,
        Some("session-cedar"),
        None,
        PaneProcessIdentity::Unknown
    )]
    #[case::pane_identity_unavailable(
        Engine::Claude,
        None,
        Some("session-cedar"),
        PaneProcessIdentity::Unknown
    )]
    #[case::codex_uses_recorded_pane_identity(
        Engine::Codex,
        Some("session-cedar"),
        None,
        PaneProcessIdentity::Confirmed
    )]
    fn resolves_pane_process_identity(
        #[case] engine: Engine,
        #[case] pane_session_id: Option<&str>,
        #[case] current_process_session_id: Option<&str>,
        #[case] expected: PaneProcessIdentity,
    ) {
        assert_eq!(
            pane_process_identity(
                engine,
                "session-cedar",
                pane_session_id,
                current_process_session_id,
            ),
            expected,
        );
    }

    #[rstest]
    #[case::forked_lookup_stays_unresolved(
        true,
        Err("Could not resolve a forked resume safely: no agent process was found in the pane".to_string())
    )]
    #[case::ordinary_missing_process_is_confirmed_missing(false, Ok(None))]
    fn keeps_forked_pane_lookup_unresolved(
        #[case] forked_resume: bool,
        #[case] expected: Result<Option<u32>, String>,
    ) {
        assert_eq!(
            unresolved_pane_lookup::<u32>(forked_resume, "no agent process was found in the pane")
                .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    #[case::auto_pause_disabled(false, false, 0, 0, None)]
    #[case::auto_pause_failed(
        true,
        true,
        1,
        0,
        Some(
            "[armyknife] agent sweep: auto-pause failed: failed to parse auto-pause timeout: invalid duration"
        )
    )]
    #[case::auto_pause_succeeded(true, false, 1, 1, None)]
    #[tokio::test]
    async fn run_sweep_passes_continues_after_auto_pause_result(
        #[case] pause_enabled: bool,
        #[case] pause_fails: bool,
        #[case] expected_pause_calls: usize,
        #[case] expected_scanned: usize,
        #[case] expected_warning: Option<&str>,
    ) {
        let pause_calls = Cell::new(0);
        let codex_status_calls = Cell::new(0);
        let close_calls = Cell::new(0);
        let warning_output = RefCell::new(None::<String>);
        let result = run_sweep_passes(
            pause_enabled,
            || {
                pause_calls.set(pause_calls.get() + 1);
                if pause_fails {
                    Err(anyhow::anyhow!("invalid duration")
                        .context("failed to parse auto-pause timeout"))
                } else {
                    Ok(SweepReport {
                        scanned: 1,
                        ..SweepReport::default()
                    })
                }
            },
            || {
                codex_status_calls.set(codex_status_calls.get() + 1);
                Ok(codex_turn_status::CodexTurnUpdates {
                    failed: 3,
                    interrupted: 0,
                    orphaned: 0,
                })
            },
            || async {
                close_calls.set(close_calls.get() + 1);
                Ok(2)
            },
            || Ok(4),
            |warning| *warning_output.borrow_mut() = Some(warning.to_string()),
        )
        .await;

        assert_eq!(
            (
                result,
                pause_calls.get(),
                codex_status_calls.get(),
                close_calls.get(),
                warning_output.into_inner(),
            ),
            (
                (
                    SweepReport {
                        scanned: expected_scanned,
                        ..SweepReport::default()
                    },
                    codex_turn_status::CodexTurnUpdates {
                        failed: 3,
                        interrupted: 0,
                        orphaned: 0,
                    },
                    2,
                    4,
                ),
                expected_pause_calls,
                1,
                1,
                expected_warning.map(str::to_string),
            ),
        );
    }

    #[test]
    fn run_sweep_passes_continues_after_codex_status_error() {
        use std::cell::Cell;
        use std::cell::RefCell;
        use std::task::{Context, Poll, Waker};

        use crate::shared::testing::capture_json_events;

        let pause_calls = Cell::new(0);
        let close_calls = Cell::new(0);
        let warning_output = RefCell::new(Vec::<String>::new());
        let (result, warning_events) = capture_json_events(tracing::Level::WARN, || {
            let mut passes = Box::pin(run_sweep_passes(
                false,
                || {
                    pause_calls.set(pause_calls.get() + 1);
                    Ok(SweepReport::default())
                },
                || {
                    Err(anyhow::anyhow!("session store unavailable")
                        .context("failed to read Codex sessions"))
                },
                || async {
                    close_calls.set(close_calls.get() + 1);
                    Ok(2)
                },
                || Ok(4),
                |warning| warning_output.borrow_mut().push(warning.to_string()),
            ));
            let mut context = Context::from_waker(Waker::noop());
            match std::future::Future::poll(passes.as_mut(), &mut context) {
                Poll::Ready(result) => Some(result),
                Poll::Pending => None,
            }
        });

        assert_eq!(
            (
                result,
                warning_events,
                pause_calls.get(),
                close_calls.get(),
                warning_output.into_inner(),
            ),
            (
                Some((
                    SweepReport::default(),
                    codex_turn_status::CodexTurnUpdates::default(),
                    2,
                    4,
                )),
                vec![serde_json::json!({
                    "event": "agent.sweep.codex_status_failed",
                    "error": "failed to read Codex sessions: session store unavailable",
                })],
                0,
                1,
                vec!["[armyknife] agent sweep: Codex status failed: failed to read Codex sessions: session store unavailable".to_string()],
            ),
        );
    }

    #[test]
    fn run_sweep_passes_reports_merged_session_read_error_and_returns_zero_closed() {
        use std::cell::Cell;
        use std::cell::RefCell;
        use std::task::{Context, Poll, Waker};

        use crate::shared::testing::capture_json_events;

        let codex_status_calls = Cell::new(0);
        let close_pass_calls = Cell::new(0);
        let agent_config = crate::shared::config::AgentConfig::default();
        let warning_output = RefCell::new(Vec::<String>::new());
        let (result, warning_events) = capture_json_events(tracing::Level::WARN, || {
            let mut passes = Box::pin(run_sweep_passes(
                false,
                || Ok(SweepReport::default()),
                || {
                    codex_status_calls.set(codex_status_calls.get() + 1);
                    Ok(codex_turn_status::CodexTurnUpdates::default())
                },
                || {
                    close_pass_calls.set(close_pass_calls.get() + 1);
                    merged_close::close_merged_sessions_with_session_reader(
                        false,
                        &agent_config,
                        || {
                            Err(anyhow::anyhow!("database is locked")
                                .context("opening session database"))
                        },
                    )
                },
                || Ok(4),
                |warning| warning_output.borrow_mut().push(warning.to_string()),
            ));
            let mut context = Context::from_waker(Waker::noop());
            match std::future::Future::poll(passes.as_mut(), &mut context) {
                Poll::Ready(result) => Some(result),
                Poll::Pending => None,
            }
        });

        assert_eq!(
            (
                result,
                warning_events,
                codex_status_calls.get(),
                close_pass_calls.get(),
                warning_output.into_inner(),
            ),
            (
                Some((
                    SweepReport::default(),
                    codex_turn_status::CodexTurnUpdates::default(),
                    0,
                    4,
                )),
                vec![serde_json::json!({
                    "event": "agent.sweep.sessions_read_failed",
                    "error": "opening session database: database is locked",
                })],
                1,
                1,
                vec!["[armyknife] agent sweep: merged-session close failed: opening session database: database is locked".to_string()],
            ),
        );
    }

    #[tokio::test]
    async fn run_sweep_passes_runs_redelivery_last_and_recovers_its_error() {
        let calls = RefCell::new(Vec::new());
        let warnings = RefCell::new(Vec::new());
        let result = run_sweep_passes(
            true,
            || {
                calls.borrow_mut().push("pause");
                Ok(SweepReport::default())
            },
            || {
                calls.borrow_mut().push("codex_status");
                Ok(codex_turn_status::CodexTurnUpdates::default())
            },
            || async {
                calls.borrow_mut().push("merged_close");
                Ok(2)
            },
            || {
                calls.borrow_mut().push("redelivery");
                Err(anyhow::anyhow!("fixture scan failure"))
            },
            |warning| warnings.borrow_mut().push(warning.to_string()),
        )
        .await;

        assert_eq!(
            (result, calls.into_inner(), warnings.into_inner()),
            (
                (
                    SweepReport::default(),
                    codex_turn_status::CodexTurnUpdates::default(),
                    2,
                    0,
                ),
                vec!["pause", "codex_status", "merged_close", "redelivery"],
                vec![
                    "[armyknife] agent sweep: undelivered notification redelivery failed: fixture scan failure"
                        .to_string()
                ],
            ),
        );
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
        super::super::store::save_rewind_sessions(&test_dir.path, &previous, &replacement)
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
        session.tmux_info = Some(super::super::types::TmuxInfo {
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
        let stale_session = make_session("fixture-session", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &stale_session).expect("save stale session");
        let mut rewound_session = stale_session.clone();
        rewound_session.status = SessionStatus::Ended;
        rewound_session.updated_at = old + TimeDelta::seconds(1);
        save_session_to(&test_dir.path, &rewound_session).expect("save rewound session");
        let syncer = RecordingTmuxStatusSyncer::default();

        let result = confirm_paused(&test_dir.path, stale_session, &syncer).expect("confirm pause");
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
