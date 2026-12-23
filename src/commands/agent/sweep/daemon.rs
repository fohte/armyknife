//! The resident form of sweep. After one full pass at startup, it wakes only
//! when the session store changes, a deadline comes, a process a session waits
//! on exits, or an open pull request it follows changes, and looks only at the
//! sessions concerned.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::Instrument;

use super::super::bg_tasks;
use super::super::crit::daemon_registry::crit_sessions_dir;
use super::super::graceful_quit::GracefulQuitRequester;
use super::super::session_store_event::SessionStoreFileWatcher;
use super::super::signal::{LibcSignalSender, SignalSender};
use super::super::store;
use super::super::tmux_sync::{LiveTmuxStatusSyncer, TmuxStatusSyncer};
use super::pause::{self, PauseContext, RETRY_AFTER, SweepReport, after};
use super::schedule::Schedule;
use super::{SessionProbe, SweepArgs, codex_turn_status, deferred_stop, lock, recover_sweep_pass};
use crate::infra::github::GitHubClient;
use crate::infra::process::{exec_replace, process_start_time, wait_for_process_exit_event};
use crate::shared::config::{self, Config};
use crate::shared::executable_replacement::ReplacementWatch;
use crate::shared::log::short_run_id;
use crate::shared::run_journal;
use followups::{Dirs, Followups};

mod followups;
mod jobs;
mod subscriptions;

/// The hooks write the session store several times a second, and each wake has
/// a cost of its own, however few changes it takes in.
const STORE_CHANGE_WINDOW: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Event {
    StoreChanged,
    Exited(u32),
    ExitWatchFailed(u32),
    /// The pull request at this URL may have changed.
    CheckPullRequest(String),
    /// GitHub ended the subscription to the pull request at this URL, which the
    /// watch of this generation followed.
    SubscriptionEnded(String, u64),
    ExecutableReplaced,
}

struct Daemon {
    sessions_dir: PathBuf,
    config: Config,
    dry_run: bool,
    /// `None` when auto-pause is off.
    pause_timeout: Option<Duration>,
    /// Session store revision that `schedule` is up to date with.
    revision: i64,
    /// Set while the store may hold changes that `schedule` has not taken in.
    unread_changes: bool,
    schedule: Schedule,
    followups: Followups,
    /// Processes that have a thread waiting for their exit.
    watched: HashSet<u32>,
    events: mpsc::UnboundedSender<Event>,
}

