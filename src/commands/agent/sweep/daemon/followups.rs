//! The passes other than auto-pause and the Codex turn check, each run on the
//! sessions that a record change or a process exit concerns.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;

use super::super::dead_sessions::{self, Liveness};
use super::super::pause::{RETRY_AFTER, after};
use super::super::{
    configured_pause_timeout, crit_cleanup, leftover_processes, review_marker_cleanup,
    settled_waits, tmpdir_cleanup, undelivered_redelivery, with_live_probe,
};
use super::jobs::{Jobs, Pass};
use super::subscriptions::Subscriptions;
use super::{Event, check_codex_turns};
use crate::commands::agent::bg;
use crate::commands::agent::bg_tasks;
use crate::commands::agent::crit::daemon_registry::live_crit_pids_for_ports;
use crate::commands::agent::store;
use crate::commands::agent::types::{AgentStatus, Session, SessionStatus};
use crate::infra::process::is_process_alive;
use crate::shared::config::Config;
use crate::shared::human_in_the_loop::review_marker_holders;

mod pull_requests;
mod wait_checks;

/// Whatever ran a process can record how it ended only after it is gone.
const EXIT_GRACE: Duration = Duration::from_secs(60);

/// Where the passes read and remove.
pub(super) struct Dirs {
    pub sessions: PathBuf,
    pub bg_tasks: PathBuf,
    pub crit_sessions: PathBuf,
    pub undelivered: PathBuf,
    pub tmp: PathBuf,
}

/// What of a session decides which passes a change to it calls for. An unlisted
/// session still has `unheld_reviews`, as review markers are cleared even for it.
struct Seen {
    status: SessionStatus,
    /// The pane of the process the session claims to have.
    pane: Option<String>,
    /// Stopped or paused with no background task left.
    idle: bool,
    redeliverable: bool,
    /// The recently saved messages not yet delivered to it.
    undelivered: BTreeSet<String>,
    link_ports: HashSet<u16>,
    unheld_reviews: BTreeSet<String>,
    /// Background tasks are recorded, but none has a process.
    orphaned_tasks: bool,
    /// The status it is stopped on while waiting for something to settle.
    wait: Option<AgentStatus>,
}

pub(super) struct Followups {
    dirs: Dirs,
    dry_run: bool,
    seen: HashMap<String, Seen>,
    jobs: Jobs,
    subscriptions: Subscriptions,
    /// How many merge checks in a row could not look at each session.
    failed_checks: HashMap<String, u32>,
    asked_to_end: leftover_processes::Asked,
}

impl Followups {
    pub(super) fn new(dirs: Dirs, dry_run: bool, events: mpsc::UnboundedSender<Event>) -> Self {
        Self {
            subscriptions: Subscriptions::new(dirs.sessions.clone(), events),
            dirs,
            dry_run,
            seen: HashMap::new(),
            jobs: Jobs::default(),
            failed_checks: HashMap::new(),
            asked_to_end: Default::default(),
        }
    }

    /// Takes in a session as it was before the startup pass, and schedules what
    /// that pass leaves to do for it: learning which processes to wait on, the
    /// merge check, the wait check and redelivery.
    pub(super) fn restore(&mut self, session: &Session, listed: bool, now: DateTime<Utc>) {
        let seen = self.look(session, listed);
        for (pass, concerned) in [
            (Pass::DeadSession, seen.pane.is_some()),
            (Pass::MergedClose, seen.idle),
            (Pass::WaitCheck, seen.wait.is_some()),
            (
                Pass::LeftoverProcesses,
                seen.status == SessionStatus::Paused,
            ),
            (Pass::Redelivery, seen.redeliverable),
        ] {
            if concerned {
                self.jobs.run_at(pass, &session.session_id, Some(now));
            }
        }
        self.seen.insert(session.session_id.clone(), seen);
    }

