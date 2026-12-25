//! `a agent sweep` subcommand.
//!
//! Scans session records to mark terminal Codex turns, pause sessions that have
//! been `Stopped` for longer than the configured timeout, and reap live
//! processes whose records are already `Paused`. It runs as a one-shot pass or
//! as a resident process (see `daemon`) that acts on session changes and
//! deadlines. Neither is spawned on demand from the Stop hook.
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
//! Reaping a process whose record is already `Paused` keeps its grace marker
//! outside this flag so notifications remain deliverable during the interval.
//!
//! Auto-pause only considers Stopped sessions. An earlier pass records active
//! sessions whose process is gone as `Paused`. A separate pass closes idle
//! Stopped or Paused sessions after their linked-worktree pull request merges,
//! and another saves a message for the sessions whose registered wait is over.
//! The last retries recent notifications that could not be delivered, waking
//! the session when it is Paused.

use std::future::Future;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Args, Subcommand};

use super::auto_pause;
use super::crit::daemon_registry::crit_sessions_dir;
use super::signal::LibcSignalSender;
use super::store;
use super::tmux_sync::LiveTmuxStatusSyncer;
use crate::shared::config::{self, Config};
use crate::shared::log::short_run_id;
use pause::SweepReport;
pub(crate) use probe::SessionProbe;
use probe::with_live_probe;

mod bg_task_dir_cleanup;
mod codex_turn_status;
mod crit_cleanup;
mod daemon;
mod dead_sessions;
mod deferred_stop;
mod leftover_processes;
mod lock;
mod merged_close;
mod pane_release;
mod pause;
mod paused_process;
mod paused_reap_grace;
mod pending_tasks;
mod probe;
mod review_marker_cleanup;
mod schedule;
mod service;
mod settled_waits;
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

impl SweepArgs {
    pub fn is_daemon(&self) -> bool {
        matches!(self.command, Some(SweepCommands::Daemon))
    }
}

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum SweepCommands {
    /// Run a single sweep pass (default when no subcommand is given).
    Run,

    /// Run sweep as a resident process that acts on session changes and
    /// deadlines instead of on an interval.
    Daemon,

    /// Install the launchd agent that keeps `daemon` running (macOS).
    Install,

    /// Remove the launchd agent installed by `install`.
    Uninstall,

    /// Print the launchd agent status (plist path, bootstrapped state, pid).
    Status,
}

/// Entry point for `a agent sweep`.
pub async fn run(args: &SweepArgs) -> Result<()> {
    match args.command.clone().unwrap_or(SweepCommands::Run) {
        SweepCommands::Run => run_once(args, false).await,
        SweepCommands::Daemon => daemon::run(args).await,
        SweepCommands::Install => service::install(),
        SweepCommands::Uninstall => service::uninstall(),
        SweepCommands::Status => service::status(),
    }
}

/// Runs every pass once, without overlapping the daemon or another run. A
/// starting daemon leaves the pause, merged-close and redelivery passes to its
/// first cycle.
async fn run_once(args: &SweepArgs, daemon_startup: bool) -> Result<()> {
    let _pass_lock = lock::lock_pass(&store::sessions_dir()?).await?;
    run_sweep(args, daemon_startup).await
}

/// Whether auto-pause applies, and the idle timeout it uses.
fn pause_setting<'a>(args: &'a SweepArgs, config: &'a Config) -> (bool, &'a str) {
    (
        args.timeout.is_some() || config.agent.auto_pause.enabled,
        args.timeout
            .as_deref()
            .unwrap_or(&config.agent.auto_pause.timeout),
    )
}

fn parse_pause_timeout(value: &str) -> Result<Duration> {
    auto_pause::parse_duration(value)
        .with_context(|| format!("invalid agent.auto_pause.timeout `{value}`"))
}

