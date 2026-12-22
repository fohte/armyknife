//! `a agent sweep` subcommand.
//!
//! Scans session records to mark terminal Codex turns and pause sessions that
//! have been `Stopped` for longer than the configured timeout. Runs as a
//! one-shot pass, which a launchd agent starts periodically, or as a resident
//! process (see `daemon`) that acts on session changes and deadlines. Neither
//! is spawned on demand from the Stop hook.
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

use super::auto_pause;
use super::signal::LibcSignalSender;
use super::store;
use super::tmux_sync::LiveTmuxStatusSyncer;
use super::types::{Engine, Session, TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY, TmuxInfo};
use crate::infra::process::ProcessSnapshot;
use crate::shared::active_session::{DraftObservation, DraftProbe, TmuxDraftProbe};
use crate::shared::config::{self, Config};
use crate::shared::log::short_run_id;
use pause::{SweepReport, sweep_impl};

mod codex_turn_status;
mod crit_cleanup;
mod daemon;
mod deferred_stop;
mod lock;
mod merged_close;
mod pause;
mod pending_tasks;
mod review_marker_cleanup;
mod schedule;
mod service;
mod tmpdir_cleanup;
mod undelivered_redelivery;

#[derive(Args, Clone, PartialEq, Eq)]
pub struct SweepArgs {
    #[command(subcommand)]
    pub command: Option<SweepCommands>,

    /// Override the timeout duration from config (for testing / manual runs).
    /// Accepts human-friendly durations like `30s`, `10m`, `1h30m`.
    #[arg(long, global = true)]
    pub timeout: Option<String>,

    /// Dry-run: log what would be paused, marked failed or stopped, closed,
    /// redelivered, or removed without sending signals, deleting directories,
    /// or updating session records.
    #[arg(long, global = true)]
    pub dry_run: bool,
}

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum SweepCommands {
    /// Run a single sweep pass (default when no subcommand is given).
    Run,

    /// Run sweep as a resident process that acts on session changes and
    /// deadlines instead of on an interval.
    Daemon,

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
        SweepCommands::Run => run_once(args, true).await,
        SweepCommands::Daemon => daemon::run(args).await,
        SweepCommands::Install => service::install(),
        SweepCommands::Uninstall => service::uninstall(),
        SweepCommands::Status => service::status(),
    }
}

/// Runs every pass once, without overlapping the daemon or another run.
async fn run_once(args: &SweepArgs, with_pause: bool) -> Result<()> {
    let _pass_lock = lock::lock_pass(&store::sessions_dir()?)?;
    run_sweep(args, with_pause).await
}

/// Idle time after which a running Codex session without a process is taken
/// to be orphaned.
fn orphan_timeout(config: &Config) -> Duration {
    match auto_pause::parse_duration(&config.agent.auto_pause.timeout) {
        Ok(timeout) => timeout,
        Err(error) => {
            tracing::warn!(
                event = "agent.sweep.auto_pause_timeout_invalid",
                error = %error,
                "Using the default timeout when checking for orphaned Codex sessions"
            );
            Duration::from_secs(30 * 60)
        }
    }
}

/// Runs `f` with a probe over the current process table and tmux panes.
fn with_live_probe<R>(
    f: impl FnOnce(&TmuxSessionProbe<'_, TmuxDraftProbe>) -> Result<R>,
) -> Result<R> {
    let tasks_dir = super::bg_tasks::tasks_dir()?;
    let snapshot = ProcessSnapshot::capture_with_command_lines();
    f(&TmuxSessionProbe {
        snapshot: snapshot.as_ref(),
        drafts: TmuxDraftProbe::default(),
        pane_snapshots: RefCell::default(),
        tasks_dir,
    })
}

async fn run_sweep(args: &SweepArgs, with_pause: bool) -> Result<()> {
    let run_id = short_run_id();
    let span = tracing::info_span!("agent.sweep", run_id = %run_id);
    let _entered = span.enter();

    let config = config::load_config_or_default();

    let pause_enabled = with_pause && (args.timeout.is_some() || config.agent.auto_pause.enabled);
    let timeout_str = args
        .timeout
        .clone()
        .unwrap_or_else(|| config.agent.auto_pause.timeout.clone());
    let orphan_timeout = orphan_timeout(&config);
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
    let review_markers_cleared = recover_sweep_pass(
        review_marker_cleanup::clear_dead_markers(&sessions_dir, args.dry_run),
        "agent.sweep.review_marker_cleanup_failed",
        "dead review-marker cleanup failed",
        &mut |warning| eprintln!("{warning}"),
    );
    let pause_pass = || -> Result<SweepReport> {
        let timeout = auto_pause::parse_duration(&timeout_str)
            .with_context(|| format!("invalid agent.auto_pause.timeout `{timeout_str}`"))?;
        with_live_probe(|probe| {
            sweep_impl(
                &sessions_dir,
                timeout,
                &LibcSignalSender,
                probe,
                &LiveTmuxStatusSyncer,
                args.dry_run,
            )
        })
    };
    let codex_status_pass = || {
        codex_turn_status::mark_finished_codex_sessions(
            &sessions_dir,
            &LiveTmuxStatusSyncer,
            args.dry_run,
            orphan_timeout,
            &config.agent,
            None,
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
        review_markers_cleared,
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
        || review_markers_cleared > 0
        || deferred_stop_notifications > 0
        || args.dry_run
    {
        eprintln!(
            "[armyknife] agent sweep: scanned={} paused={} codex_failed={} codex_interrupted={} codex_orphaned={} merged_closed={} agent_tmpdirs_removed={} agent_tmpdirs_would_remove={} crit_links_cleared={} review_markers_cleared={} redelivery_started={} deferred_stop_notifications={} signaled={} waiting={} active={} (timeout={})",
            report.scanned,
            report.paused,
            codex_updates.failed,
            codex_updates.interrupted,
            codex_updates.orphaned,
            merged_closed,
            agent_tmpdir_cleanup.removed,
            agent_tmpdir_cleanup.would_remove,
            crit_links_cleared,
            review_markers_cleared,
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

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use rstest::rstest;

    use super::super::types::Engine;
    use super::*;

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
}