    /// Takes in a changed session. `listed` is false for one that is archived or
    /// was replaced by a rewind.
    pub(super) fn observe(&mut self, session: &Session, listed: bool, now: DateTime<Utc>) {
        let id = session.session_id.as_str();
        let seen = self.look(session, listed);
        let before = self.seen.get(id);

        if seen.status == SessionStatus::Ended
            && !before.is_some_and(|before| before.status == SessionStatus::Ended)
        {
            // Its processes can still be writing there as they exit.
            self.jobs.run_at(Pass::Tmpdir, id, after(now, EXIT_GRACE));
        }
        if seen
            .unheld_reviews
            .iter()
            .any(|review| !before.is_some_and(|before| before.unheld_reviews.contains(review)))
        {
            self.jobs.run_at(Pass::ReviewMarkers, id, Some(now));
        }
        if seen
            .link_ports
            .iter()
            .any(|port| !before.is_some_and(|before| before.link_ports.contains(port)))
        {
            // The server behind a new link may not listen yet.
            self.jobs
                .reschedule(Pass::CritLinks, id, after(now, RETRY_AFTER));
        }
        if seen.idle && !before.is_some_and(|before| before.idle && before.status == seen.status) {
            self.jobs.run_at(Pass::MergedClose, id, Some(now));
        }
        if !seen.idle {
            self.subscriptions
                .unwatch_except(Pass::MergedClose, id, &[]);
        }
        if seen.wait.is_none() {
            self.jobs.forget(Pass::WaitCheck, id);
            self.subscriptions.unwatch_except(Pass::WaitCheck, id, &[]);
        } else if !before.is_some_and(|before| before.wait == seen.wait) {
            self.jobs.run_at(Pass::WaitCheck, id, Some(now));
        }
        let paused = seen.status == SessionStatus::Paused;
        let was_paused = before.is_some_and(|before| before.status == SessionStatus::Paused);
        if paused && !was_paused {
            // Processes that are still exiting are not left over.
            self.jobs
                .reschedule(Pass::LeftoverProcesses, id, after(now, EXIT_GRACE));
        } else if !paused && was_paused {
            self.jobs.forget(Pass::LeftoverProcesses, id);
        }
        let can_now_receive = seen.redeliverable
            && !before.is_some_and(|before| before.redeliverable && before.status == seen.status);
        let lost_tasks = seen.orphaned_tasks && !before.is_some_and(|before| before.orphaned_tasks);
        // Only a message not seen before: the record also changes while one is
        // being redelivered.
        let new_message = seen
            .undelivered
            .iter()
            .any(|message| !before.is_some_and(|before| before.undelivered.contains(message)));
        if can_now_receive || lost_tasks || new_message {
            self.jobs.run_at(Pass::Redelivery, id, Some(now));
        }
        if seen.pane.is_none() {
            self.jobs.forget(Pass::DeadSession, id);
        } else if !before.is_some_and(|before| before.pane == seen.pane)
            || !self.jobs.contains(Pass::DeadSession, id)
        {
            self.jobs.run_at(Pass::DeadSession, id, Some(now));
        }
        if !listed {
            for pass in [Pass::CritLinks, Pass::MergedClose, Pass::Redelivery] {
                self.jobs.forget(pass, id);
            }
        }
        self.seen.insert(id.to_string(), seen);
    }

    /// Drops the sessions whose record is gone, leaving only their temporary
    /// directory to clean up.
    pub(super) fn retain(&mut self, existing: &HashSet<String>, now: DateTime<Utc>) {
        let Self {
            seen,
            jobs,
            subscriptions,
            failed_checks,
            ..
        } = self;
        seen.retain(|id, _| {
            let kept = existing.contains(id);
            if !kept {
                failed_checks.remove(id);
                subscriptions.unwatch_except(Pass::MergedClose, id, &[]);
                subscriptions.unwatch_except(Pass::WaitCheck, id, &[]);
                jobs.forget_session(id);
                jobs.run_at(Pass::Tmpdir, id, Some(now));
            }
            kept
        });
    }

    pub(super) fn exited(&mut self, pid: u32, now: DateTime<Utc>) {
        // Redelivery is the pass that awaits background task processes.
        let task_sessions = self.jobs.awaiting(Pass::Redelivery, pid);
        self.jobs.stop_awaiting(pid, |pass| match pass {
            Pass::DeadSession => after(now, EXIT_GRACE),
            _ => Some(now),
        });
        // A task can end, leaving its session idle, with no record changing.
        for session in self.load(Pass::Redelivery, &task_sessions, now) {
            self.observe(&session, true, now);
        }
    }

    /// Looks again at `at` instead of when `pid` exits.
    pub(super) fn stop_awaiting(&mut self, pid: u32, at: Option<DateTime<Utc>>) {
        self.jobs.stop_awaiting(pid, |_| at);
    }