/// `agent.auto_pause.timeout`, also when auto-pause is off. A running Codex
/// session without a process is taken to be orphaned after being idle this
/// long, and a pane that was not released is looked at again after it.
fn configured_pause_timeout(config: &Config) -> Duration {
    match auto_pause::parse_duration(&config.agent.auto_pause.timeout) {
        Ok(timeout) => timeout,
        Err(error) => {
            tracing::warn!(
                event = "agent.sweep.auto_pause_timeout_invalid",
                error = %error,
                "Using the default timeout"
            );
            Duration::from_secs(30 * 60)
        }
    }
}

async fn run_sweep(args: &SweepArgs, daemon_startup: bool) -> Result<()> {
    let run_id = short_run_id();
    let span = tracing::info_span!("agent.sweep", run_id = %run_id);
    let _entered = span.enter();

    let config = config::load_config_or_default();

    let (auto_pause_on, timeout_str) = pause_setting(args, &config);
    let run_pause_pass = !daemon_startup;
    let auto_pause_stopped = run_pause_pass && auto_pause_on;
    let orphan_timeout = configured_pause_timeout(&config);
    let sessions_dir = store::sessions_dir()?;
    tracing::info!(
        event = "agent.sweep.start",
        timeout = %timeout_str,
        dry_run = args.dry_run,
        pause_enabled = auto_pause_stopped,
        paused_reaping_enabled = run_pause_pass,
    );
    let crit_links_cleared = recover_sweep_pass(
        crit_cleanup::clear_stale_links(&sessions_dir, args.dry_run, None, &[]),
        "agent.sweep.crit_cleanup_failed",
        "stale crit-link cleanup failed",
        &mut |warning| eprintln!("{warning}"),
    );
    let review_markers_cleared = recover_sweep_pass(
        review_marker_cleanup::clear_dead_markers(&sessions_dir, args.dry_run, None),
        "agent.sweep.review_marker_cleanup_failed",
        "dead review-marker cleanup failed",
        &mut |warning| eprintln!("{warning}"),
    );
    // Runs before the dead-session pass, which would otherwise pause a session
    // whose failed turn has to reach its parent.
    let codex_result = codex_turn_status::mark_finished_codex_sessions(
        &sessions_dir,
        &LiveTmuxStatusSyncer,
        args.dry_run,
        orphan_timeout,
        &config.agent,
        None,
    );
    // Runs before the pause and redelivery passes so that both see dead
    // sessions as `Paused`.
    let dead_sessions_paused = recover_sweep_pass(
        dead_sessions::pause_dead_sessions(&sessions_dir, args.dry_run),
        "agent.sweep.dead_session_pause_failed",
        "dead-session pause failed",
        &mut |warning| eprintln!("{warning}"),
    );
    let pause_pass = || -> Result<SweepReport> {
        let stopped_timeout = if auto_pause_stopped {
            Some(parse_pause_timeout(timeout_str)?)
        } else {
            None
        };
        with_live_probe(args.dry_run, |probe| {
            pause::sweep_impl(
                &sessions_dir,
                stopped_timeout,
                &LibcSignalSender,
                probe,
                &LiveTmuxStatusSyncer,
                args.dry_run,
            )
        })
    };
    let pause_pass_mode = match (run_pause_pass, auto_pause_stopped) {
        (false, _) => PausePassMode::Skip,
        (true, true) => PausePassMode::AutoPause,
        (true, false) => PausePassMode::PausedReap,
    };
    let (report, codex_updates, merged_closed, waits_resumed, redelivery_started) =
        run_sweep_passes(
            pause_pass_mode,
            pause_pass,
            || codex_result,
            || async {
                if daemon_startup {
                    return Ok(0);
                }
                merged_close::close_merged_sessions(args.dry_run, &config.agent).await
            },
            || async {
                if daemon_startup {
                    return Ok(0);
                }
                settled_waits::check_all_waits(&sessions_dir, args.dry_run).await
            },
            // A session about to be closed must not be resumed by a redelivery.
            || {
                if daemon_startup {
                    return Ok(0);
                }
                undelivered_redelivery::spawn_recent(&sessions_dir, args.dry_run)
            },
            |warning| eprintln!("{warning}"),
        )
        .await;
    // A starting daemon does this in its first cycle, to wait on what it finds.
    if !daemon_startup {
        recover_sweep_pass(
            crit_sessions_dir().and_then(|crit_sessions| {
                leftover_processes::record(&sessions_dir, &crit_sessions, None, args.dry_run)
            }),
            "agent.sweep.leftover_processes_failed",
            "leftover process check failed",
            &mut |warning| eprintln!("{warning}"),
        );
    }
    let panes_released = if daemon_startup {
        0
    } else {
        recover_sweep_pass(
            pane_release::release(
                &sessions_dir,
                &pane_release::LivePaneHost,
                None,
                chrono::Utc::now(),
                args.dry_run,
            ),
            "agent.sweep.pane_release_failed",
            "paused pane release failed",
            &mut |warning| eprintln!("{warning}"),
        )
        .into_iter()
        .filter(|(_, outcome)| *outcome == pane_release::Outcome::Released)
        .count()
    };
    // A dry run counts the panes it would release.
    let (panes_released, panes_would_release) = if args.dry_run {
        (0, panes_released)
    } else {
        (panes_released, 0)
    };
    let agent_tmpdir_cleanup = recover_sweep_pass(
        tmpdir_cleanup::remove_stale_agent_tmpdirs(Path::new("/tmp"), &sessions_dir, args.dry_run),
        "agent.sweep.agent_tmpdir_cleanup_failed",
        "agent temporary directory cleanup failed",
        &mut |warning| eprintln!("{warning}"),
    );
    let bg_task_dir_cleanup = recover_sweep_pass(
        bg_task_dir_cleanup::remove_empty_bg_task_dirs(args.dry_run),
        "agent.sweep.bg_task_dir_cleanup_failed",
        "background task directory cleanup failed",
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
        waits_resumed,
        agent_tmpdirs_removed = agent_tmpdir_cleanup.removed,
        agent_tmpdirs_would_remove = agent_tmpdir_cleanup.would_remove,
        bg_task_dirs_removed = bg_task_dir_cleanup.removed,
        bg_task_dirs_would_remove = bg_task_dir_cleanup.would_remove,
        crit_links_cleared,
        review_markers_cleared,
        dead_sessions_paused,
        panes_released,
        panes_would_release,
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
        || waits_resumed > 0
        || agent_tmpdir_cleanup.removed > 0
        || bg_task_dir_cleanup.removed > 0
        || crit_links_cleared > 0
        || review_markers_cleared > 0
        || dead_sessions_paused > 0
        || panes_released > 0
        || deferred_stop_notifications > 0
        || args.dry_run
    {
        eprintln!(
            "[armyknife] agent sweep: scanned={} paused={} dead_sessions_paused={} panes_released={} panes_would_release={} codex_failed={} codex_interrupted={} codex_orphaned={} merged_closed={} waits_resumed={} agent_tmpdirs_removed={} agent_tmpdirs_would_remove={} bg_task_dirs_removed={} bg_task_dirs_would_remove={} crit_links_cleared={} review_markers_cleared={} redelivery_started={} deferred_stop_notifications={} signaled={} waiting={} active={} (timeout={})",
            report.scanned,
            report.paused,
            dead_sessions_paused,
            panes_released,
            panes_would_release,
            codex_updates.failed,
            codex_updates.interrupted,
            codex_updates.orphaned,
            merged_closed,
            waits_resumed,
            agent_tmpdir_cleanup.removed,
            agent_tmpdir_cleanup.would_remove,
            bg_task_dir_cleanup.removed,
            bg_task_dir_cleanup.would_remove,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PausePassMode {
    Skip,
    AutoPause,
    PausedReap,
}

async fn run_sweep_passes<P, C, M, Fut, S, WaitFut, R, W>(
    pause_pass_mode: PausePassMode,
    pause_pass: P,
    codex_status_pass: C,
    merged_close_pass: M,
    wait_check_pass: S,
    redelivery_pass: R,
    mut on_pass_failure: W,
) -> (
    SweepReport,
    codex_turn_status::CodexTurnUpdates,
    usize,
    usize,
    usize,
)
where
    P: FnOnce() -> Result<SweepReport>,
    C: FnOnce() -> Result<codex_turn_status::CodexTurnUpdates>,
    M: FnOnce() -> Fut,
    Fut: Future<Output = Result<usize>>,
    S: FnOnce() -> WaitFut,
    WaitFut: Future<Output = Result<usize>>,
    R: FnOnce() -> Result<usize>,
    W: FnMut(&str),
{
    let report = match pause_pass_mode {
        PausePassMode::Skip => SweepReport::default(),
        PausePassMode::AutoPause => recover_sweep_pass(
            pause_pass(),
            "agent.sweep.auto_pause_failed",
            "auto-pause failed",
            &mut on_pass_failure,
        ),
        PausePassMode::PausedReap => recover_sweep_pass(
            pause_pass(),
            "agent.sweep.paused_process_reap_failed",
            "paused-process reap failed",
            &mut on_pass_failure,
        ),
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
    let waits_resumed = recover_sweep_pass(
        wait_check_pass().await,
        "agent.sweep.wait_check_failed",
        "wait check failed",
        &mut on_pass_failure,
    );
    // Runs last so it sees the sessions the other passes signaled or closed.
    let redelivery_started = recover_sweep_pass(
        redelivery_pass(),
        "agent.sweep.redelivery_failed",
        "undelivered notification redelivery failed",
        &mut on_pass_failure,
    );
    (
        report,
        codex_updates,
        merged_closed,
        waits_resumed,
        redelivery_started,
    )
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

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::daemon_start_skips_pause_pass(PausePassMode::Skip, false, 0, 0, None)]
    #[case::paused_reap_with_auto_pause_disabled(PausePassMode::PausedReap, false, 1, 1, None)]
    #[case::auto_pause_failed(
        PausePassMode::AutoPause,
        true,
        1,
        0,
        Some(
            "[armyknife] agent sweep: auto-pause failed: failed to parse auto-pause timeout: invalid duration"
        )
    )]
    #[case::auto_pause_succeeded(PausePassMode::AutoPause, false, 1, 1, None)]
    #[tokio::test]
    async fn run_sweep_passes_continues_after_pause_pass_result(
        #[case] pause_pass_mode: PausePassMode,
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
            pause_pass_mode,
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
            || async { Ok(3) },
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
                    3,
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
                PausePassMode::Skip,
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
                || async { Ok(3) },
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
                    3,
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
                PausePassMode::Skip,
                || Ok(SweepReport::default()),
                || {
                    codex_status_calls.set(codex_status_calls.get() + 1);
                    Ok(codex_turn_status::CodexTurnUpdates::default())
                },
                || {
                    close_pass_calls.set(close_pass_calls.get() + 1);
                    async {
                        merged_close::close_merged_sessions_with_session_reader(
                            false,
                            &agent_config,
                            |_| {
                                Err(anyhow::anyhow!("database is locked")
                                    .context("opening session database"))
                            },
                        )
                        .await
                        .map(|check| check.closed)
                    }
                },
                || async { Ok(3) },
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
                    3,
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
            PausePassMode::AutoPause,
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
            || async {
                calls.borrow_mut().push("wait_check");
                Ok(3)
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
                    3,
                    0,
                ),
                vec![
                    "pause",
                    "codex_status",
                    "merged_close",
                    "wait_check",
                    "redelivery"
                ],
                vec![
                    "[armyknife] agent sweep: undelivered notification redelivery failed: fixture scan failure"
                        .to_string()
                ],
            ),
        );
    }
}