pub(super) async fn run(args: &SweepArgs) -> Result<()> {
    let sessions_dir = store::sessions_dir()?;
    let (events, mut received) = mpsc::unbounded_channel();
    let startup = tracing::info_span!("agent.sweep", run_id = %short_run_id());
    // Before the wait for the lock and the startup pass, so that a replacement
    // during either is noticed.
    let executable = std::env::current_exe()?;
    startup.in_scope(|| report_replacement(&executable, events.clone()))?;
    let daemon_lock = lock::lock_daemon(&sessions_dir)
        .instrument(startup.clone())
        .await?;
    // Watching and reading the revision both precede the startup pass, so that
    // nothing written while it runs is missed.
    let store_events = events.clone();
    let _watcher = SessionStoreFileWatcher::start(&sessions_dir, move || {
        let _ = store_events.send(Event::StoreChanged);
    })?;
    let revision = store::session_store_revision_from(&sessions_dir)?;
    // As they are before the startup pass, so that whatever changes during it is
    // seen as a change.
    let records = store::all_session_rows_from(&sessions_dir)?;
    let listed_ids = store::list_all_sessions_from(&sessions_dir)?
        .into_iter()
        .map(|session| session.session_id)
        .collect::<HashSet<_>>();
    // The first cycle below does the pause pass, so that the schedule learns
    // what each session it evaluates is waiting for. It also does the merge
    // check, which subscribes, and the redelivery that has to follow it.
    super::run_once(args, true).await?;
    let dirs = Dirs {
        sessions: sessions_dir.clone(),
        bg_tasks: bg_tasks::tasks_dir()?,
        crit_sessions: crit_sessions_dir()?,
        tmp: PathBuf::from("/tmp"),
    };

    let config = config::load_config_or_default();
    let (auto_pause_on, value) = super::pause_setting(args, &config);
    let pause_timeout = if auto_pause_on {
        startup.in_scope(|| {
            recover_sweep_pass(
                super::parse_pause_timeout(value).map(Some),
                "agent.sweep.auto_pause_failed",
                "auto-pause failed",
                &mut |warning| eprintln!("{warning}"),
            )
        })
    } else {
        None
    };
    let mut daemon = Daemon {
        sessions_dir,
        config,
        dry_run: args.dry_run,
        pause_timeout,
        revision,
        // The startup pass can change the status of a session, which calls for a
        // merge check that has to come before any redelivery to it.
        unread_changes: true,
        schedule: Schedule::default(),
        followups: Followups::new(dirs, args.dry_run, events.clone()),
        watched: HashSet::new(),
        events,
    };
    for session in records {
        let listed = listed_ids.contains(&session.session_id);
        daemon.followups.restore(&session, listed, Utc::now());
    }
    for session in store::list_all_sessions_from(&daemon.sessions_dir)? {
        daemon
            .schedule
            .observe(session, Utc::now(), daemon.pause_timeout);
    }
    startup.in_scope(|| {
        tracing::info!(event = "agent.sweep.daemon_started", dry_run = args.dry_run);
    });
    // Before the first wake, which subscribes anew.
    if !args.dry_run {
        subscriptions::delete_leftovers(&daemon.sessions_dir, GitHubClient::get)
            .instrument(startup)
            .await;
    }

    let mut woken_by = Vec::new();
    loop {
        // No failure of a pass may end the daemon: a restart would lose its
        // schedule and retry counts.
        let wake_at = match lock::lock_pass(&daemon.sessions_dir).await {
            Ok(_pass_lock) => {
                let wake_at = daemon.wake(&woken_by).await;
                woken_by.clear();
                wake_at
            }
            // `woken_by` is kept for the next attempt.
            Err(error) => {
                tracing::info_span!("agent.sweep", run_id = %short_run_id()).in_scope(|| {
                    tracing::warn!(
                        event = "agent.sweep.lock_failed",
                        error = %format!("{error:#}"),
                    );
                });
                after(Utc::now(), RETRY_AFTER)
            }
        };
        woken_by.extend(next_events(&mut received, wake_at).await);
        // Here, between passes, so that none is cut off.
        if woken_by.contains(&Event::ExecutableReplaced) {
            let span = tracing::info_span!("agent.sweep", run_id = %short_run_id());
            span.in_scope(|| tracing::info!(event = "agent.sweep.executable_replaced"));
            run_journal::record_exec_handoff();
            // The new daemon takes this lock, and exec alone would leave it held
            // while a child that has not exec'd yet shares the file.
            drop(daemon_lock);
            let error = exec_replace(&executable, std::env::args_os().skip(1));
            span.in_scope(|| tracing::warn!(event = "agent.sweep.restart_failed", %error));
            return Err(error).context("restarting as the replaced executable");
        }
    }
}

/// Waits until there is a reason to wake, and returns the events received by
/// then, which are none when `wake_at` came first. Store changes are gathered
/// for up to `STORE_CHANGE_WINDOW`; `wake_at` or any other event ends the wait
/// at once.
async fn next_events(
    received: &mut mpsc::UnboundedReceiver<Event>,
    wake_at: Option<DateTime<Utc>>,
) -> Vec<Event> {
    // shortcut: this timer stops while the machine sleeps, so a deadline can be
    // acted on late; wait on a wall-clock timer if that starts to matter.
    let deadline =
        wake_at.map(|at| Instant::now() + (at - Utc::now()).to_std().unwrap_or_default());
    let mut until = deadline;
    let mut events = Vec::new();
    loop {
        let event = match until {
            Some(until) => tokio::time::timeout_at(until, received.recv())
                .await
                .ok()
                .flatten(),
            // The daemon holds a sender, so the channel never closes.
            None => received.recv().await,
        };
        let Some(event) = event else { break };
        let store_changed = event == Event::StoreChanged;
        events.push(event);
        if !store_changed {
            break;
        }
        if events.len() == 1 {
            let window_end = Instant::now() + STORE_CHANGE_WINDOW;
            until = Some(deadline.map_or(window_end, |deadline| deadline.min(window_end)));
        }
    }
    events.extend(std::iter::from_fn(|| received.try_recv().ok()));
    events
}