    pub(super) fn awaited_exits(&self) -> impl Iterator<Item = u32> + '_ {
        self.jobs.awaited_exits()
    }

    pub(super) fn next_deadline(&self) -> Option<DateTime<Utc>> {
        self.jobs.next_deadline()
    }

    /// Pauses the due sessions whose process is gone. Runs before auto-pause,
    /// which should see them as `Paused`.
    pub(super) fn pause_dead_sessions(&mut self, now: DateTime<Utc>, config: &Config) {
        let due = self.jobs.take_due(Pass::DeadSession, now);
        if due.is_empty() {
            return;
        }
        // Before the pause, so that a failed turn still reaches its parent.
        check_codex_turns(&self.dirs.sessions, self.dry_run, config, &due);
        let checked = with_live_probe(self.dry_run, |probe| {
            for id in &due {
                let found =
                    dead_sessions::check_session(&self.dirs.sessions, id, now, probe, self.dry_run);
                let one = std::slice::from_ref(id);
                match retry_if_failed(&mut self.jobs, found, Pass::DeadSession, one, now) {
                    Some(Liveness::Running(pid)) => {
                        self.jobs.watch(Pass::DeadSession, id, [pid]);
                    }
                    Some(Liveness::Starting(at)) => {
                        self.jobs.run_at(Pass::DeadSession, id, Some(at));
                    }
                    Some(Liveness::Paused | Liveness::Unclaimed) | None => {}
                }
            }
            Ok(())
        });
        retry_if_failed(&mut self.jobs, checked, Pass::DeadSession, &due, now);
    }

    /// Runs the other passes that are due. `exited` names the processes just
    /// reported gone.
    pub(super) async fn run_due(&mut self, now: DateTime<Utc>, exited: &[u32], config: &Config) {
        self.clear_review_markers(now);
        self.clear_crit_links(now, exited);
        self.remove_tmpdirs(now);
        self.close_merged_sessions(now, config).await;
        self.check_waits(now).await;
        self.stop_leftover_processes(now, config);
        // Runs last so it sees the sessions the other passes changed.
        self.redeliver(now);
    }

    fn clear_review_markers(&mut self, now: DateTime<Utc>) {
        let due = self.jobs.take_due(Pass::ReviewMarkers, now);
        if due.is_empty() {
            return;
        }
        let cleared = review_marker_cleanup::clear_dead_markers(
            &self.dirs.sessions,
            self.dry_run,
            Some(&due),
        );
        retry_if_failed(&mut self.jobs, cleared, Pass::ReviewMarkers, &due, now);
        // A kept marker can have gained a holder, with no record changing.
        for session in self.load(Pass::ReviewMarkers, &due, now) {
            self.watch_review_owners(&session);
        }
    }

    fn clear_crit_links(&mut self, now: DateTime<Utc>, exited: &[u32]) {
        let due = self.jobs.take_due(Pass::CritLinks, now);
        if due.is_empty() {
            return;
        }
        let cleared =
            crit_cleanup::clear_stale_links(&self.dirs.sessions, self.dry_run, Some(&due), exited);
        retry_if_failed(&mut self.jobs, cleared, Pass::CritLinks, &due, now);
        // Another daemon can serve a kept link now, with no record changing.
        for session in self.load(Pass::CritLinks, &due, now) {
            self.watch_crit_daemons(&session);
        }
    }

    fn remove_tmpdirs(&mut self, now: DateTime<Utc>) {
        let due = self.jobs.take_due(Pass::Tmpdir, now);
        if due.is_empty() {
            return;
        }
        let left = tmpdir_cleanup::remove_agent_tmpdirs_of(
            &self.dirs.tmp,
            &self.dirs.sessions,
            &due,
            self.dry_run,
        );
        let left = retry_if_failed(&mut self.jobs, left, Pass::Tmpdir, &due, now);
        for (id, again_at) in left.into_iter().flatten() {
            self.jobs.run_at(Pass::Tmpdir, &id, Some(again_at.into()));
        }
    }

    fn stop_leftover_processes(&mut self, now: DateTime<Utc>, config: &Config) {
        let due = self.jobs.take_due(Pass::LeftoverProcesses, now);
        if due.is_empty() {
            return;
        }
        let outcomes = leftover_processes::stop(
            &self.dirs.sessions,
            &self.dirs.crit_sessions,
            Some(&due),
            self.dry_run,
            &mut self.asked_to_end,
        );
        let outcomes =
            retry_if_failed(&mut self.jobs, outcomes, Pass::LeftoverProcesses, &due, now);
        for (id, outcome) in outcomes.into_iter().flatten() {
            self.look_again_for_leftovers(&id, outcome, now, config);
        }
    }

    fn look_again_for_leftovers(
        &mut self,
        session_id: &str,
        outcome: leftover_processes::Outcome,
        now: DateTime<Utc>,
        config: &Config,
    ) {
        use leftover_processes::Outcome;

        let at = match outcome {
            Outcome::Done => None,
            Outcome::TooNew(at) => Some(at),
            // A zero timeout must not make the daemon spin.
            Outcome::InUse => after(
                now,
                configured_pause_timeout(config).max(Duration::from_secs(60)),
            ),
            Outcome::Failed => after(now, RETRY_AFTER),
        };
        self.jobs.run_at(Pass::LeftoverProcesses, session_id, at);
    }

    fn redeliver(&mut self, now: DateTime<Utc>) {
        let due = self.jobs.take_due(Pass::Redelivery, now);
        if due.is_empty() {
            return;
        }
        // Read now, as the passes above can have changed the records.
        let sessions = self.load(Pass::Redelivery, &due, now);
        for session in &sessions {
            // `a agent bg run` replaces its own pid in the marker with the
            // worker's without changing the record.
            self.watch_task_processes(&session.session_id);
        }
        let started = undelivered_redelivery::spawn_recent_among(sessions, self.dry_run);
        self.redeliver_again(&started, now);
    }

    /// A redelivery can fail with no event to follow. The look that finds no
    /// recent message left starts nothing, which ends the retries.
    fn redeliver_again(&mut self, started: &[String], now: DateTime<Utc>) {
        for id in started {
            self.jobs
                .run_at(Pass::Redelivery, id, after(now, RETRY_AFTER));
        }
    }

    /// The records of `ids`. Those that cannot be read stay due on `pass`.
    fn load(&mut self, pass: Pass, ids: &[String], now: DateTime<Utc>) -> Vec<Session> {
        let mut sessions = Vec::new();
        for id in ids {
            let loaded = store::load_session_from(&self.dirs.sessions, id);
            let one = std::slice::from_ref(id);
            sessions.extend(retry_if_failed(&mut self.jobs, loaded, pass, one, now).flatten());
        }
        sessions
    }

    /// Reads what a change to `session` is judged on, and waits on the processes
    /// it names.
    fn look(&mut self, session: &Session, listed: bool) -> Seen {
        let unheld_reviews = self.watch_review_owners(session);
        let (link_ports, tasks) = if listed {
            (
                self.watch_crit_daemons(session),
                self.watch_task_processes(&session.session_id),
            )
        } else {
            (HashSet::new(), None)
        };
        let redeliverable = listed && undelivered_redelivery::can_receive_redelivery(session);
        let undelivered = if redeliverable {
            self.recent_messages(&session.session_id)
        } else {
            BTreeSet::new()
        };
        let pane = session
            .tmux_info
            .as_ref()
            .filter(|_| listed && dead_sessions::claims_process(session))
            .map(|tmux_info| tmux_info.pane_id.clone());
        Seen {
            status: session.status,
            pane,
            idle: listed && session.is_idle() && tasks.is_none(),
            redeliverable,
            undelivered,
            link_ports,
            unheld_reviews,
            orphaned_tasks: tasks == Some(false),
            // Saving what a check observed must not schedule another one.
            wait: listed
                .then(|| settled_waits::waiting_status(session).map(AgentStatus::without_observed))
                .flatten(),
        }
    }

    fn recent_messages(&self, session_id: &str) -> BTreeSet<String> {
        bg::undelivered_ids_since(
            &self.dirs.undelivered,
            session_id,
            undelivered_redelivery::recent_message_cutoff(),
        )
        .unwrap_or_else(|error| {
            tracing::warn!(
                event = "agent.sweep.redelivery_scan_failed",
                session = %session_id,
                error = %format!("{error:#}"),
            );
            BTreeSet::new()
        })
    }

    /// Returns the pending reviews that no process holds open.
    fn watch_review_owners(&mut self, session: &Session) -> BTreeSet<String> {
        let mut unheld = BTreeSet::new();
        let mut holders = Vec::new();
        for review_id in &session.pending_human_review_ids {
            let of_review = review_marker_holders(review_id);
            if of_review.is_empty() {
                unheld.insert(review_id.clone());
            }
            holders.extend(of_review);
        }
        self.jobs
            .watch(Pass::ReviewMarkers, &session.session_id, holders);
        unheld
    }

    /// Returns the ports of the session's local links.
    fn watch_crit_daemons(&mut self, session: &Session) -> HashSet<u16> {
        let ports = crit_cleanup::local_link_ports(session);
        let daemons = if ports.is_empty() {
            Vec::new()
        } else {
            live_crit_pids_for_ports(&self.dirs.crit_sessions, &ports, is_process_alive)
                .unwrap_or_else(|error| {
                    tracing::warn!(
                        event = "agent.sweep.crit_daemon_sessions_read_failed",
                        error = %format!("{error:#}"),
                    );
                    Vec::new()
                })
        };
        self.jobs
            .watch(Pass::CritLinks, &session.session_id, daemons);
        ports
    }

    /// Returns whether one of the session's background tasks still has a
    /// process, or `None` when it has no task.
    fn watch_task_processes(&mut self, session_id: &str) -> Option<bool> {
        let (running, pids) = match bg_tasks::marker_pids_in(&self.dirs.bg_tasks, session_id) {
            Ok(Some(mut pids)) => {
                pids.retain(|pid| is_process_alive(*pid));
                (Some(!pids.is_empty()), pids)
            }
            Ok(None) => (None, Vec::new()),
            Err(error) => {
                tracing::warn!(
                    event = "agent.bg_run.registry_read_failed",
                    session = %session_id,
                    error = %format!("{error:#}"),
                );
                // Taken to be running, as the other passes do.
                (Some(true), Vec::new())
            }
        };
        self.jobs.watch(Pass::Redelivery, session_id, pids);
        running
    }
}

/// Puts `due` back on `pass` when it could not look at them.
fn retry_if_failed<T>(
    jobs: &mut Jobs,
    result: Result<T>,
    pass: Pass,
    due: &[String],
    now: DateTime<Utc>,
) -> Option<T> {
    result
        .inspect_err(|error| {
            tracing::warn!(
                event = "agent.sweep.daemon_pass_failed",
                pass = ?pass,
                error = %format!("{error:#}"),
            );
            for id in due {
                jobs.run_at(pass, id, after(now, RETRY_AFTER));
            }
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::time::SystemTime;

    use chrono::TimeZone;
    use rstest::rstest;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::sweep::leftover_processes::Outcome;
    use crate::commands::agent::test_support::deferred_stop_delegate;
    use crate::commands::agent::types::AgentWait;
    use crate::commands::agent::wait::Progress;
    use crate::commands::agent::wait::testing::{merge_target, observed};
    use crate::shared::human_in_the_loop::LockGuard;

    pub(super) const SESSION_ID: &str = "fixture-delegate";

    /// Records a background task of `SESSION_ID` run by `worker_pid`.
    fn write_task_marker(root: &Path, worker_pid: u32) -> PathBuf {
        let task_dir = root
            .join("bg-tasks")
            .join(crate::shared::hex::encode(SESSION_ID.as_bytes()));
        fs::create_dir_all(&task_dir).expect("create task dir");
        let marker = task_dir.join("fixture-task.pending");
        fs::write(&marker, json!({ "worker_pid": worker_pid }).to_string()).expect("write marker");
        marker
    }

    pub(super) fn followups(root: &Path) -> Followups {
        followups_with_dry_run(root, false)
    }

    pub(super) fn followups_with_dry_run(root: &Path, dry_run: bool) -> Followups {
        Followups::new(
            Dirs {
                sessions: root.join("sessions"),
                bg_tasks: root.join("bg-tasks"),
                crit_sessions: root.join("crit-sessions"),
                undelivered: root.join("undelivered"),
                tmp: root.join("tmp"),
            },
            dry_run,
            mpsc::unbounded_channel().0,
        )
    }

    fn in_pane(pane_id: &str, status: SessionStatus) -> Session {
        Session {
            status,
            tmux_info: Some(
                serde_json::from_value(json!({
                    "session_name": "example",
                    "window_name": "editor",
                    "window_index": 0,
                    "pane_id": pane_id,
                }))
                .expect("fixture tmux info"),
            ),
            ..deferred_stop_delegate()
        }
    }

    pub(super) fn with_status(status: SessionStatus) -> Session {
        in_pane("%7", status)
    }

    pub(super) fn stopped() -> Session {
        with_status(SessionStatus::Stopped)
    }

    pub(super) fn waiting() -> Session {
        Session {
            agent_status: Some(AgentStatus {
                kind: "wait".to_string(),
                note: "waiting for the sample".to_string(),
                set_at: None,
                wait: Some(AgentWait {
                    targets: vec![merge_target(1)],
                    observed: Vec::new(),
                    notified: false,
                }),
            }),
            ..stopped()
        }
    }

    fn with_observed_target(mut session: Session) -> Session {
        if let Some(wait) = session
            .agent_status
            .as_mut()
            .and_then(|status| status.wait.as_mut())
        {
            wait.observed = vec![observed(Progress::Pending)];
        }
        session
    }

    fn at(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2100, 1, 1, hour, minute, 0).unwrap()
    }

    /// Takes the passes that are scheduled for any time.
    fn scheduled(followups: &mut Followups) -> Vec<Pass> {
        let far_future = Utc.with_ymd_and_hms(2100, 1, 1, 0, 0, 0).unwrap();
        [
            Pass::DeadSession,
            Pass::ReviewMarkers,
            Pass::CritLinks,
            Pass::Tmpdir,
            Pass::MergedClose,
            Pass::WaitCheck,
            Pass::LeftoverProcesses,
            Pass::Redelivery,
        ]
        .into_iter()
        .filter(|pass| !followups.jobs.take_due(*pass, far_future).is_empty())
        .collect()
    }

    #[rstest]
    #[case::first_sight(
        None,
        with_status(SessionStatus::Running),
        vec![Pass::DeadSession, Pass::Redelivery]
    )]
    #[case::turn_ended(
        Some(with_status(SessionStatus::Running)),
        stopped(),
        vec![Pass::MergedClose, Pass::Redelivery]
    )]
    #[case::nothing_changed(Some(stopped()), stopped(), vec![])]
    #[case::started_to_wait(Some(stopped()), waiting(), vec![Pass::WaitCheck])]
    #[case::kept_waiting(Some(waiting()), waiting(), vec![])]
    #[case::paused(
        Some(stopped()),
        with_status(SessionStatus::Paused),
        vec![Pass::MergedClose, Pass::LeftoverProcesses, Pass::Redelivery]
    )]
    #[case::resumed(
        Some(with_status(SessionStatus::Paused)),
        with_status(SessionStatus::Running),
        vec![Pass::DeadSession, Pass::Redelivery]
    )]
    #[case::wait_target_observed(Some(waiting()), with_observed_target(waiting()), vec![])]
    #[case::ended(Some(stopped()), with_status(SessionStatus::Ended), vec![Pass::Tmpdir])]
    #[case::link_added(
        Some(stopped()),
        Session { crit_urls: vec!["http://127.0.0.1:41001/review".to_string()], ..stopped() },
        vec![Pass::CritLinks]
    )]
    #[case::review_nobody_holds(
        Some(stopped()),
        Session {
            pending_human_review_ids: BTreeSet::from(["fixture-review".to_string()]),
            ..stopped()
        },
        vec![Pass::ReviewMarkers]
    )]
    #[case::background_task_finished(
        Some(Session {
            pending_bg_task_ids: BTreeSet::from(["fixture-task".to_string()]),
            ..stopped()
        }),
        stopped(),
        vec![Pass::MergedClose]
    )]
    #[case::moved_to_another_pane(
        Some(stopped()),
        in_pane("%8", SessionStatus::Stopped),
        vec![Pass::DeadSession]
    )]
    fn change_schedules_only_the_passes_it_concerns(
        #[case] before: Option<Session>,
        #[case] after: Session,
        #[case] expected: Vec<Pass>,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        if let Some(before) = before {
            followups.observe(&before, true, now);
            scheduled(&mut followups);
            // As after a check that found the process.
            followups.jobs.watch(Pass::DeadSession, SESSION_ID, [4242]);
        }

        followups.observe(&after, true, now);

        assert_eq!(scheduled(&mut followups), expected);
    }

    #[rstest]
    #[case::idle(stopped(), vec![Pass::DeadSession, Pass::MergedClose, Pass::Redelivery])]
    #[case::waiting(
        waiting(),
        vec![Pass::DeadSession, Pass::MergedClose, Pass::WaitCheck, Pass::Redelivery]
    )]
    #[case::running(
        with_status(SessionStatus::Running),
        vec![Pass::DeadSession, Pass::Redelivery]
    )]
    #[case::paused(
        with_status(SessionStatus::Paused),
        vec![Pass::MergedClose, Pass::LeftoverProcesses, Pass::Redelivery]
    )]
    fn restored_session_has_only_what_the_startup_pass_left_to_do(
        #[case] session: Session,
        #[case] expected: Vec<Pass>,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();

        followups.restore(&session, true, now);
        followups.observe(&session, true, now);

        assert_eq!(scheduled(&mut followups), expected);
    }

    /// Saves a message for `SESSION_ID` as of `age` ago.
    fn save_message(root: &Path, task_id: &str, age: Duration) {
        let dir = root
            .join("undelivered")
            .join(crate::shared::hex::encode(SESSION_ID.as_bytes()));
        fs::create_dir_all(&dir).expect("create undelivered dir");
        fs::File::create(dir.join(task_id))
            .and_then(|file| file.set_modified(SystemTime::now() - age))
            .expect("write message");
    }

    const EARLIER_MESSAGE: &str = "a1b2c3d4-e5f6-4789-8abc-def012345678";
    const LATER_MESSAGE: &str = "b2c3d4e5-f607-489a-bcde-f0123456789a";

    #[rstest]
    #[case::saved(None, Some(Duration::ZERO), vec![Pass::Redelivery])]
    #[case::saved_beside_another(Some(Duration::ZERO), Some(Duration::ZERO), vec![Pass::Redelivery])]
    #[case::already_seen(Some(Duration::ZERO), None, vec![])]
    #[case::too_old(None, Some(Duration::from_secs(25 * 60 * 60)), vec![])]
    fn record_change_redelivers_only_for_a_new_recent_message(
        #[case] seen_before: Option<Duration>,
        #[case] saved_after: Option<Duration>,
        #[case] expected: Vec<Pass>,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        if let Some(age) = seen_before {
            save_message(root.path(), EARLIER_MESSAGE, age);
        }
        followups.observe(&stopped(), true, now);
        scheduled(&mut followups);
        // As after a check that found the process.
        followups.jobs.watch(Pass::DeadSession, SESSION_ID, [4242]);
        if let Some(age) = saved_after {
            save_message(root.path(), LATER_MESSAGE, age);
        }

        followups.observe(&stopped(), true, now);

        assert_eq!(scheduled(&mut followups), expected);
    }

    #[rstest]
    fn started_redelivery_is_looked_at_again() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();

        followups.redeliver_again(&[SESSION_ID.to_string()], now);

        assert_eq!(followups.next_deadline(), after(now, RETRY_AFTER));
    }

    #[rstest]
    fn archived_session_drops_the_passes_that_no_longer_reach_it() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();

        followups.observe(&with_status(SessionStatus::Running), true, now);
        followups.observe(&with_status(SessionStatus::Running), false, now);

        assert_eq!(scheduled(&mut followups), vec![]);
    }

    #[rstest]
    fn deleted_session_leaves_only_its_temporary_directory() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();

        followups.observe(&stopped(), true, now);
        followups.retain(&HashSet::new(), now);

        assert_eq!(scheduled(&mut followups), vec![Pass::Tmpdir]);
    }

    #[rstest]
    #[case::running_worker(std::process::id(), vec![std::process::id()], vec![])]
    // No process can have this pid.
    #[case::lost_worker(u32::MAX, vec![], vec![Pass::Redelivery])]
    fn background_task_is_waited_on_while_it_has_a_process(
        #[case] worker_pid: u32,
        #[case] awaited: Vec<u32>,
        #[case] expected: Vec<Pass>,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        let paused = with_status(SessionStatus::Paused);
        followups.restore(&paused, true, now);
        // Without what restoring the session schedules.
        scheduled(&mut followups);
        write_task_marker(root.path(), worker_pid);

        followups.observe(&paused, true, now);

        assert_eq!(
            (
                followups.awaited_exits().collect::<Vec<_>>(),
                scheduled(&mut followups),
            ),
            (awaited, expected),
        );
    }

    #[rstest]
    fn worker_that_removed_its_marker_is_still_waited_on() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        let paused = with_status(SessionStatus::Paused);
        followups.restore(&paused, true, now);
        scheduled(&mut followups);
        let marker = write_task_marker(root.path(), std::process::id());
        followups.observe(&paused, true, now);

        // A worker removes its marker before it delivers, which can still fail.
        fs::remove_file(marker).expect("remove marker");
        followups.observe(&paused, true, now);
        followups.exited(std::process::id(), now);

        assert_eq!(
            followups.jobs.take_due(Pass::Redelivery, now),
            vec![SESSION_ID.to_string()]
        );
    }

    #[rstest]
    fn task_that_ends_with_no_record_change_gets_its_session_checked_for_a_merge() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        store::save_session_to(&root.path().join("sessions"), &stopped()).expect("save session");
        let marker = write_task_marker(root.path(), std::process::id());
        followups.observe(&stopped(), true, now);
        scheduled(&mut followups);

        fs::remove_file(marker).expect("remove marker");
        followups.exited(std::process::id(), now);

        assert_eq!(
            followups.jobs.take_due(Pass::MergedClose, now),
            vec![SESSION_ID.to_string()]
        );
    }

    #[rstest]
    #[case::ended(with_status(SessionStatus::Ended), EXIT_GRACE)]
    #[case::link_added(
        Session { crit_urls: vec!["http://127.0.0.1:41001/review".to_string()], ..stopped() },
        RETRY_AFTER
    )]
    fn pass_that_has_to_wait_is_scheduled_after_its_delay(
        #[case] changed: Session,
        #[case] delay: Duration,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        followups.observe(&stopped(), true, now);
        scheduled(&mut followups);
        followups.jobs.watch(Pass::DeadSession, SESSION_ID, [4242]);

        followups.observe(&changed, true, now);

        assert_eq!(followups.next_deadline(), after(now, delay));
    }

    #[rstest]
    fn leftover_processes_are_looked_for_after_the_exit_grace() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        followups.observe(&stopped(), true, now);

        followups.observe(&with_status(SessionStatus::Paused), true, now);

        let grace_end = after(now, EXIT_GRACE).expect("grace end");
        assert_eq!(
            (
                followups.jobs.take_due(Pass::LeftoverProcesses, now),
                followups.jobs.take_due(Pass::LeftoverProcesses, grace_end),
            ),
            (vec![], vec![SESSION_ID.to_string()]),
        );
    }

    #[rstest]
    #[case::done(Outcome::Done, "30m", None)]
    #[case::too_new(Outcome::TooNew(at(0, 31)), "30m", Some(at(0, 31)))]
    #[case::in_use(Outcome::InUse, "30m", Some(at(1, 0)))]
    #[case::in_use_with_no_timeout(Outcome::InUse, "0s", Some(at(0, 31)))]
    #[case::failed(Outcome::Failed, "30m", Some(at(0, 35)))]
    fn leftover_processes_are_looked_at_again_as_the_outcome_calls_for(
        #[case] outcome: Outcome,
        #[case] timeout: &str,
        #[case] expected: Option<DateTime<Utc>>,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let mut config = Config::default();
        config.agent.auto_pause.timeout = timeout.to_string();

        followups.look_again_for_leftovers(SESSION_ID, outcome, at(0, 30), &config);

        assert_eq!(followups.next_deadline(), expected);
    }

    #[rstest]
    #[tokio::test]
    async fn holder_that_a_review_gains_later_is_waited_on() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        let draft = root.path().join("draft.md");
        let _lock = LockGuard::acquire(&draft).expect("review lock");
        let review = [
            "fixture-review",
            "v2",
            "123",
            &draft.display().to_string(),
            "",
        ]
        .join("\0");
        let session = Session {
            pending_human_review_ids: BTreeSet::from([review]),
            ..stopped()
        };
        store::save_session_to(&root.path().join("sessions"), &session).expect("save session");
        followups
            .jobs
            .run_at(Pass::ReviewMarkers, SESSION_ID, Some(now));

        followups.run_due(now, &[], &Config::default()).await;

        assert_eq!(
            followups.awaited_exits().collect::<Vec<_>>(),
            vec![std::process::id()]
        );
    }

    #[rstest]
    #[tokio::test]
    async fn young_temporary_directory_is_looked_at_again_once_old() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        // An empty store preserves every directory.
        let other = Session {
            session_id: "fixture-other".to_string(),
            ..stopped()
        };
        store::save_session_to(&root.path().join("sessions"), &other).expect("save session");
        let tmpdir = root.path().join("tmp").join(format!("agent-{SESSION_ID}"));
        fs::create_dir_all(&tmpdir).expect("create agent tmpdir");
        let modified = fs::metadata(&tmpdir)
            .and_then(|metadata| metadata.modified())
            .expect("directory mtime");
        followups.jobs.run_at(Pass::Tmpdir, SESSION_ID, Some(now));

        followups.run_due(now, &[], &Config::default()).await;

        assert_eq!(
            followups.next_deadline(),
            Some(DateTime::<Utc>::from(
                modified + Duration::from_secs(24 * 60 * 60)
            ))
        );
    }

    #[rstest]
    #[tokio::test]
    async fn pass_that_cannot_read_the_store_is_retried() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        fs::write(root.path().join("sessions"), "").expect("file in place of the store");
        followups.jobs.run_at(Pass::Tmpdir, SESSION_ID, Some(now));

        followups.run_due(now, &[], &Config::default()).await;

        assert_eq!(followups.next_deadline(), after(now, RETRY_AFTER));
    }

    #[rstest]
    fn exit_brings_forward_the_passes_awaiting_the_process() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc.with_ymd_and_hms(2100, 1, 1, 0, 0, 0).unwrap();
        for pass in [Pass::DeadSession, Pass::Redelivery] {
            followups.jobs.watch(pass, "fixture-waiting", [4242]);
        }
        followups
            .jobs
            .watch(Pass::CritLinks, "fixture-other", [4343]);

        followups.exited(4242, now);

        let grace_end = after(now, EXIT_GRACE).expect("grace end");
        let waiting = vec!["fixture-waiting".to_string()];
        assert_eq!(
            (
                followups.jobs.take_due(Pass::Redelivery, now),
                followups.jobs.take_due(Pass::DeadSession, now),
                followups.next_deadline(),
                followups.jobs.take_due(Pass::DeadSession, grace_end),
                followups.awaited_exits().collect::<Vec<_>>(),
            ),
            (
                waiting.clone(),
                vec![],
                Some(grace_end),
                waiting,
                vec![4343],
            ),
        );
    }
}