/// Sends `Event::ExecutableReplaced` once the file at `executable` is replaced,
/// unless it cannot be watched.
fn report_replacement(executable: &Path, events: mpsc::UnboundedSender<Event>) -> Result<()> {
    let mut replacement = ReplacementWatch::start(executable)?;
    tokio::spawn(
        async move {
            replacement.replaced().await;
            let _ = events.send(Event::ExecutableReplaced);
        }
        .in_current_span(),
    );
    Ok(())
}

/// Marks the Codex sessions among `ids` whose turn failed or was interrupted.
fn check_codex_turns(sessions_dir: &Path, dry_run: bool, config: &Config, ids: &[String]) {
    recover_sweep_pass(
        codex_turn_status::mark_finished_codex_sessions(
            sessions_dir,
            &LiveTmuxStatusSyncer,
            dry_run,
            super::orphan_timeout(config),
            &config.agent,
            Some(ids),
        ),
        "agent.sweep.codex_status_failed",
        "Codex status failed",
        &mut |warning| eprintln!("{warning}"),
    );
}

impl Daemon {
    /// Takes in what happened and acts on whatever is due, with the pass lock
    /// held. Returns when to wake again if nothing happens before then.
    async fn wake(&mut self, events: &[Event]) -> Option<DateTime<Utc>> {
        let span = tracing::info_span!("agent.sweep", run_id = %short_run_id());
        async {
            let now = Utc::now();
            let mut exited = Vec::new();
            for event in events {
                match event {
                    Event::StoreChanged => self.unread_changes = true,
                    &Event::Exited(pid) => {
                        self.watched.remove(&pid);
                        self.schedule.stop_awaiting(pid, Some(now));
                        self.followups.exited(pid, now);
                        exited.push(pid);
                    }
                    &Event::ExitWatchFailed(pid) => {
                        self.watched.remove(&pid);
                        self.schedule.stop_awaiting(pid, after(now, RETRY_AFTER));
                        self.followups.stop_awaiting(pid, after(now, RETRY_AFTER));
                    }
                    Event::CheckPullRequest(url) => self.followups.check_pull_request(url, now),
                    &Event::SubscriptionEnded(ref url, generation) => {
                        self.followups.subscription_ended(url, generation, now);
                    }
                    // `run` acts on it before it gets here.
                    Event::ExecutableReplaced => {}
                }
            }
            let mut read_again_at = None;
            if self.unread_changes
                && let Err(error) = self.read_changes(now)
            {
                tracing::warn!(
                    event = "agent.sweep.sessions_read_failed",
                    error = %format!("{error:#}"),
                );
                read_again_at = after(now, RETRY_AFTER);
            }
            self.check_codex(now);
            self.followups.pause_dead_sessions(now, &self.config);
            let start_times = self.pause_due(now);
            self.followups.run_due(now, &exited, &self.config).await;
            self.watch_exits(now, &exited, &start_times);
            let deferred_due = self.notify_deferred_stops(now);
            self.schedule
                .next_deadline()
                .into_iter()
                .chain(self.followups.next_deadline())
                .chain(deferred_due)
                .chain(read_again_at)
                .min()
        }
        .instrument(span)
        .await
    }

    fn read_changes(&mut self, now: DateTime<Utc>) -> Result<()> {
        let changes = store::session_changes_since(&self.sessions_dir, self.revision)?;
        for session in changes.changed_sessions {
            // A session replaced by a rewind is not listed, so it is not swept
            // either.
            let current_id =
                store::resolve_current_session_id_from(&self.sessions_dir, &session.session_id)?;
            let current = current_id == session.session_id;
            let listed = current && session.archived_at.is_none();
            self.followups.observe(&session, listed, now);
            if session.status != super::super::types::SessionStatus::Paused {
                super::paused_reap_grace::clear(&self.sessions_dir, &session.session_id)?;
            }
            if current {
                self.schedule.observe(session, now, self.pause_timeout);
            } else {
                self.schedule.remove(&session.session_id);
            }
        }
        for session_id in self.schedule.retain(&changes.existing_session_ids) {
            super::paused_reap_grace::clear(&self.sessions_dir, &session_id)?;
        }
        self.followups.retain(&changes.existing_session_ids, now);
        self.revision = changes.revision;
        self.unread_changes = false;
        Ok(())
    }

    fn check_codex(&mut self, now: DateTime<Utc>) {
        let due = self.schedule.take_due_codex(now);
        if due.is_empty() {
            return;
        }
        check_codex_turns(&self.sessions_dir, self.dry_run, &self.config, &due);
    }

    /// Returns the start times of the processes that the evaluated sessions now
    /// wait for.
    fn pause_due(&mut self, now: DateTime<Utc>) -> HashMap<u32, String> {
        let due = self.schedule.take_due_pause(now);
        if due.is_empty() {
            return HashMap::new();
        }
        let evaluated = super::with_live_probe(self.dry_run, |probe| {
            self.evaluate_due_pause_sessions(
                now,
                &due,
                &LibcSignalSender,
                probe,
                &LiveTmuxStatusSyncer,
            )
        });
        match evaluated {
            Ok(start_times) => start_times,
            Err(error) => {
                self.retry_if_not_evaluated(Err(error), &due, now);
                HashMap::new()
            }
        }
    }

    fn evaluate_due_pause_sessions<S, P, T>(
        &mut self,
        now: DateTime<Utc>,
        due: &[String],
        sender: &S,
        probe: &P,
        syncer: &T,
    ) -> Result<HashMap<u32, String>>
    where
        S: SignalSender + GracefulQuitRequester,
        P: SessionProbe,
        T: TmuxStatusSyncer,
    {
        let mut start_times = HashMap::new();
        let ctx = PauseContext {
            sessions_dir: &self.sessions_dir,
            stopped_timeout: self.pause_timeout,
            sender,
            probe,
            syncer,
            dry_run: self.dry_run,
        };
        for session_id in due {
            match pause::evaluate(&ctx, session_id, now, &mut SweepReport::default()) {
                Ok(evaluation) => {
                    // Read right after the pid was resolved, so that the wait
                    // does not take a process that reuses it.
                    if let Some(pid) = evaluation.as_ref().and_then(|found| found.wait.exit)
                        && let Some(start_time) = process_start_time(pid)
                    {
                        start_times.insert(pid, start_time);
                    }
                    self.schedule.evaluated(session_id, evaluation);
                }
                Err(error) => {
                    let failure_event = if self.pause_timeout.is_some() {
                        "agent.sweep.auto_pause_failed"
                    } else {
                        "agent.sweep.paused_process_reap_failed"
                    };
                    tracing::warn!(
                        event = failure_event,
                        session = %session_id,
                        error = %format!("{error:#}"),
                    );
                    self.schedule.retry_pause(session_id, now);
                }
            }
        }
        Ok(start_times)
    }

    /// Taking `due` cleared their deadlines, so they are set again when none of
    /// them could be evaluated.
    fn retry_if_not_evaluated(
        &mut self,
        evaluated: Result<()>,
        due: &[String],
        now: DateTime<Utc>,
    ) {
        if let Err(error) = evaluated {
            let failure_event = if self.pause_timeout.is_some() {
                "agent.sweep.auto_pause_failed"
            } else {
                "agent.sweep.paused_process_reap_failed"
            };
            tracing::warn!(
                event = failure_event,
                error = %format!("{error:#}"),
            );
            for session_id in due {
                self.schedule.retry_pause(session_id, now);
            }
        }
    }

    fn watch_exits(
        &mut self,
        now: DateTime<Utc>,
        just_exited: &[u32],
        start_times: &HashMap<u32, String>,
    ) {
        let awaited = self
            .schedule
            .awaited_exits()
            .chain(self.followups.awaited_exits())
            .collect::<BTreeSet<_>>();
        for pid in awaited {
            // A process just reported gone that still resolves would be
            // reported again at once, so it is looked at again later instead.
            if just_exited.contains(&pid) {
                self.schedule.stop_awaiting(pid, after(now, RETRY_AFTER));
                self.followups.stop_awaiting(pid, after(now, RETRY_AFTER));
                continue;
            }
            if !self.watched.insert(pid) {
                continue;
            }
            let start_time = start_times
                .get(&pid)
                .cloned()
                .or_else(|| process_start_time(pid));
            let events = self.events.clone();
            let span = tracing::Span::current();
            thread::spawn(move || {
                let _span = span.entered();
                let event = match wait_for_process_exit_event(pid, start_time.as_deref(), None) {
                    Ok(_) => Event::Exited(pid),
                    Err(error) => {
                        tracing::warn!(
                            event = "agent.sweep.exit_watch_failed",
                            pid,
                            error = %error,
                        );
                        Event::ExitWatchFailed(pid)
                    }
                };
                let _ = events.send(event);
            });
        }
    }

    /// Sends the deferred-stop notifications that matured, and returns when the
    /// next one does.
    fn notify_deferred_stops(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let template = self.config.agent.unreported_stop_notification.as_deref()?;
        if self.dry_run {
            return None;
        }
        let next_due = deferred_stop::next_due(&self.sessions_dir).and_then(|due| {
            if due.is_none_or(|due| due > now) {
                return Ok(due);
            }
            deferred_stop::notify_ready(&self.sessions_dir, Some(template), false)?;
            deferred_stop::next_due(&self.sessions_dir)
        });
        match next_due {
            // One that is still due could not be taken; do not spin on it.
            Ok(due) => due.and_then(|due| {
                if due > now {
                    Some(due)
                } else {
                    after(now, RETRY_AFTER)
                }
            }),
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.deferred_unreported_stop_failed",
                    error = %format!("{error:#}"),
                );
                after(now, RETRY_AFTER)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fs;
    use std::path::Path;

    use chrono::{TimeDelta, TimeZone};
    use rstest::rstest;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::signal::test_support::RecordingSender;
    use crate::commands::agent::store::{
        delete_session_from_with_storage, save_rewind_sessions, save_session_to,
    };
    use crate::commands::agent::sweep::pause::{Evaluation, Wait};
    use crate::commands::agent::test_support::deferred_stop_delegate;
    use crate::commands::agent::types::{Session, SessionStatus};
    use crate::infra::process::ProcessStartInfo;
    use crate::shared::active_session::{DraftObservation, DraftProbe};
    use crate::shared::testing::{ExecutableReplacement, executable_replacement};

    fn stopped(session_id: &str) -> Session {
        Session {
            session_id: session_id.to_string(),
            ..deferred_stop_delegate()
        }
    }

    fn daemon(sessions_dir: &Path) -> (Daemon, mpsc::UnboundedReceiver<Event>) {
        let (events, received) = mpsc::unbounded_channel();
        let dirs = Dirs {
            sessions: sessions_dir.to_path_buf(),
            bg_tasks: sessions_dir.join("bg-tasks"),
            crit_sessions: sessions_dir.join("crit-sessions"),
            tmp: sessions_dir.join("tmp"),
        };
        let daemon = Daemon {
            sessions_dir: sessions_dir.to_path_buf(),
            config: Config::default(),
            dry_run: false,
            pause_timeout: Some(Duration::from_secs(30 * 60)),
            revision: 0,
            unread_changes: false,
            schedule: Schedule::default(),
            followups: Followups::new(dirs, false, events.clone()),
            watched: HashSet::new(),
            events,
        };
        (daemon, received)
    }

    /// Leaves one session waiting for `pid` to exit.
    fn wait_for_exit_of(daemon: &mut Daemon, pid: u32) {
        let session = stopped("fixture-waiting");
        daemon
            .schedule
            .observe(session.clone(), Utc::now(), daemon.pause_timeout);
        daemon.schedule.evaluated(
            "fixture-waiting",
            Some(Evaluation {
                session,
                wait: Wait {
                    at: None,
                    exit: Some(pid),
                },
            }),
        );
    }

    /// Whole minutes from `start`, to compare times taken from the clock.
    fn minutes_from(start: DateTime<Utc>, at: Option<DateTime<Utc>>) -> Option<i64> {
        at.map(|at| (at - start).num_minutes())
    }

    struct PausedProcessProbe {
        pids: Option<Vec<u32>>,
        process_started_at: HashMap<u32, DateTime<Utc>>,
    }

    impl DraftProbe for PausedProcessProbe {
        fn draft_observed_at(
            &self,
            _session: &Session,
            _now: DateTime<Utc>,
        ) -> Option<DateTime<Utc>> {
            None
        }

        fn observe_draft(&self, _session: &Session, _now: DateTime<Utc>) -> DraftObservation {
            DraftObservation {
                observed_at: None,
                codex_process_running: None,
            }
        }
    }

    impl SessionProbe for PausedProcessProbe {
        fn resolve_pid(&self, _session: &Session) -> Result<Option<u32>> {
            Ok(self.pids.as_ref().and_then(|pids| pids.first().copied()))
        }

        fn resolve_pids_for_paused(&self, _session: &Session) -> Result<Option<Vec<u32>>> {
            Ok(self.pids.clone())
        }

        fn process_started_at(&self, pid: u32) -> Option<DateTime<Utc>> {
            self.process_started_at.get(&pid).copied()
        }

        fn process_start_info(&self, pid: u32) -> Option<ProcessStartInfo> {
            self.process_started_at(pid)
                .map(|started_at| ProcessStartInfo {
                    token: format!("fixture:{pid}"),
                    started_at,
                })
        }

        fn process_start_info_matches(&self, pid: u32, expected_token: &str) -> bool {
            self.process_started_at.contains_key(&pid) && expected_token == format!("fixture:{pid}")
        }
    }

    #[rstest]
    #[tokio::test]
    async fn reports_the_replacement_of_its_executable(
        executable_replacement: ExecutableReplacement,
    ) {
        let ExecutableReplacement {
            directory: _directory,
            executable,
            replacement,
            ..
        } = executable_replacement;
        let (events, mut received) = mpsc::unbounded_channel();

        report_replacement(&executable, events).expect("watch the executable");
        fs::rename(&replacement, &executable).expect("replace the executable");
        let event = tokio::time::timeout(Duration::from_secs(10), received.recv()).await;

        assert_eq!(event.ok().flatten(), Some(Event::ExecutableReplaced));
    }

    #[rstest]
    #[case::only_store_changes(None, None, vec![Event::StoreChanged; 4], 5)]
    #[case::deadline_during_the_window(Some(2), None, vec![Event::StoreChanged; 2], 2)]
    #[case::deadline_after_the_window(Some(60), None, vec![Event::StoreChanged; 4], 5)]
    #[case::other_event_during_the_window(
        None,
        Some(Event::Exited(4242)),
        vec![Event::StoreChanged, Event::Exited(4242)],
        1
    )]
    #[tokio::test(start_paused = true)]
    async fn gathers_a_burst_of_store_changes_into_one_wake(
        #[case] deadline_secs: Option<i64>,
        #[case] other: Option<Event>,
        #[case] expected: Vec<Event>,
        #[case] expected_secs: u64,
    ) {
        let (events, mut received) = mpsc::unbounded_channel();
        let start = Instant::now();
        let wake_at = deadline_secs.map(|secs| Utc::now() + chrono::Duration::seconds(secs));
        // The sender is returned to keep the channel open, as the daemon does.
        let _sender = tokio::spawn(async move {
            let _ = events.send(Event::StoreChanged);
            if let Some(other) = other {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let _ = events.send(other);
            } else {
                for _ in 0..3 {
                    tokio::time::sleep(Duration::from_millis(1500)).await;
                    let _ = events.send(Event::StoreChanged);
                }
            }
            events
        });

        let woken_by = next_events(&mut received, wake_at).await;

        // Rounded, as the deadline is taken from the wall clock, which is not
        // paused.
        let secs = start.elapsed().as_secs_f64().round() as u64;
        assert_eq!((woken_by, secs), (expected, expected_secs));
    }

    #[rstest]
    #[case::exit(Event::Exited(4242))]
    #[case::exit_watch_failure(Event::ExitWatchFailed(4242))]
    #[case::pull_request(Event::CheckPullRequest("https://example.com/pr/1".to_string()))]
    #[case::subscription_end(Event::SubscriptionEnded("https://example.com/pr/1".to_string(), 1))]
    #[case::replacement(Event::ExecutableReplaced)]
    #[tokio::test(start_paused = true)]
    async fn does_not_hold_back_an_event_that_is_not_a_store_change(#[case] event: Event) {
        let (events, mut received) = mpsc::unbounded_channel();
        events.send(event.clone()).expect("send event");
        let start = Instant::now();

        let woken_by = next_events(&mut received, None).await;

        assert_eq!((woken_by, start.elapsed()), (vec![event], Duration::ZERO));
    }

    #[rstest]
    fn exits_awaited_by_the_other_passes_are_watched_too() {
        let directory = TempDir::new().expect("temp dir");
        let (mut daemon, _received) = daemon(directory.path());
        let pid = std::process::id();
        // Signaled, so that restoring it schedules no redelivery of its own.
        let paused = Session {
            status: SessionStatus::Paused,
            sweep_signaled: true,
            ..stopped("fixture-waiting")
        };
        let now = Utc::now();
        let task_dir = directory
            .path()
            .join("bg-tasks")
            .join(crate::shared::hex::encode(b"fixture-waiting"));
        fs::create_dir_all(&task_dir).expect("create task dir");
        fs::write(
            task_dir.join("fixture-task.pending"),
            json!({ "worker_pid": pid }).to_string(),
        )
        .expect("write marker");
        daemon.followups.restore(&paused, true, now);

        // As just reported gone, the pid is put off instead of waited on.
        daemon.watch_exits(now, &[pid], &HashMap::new());

        assert_eq!(
            (daemon.followups.next_deadline(), daemon.watched),
            (after(now, RETRY_AFTER), HashSet::new()),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn looks_again_later_when_a_process_cannot_be_watched() {
        let directory = TempDir::new().expect("temp dir");
        let (mut daemon, mut received) = daemon(directory.path());
        // No process can have this pid, so waiting for it fails.
        wait_for_exit_of(&mut daemon, u32::MAX);
        let start = Utc::now();

        daemon.watch_exits(start, &[], &HashMap::new());
        let failed = received.recv().await;
        let wake_at = daemon.wake(failed.as_slice()).await;

        assert_eq!(
            (failed, minutes_from(start, wake_at), daemon.watched),
            (
                Some(Event::ExitWatchFailed(u32::MAX)),
                Some(5),
                HashSet::new()
            ),
        );
    }

    #[rstest]
    fn looks_again_later_at_a_process_that_still_resolves_after_exiting() {
        let directory = TempDir::new().expect("temp dir");
        let (mut daemon, _) = daemon(directory.path());
        wait_for_exit_of(&mut daemon, 4242);
        let now = Utc::now();

        daemon.watch_exits(now, &[4242], &HashMap::new());

        assert_eq!(
            (daemon.schedule.next_deadline(), daemon.watched),
            (after(now, RETRY_AFTER), HashSet::new()),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn treats_a_reused_pid_as_exited() {
        let directory = TempDir::new().expect("temp dir");
        let (mut daemon, mut received) = daemon(directory.path());
        // This process stands in for one that took the pid over.
        let pid = std::process::id();
        wait_for_exit_of(&mut daemon, pid);
        let start_times = HashMap::from([(pid, "earlier-process".to_string())]);

        daemon.watch_exits(Utc::now(), &[], &start_times);
        // Waiting for this process to exit would never end.
        let event = tokio::time::timeout(Duration::from_secs(10), received.recv()).await;

        assert_eq!(event.ok().flatten(), Some(Event::Exited(pid)));
    }

    #[rstest]
    fn keeps_the_deadlines_of_sessions_that_could_not_be_evaluated() {
        let directory = TempDir::new().expect("temp dir");
        let (mut daemon, _) = daemon(directory.path());
        let now = Utc.with_ymd_and_hms(2100, 1, 1, 0, 0, 0).unwrap();
        daemon
            .schedule
            .observe(stopped("fixture-waiting"), now, daemon.pause_timeout);
        let due = daemon.schedule.take_due_pause(now);

        daemon.retry_if_not_evaluated(Err(anyhow::anyhow!("no probe")), &due, now);

        assert_eq!(
            (due, daemon.schedule.next_deadline()),
            (vec!["fixture-waiting".to_string()], after(now, RETRY_AFTER)),
        );
    }

    #[rstest]
    fn rediscovers_a_paused_process_that_appears_after_a_daemon_evaluation() {
        let directory = TempDir::new().expect("temp dir");
        let now = Utc.with_ymd_and_hms(2100, 1, 1, 0, 0, 0).unwrap();
        let session_id = "fixture-late-paused-process";
        let mut session = stopped(session_id);
        session.status = SessionStatus::Paused;
        session.updated_at = now;
        session.tmux_info = None;
        save_session_to(directory.path(), &session).expect("save paused session");
        let (mut daemon, _) = daemon(directory.path());
        daemon.schedule.observe(session, now, None);
        let sender = RecordingSender::default();
        let syncer =
            crate::commands::agent::tmux_sync::test_support::RecordingTmuxStatusSyncer::default();
        let absent_process = PausedProcessProbe {
            pids: None,
            process_started_at: HashMap::new(),
        };
        let first_due = daemon.schedule.take_due_pause(now);
        daemon
            .evaluate_due_pause_sessions(now, &first_due, &sender, &absent_process, &syncer)
            .expect("evaluate before process appears");
        let first_deadline = daemon.schedule.next_deadline();

        let appeared_at = now + TimeDelta::minutes(5);
        let appeared_process = PausedProcessProbe {
            pids: Some(vec![4242]),
            process_started_at: HashMap::from([(4242, appeared_at)]),
        };
        let appeared_due = daemon.schedule.take_due_pause(appeared_at);
        daemon
            .evaluate_due_pause_sessions(
                appeared_at,
                &appeared_due,
                &sender,
                &appeared_process,
                &syncer,
            )
            .expect("evaluate after process appears");
        let grace_deadline = daemon.schedule.next_deadline();

        let signal_at = appeared_at + TimeDelta::minutes(5);
        let signal_due = daemon.schedule.take_due_pause(signal_at);
        daemon
            .evaluate_due_pause_sessions(
                signal_at,
                &signal_due,
                &sender,
                &appeared_process,
                &syncer,
            )
            .expect("signal process after grace");
        let stored = store::load_session_from(directory.path(), session_id)
            .expect("load session")
            .expect("session exists");

        assert_eq!(
            (
                first_due,
                first_deadline,
                appeared_due,
                grace_deadline,
                signal_due,
                stored.sweep_signaled,
                sender.calls.borrow().clone(),
            ),
            (
                vec![session_id.to_string()],
                after(now, RETRY_AFTER),
                vec![session_id.to_string()],
                after(appeared_at, RETRY_AFTER),
                vec![session_id.to_string()],
                true,
                vec![(4242, libc::SIGTERM)],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn reads_the_changes_again_later_when_the_store_cannot_be_read() {
        let directory = TempDir::new().expect("temp dir");
        let sessions_dir = directory.path().join("not-a-directory");
        fs::write(&sessions_dir, "").expect("write file");
        let (mut daemon, _) = daemon(&sessions_dir);
        let start = Utc::now();

        let wake_at = daemon.wake(&[Event::StoreChanged]).await;

        assert_eq!(
            (minutes_from(start, wake_at), daemon.unread_changes),
            (Some(5), true),
        );
    }

    #[rstest]
    fn schedules_only_the_sessions_that_are_still_current() {
        let directory = TempDir::new().expect("temp dir");
        let sessions_dir = directory.path();
        for session_id in ["fixture-deleted", "fixture-kept", "fixture-rewound"] {
            save_session_to(sessions_dir, &stopped(session_id)).expect("save session");
        }
        let (mut daemon, _) = daemon(sessions_dir);
        daemon.read_changes(Utc::now()).expect("read sessions");

        save_rewind_sessions(
            sessions_dir,
            &Session {
                status: SessionStatus::Ended,
                ..stopped("fixture-rewound")
            },
            &stopped("fixture-forked"),
        )
        .expect("rewind session");
        // A late hook can write the replaced session again.
        save_session_to(sessions_dir, &stopped("fixture-rewound")).expect("save session");
        delete_session_from_with_storage(sessions_dir, "fixture-deleted", None)
            .expect("delete session");
        daemon.read_changes(Utc::now()).expect("read changes");

        let far_future = Utc.with_ymd_and_hms(2100, 1, 1, 0, 0, 0).unwrap();
        assert_eq!(
            (daemon.schedule.take_due_pause(far_future), daemon.revision),
            (
                vec!["fixture-forked".to_string(), "fixture-kept".to_string()],
                store::session_store_revision_from(sessions_dir).expect("read revision"),
            ),
        );
    }
}
