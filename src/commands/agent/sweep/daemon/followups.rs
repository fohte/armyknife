//! The passes other than auto-pause and the Codex turn check, each run on the
//! sessions that a record change or a process exit concerns.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;

use super::super::dead_sessions::{self, Liveness};
use super::super::merged_close::{self, MergedCheck};
use super::super::pause::{RETRY_AFTER, after};
use super::super::{
    crit_cleanup, review_marker_cleanup, tmpdir_cleanup, undelivered_redelivery, with_live_probe,
};
use super::jobs::{Jobs, Pass};
use super::subscriptions::Subscriptions;
use super::{Event, check_codex_turns};
use crate::commands::agent::bg_tasks;
use crate::commands::agent::crit::daemon_registry::live_crit_pids_for_ports;
use crate::commands::agent::session_status::include_pending_status_in;
use crate::commands::agent::store;
use crate::commands::agent::types::{Session, SessionStatus};
use crate::infra::github::GitHubClient;
use crate::infra::process::is_process_alive;
use crate::shared::config::Config;
use crate::shared::human_in_the_loop::review_marker_holders;

/// Whatever ran a process can record how it ended only after it is gone.
const EXIT_GRACE: Duration = Duration::from_secs(60);
/// A failure that never lifts, such as a repository that can no longer be read,
/// would otherwise turn the retries of a merge check into polling.
const MERGED_CHECK_RETRIES: u32 = 12;

/// Where the passes read and remove.
pub(super) struct Dirs {
    pub sessions: PathBuf,
    pub bg_tasks: PathBuf,
    pub crit_sessions: PathBuf,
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
    link_ports: HashSet<u16>,
    unheld_reviews: BTreeSet<String>,
    /// Background tasks are recorded, but none has a process.
    orphaned_tasks: bool,
}

pub(super) struct Followups {
    dirs: Dirs,
    dry_run: bool,
    seen: HashMap<String, Seen>,
    jobs: Jobs,
    subscriptions: Subscriptions,
    /// How many merge checks in a row could not look at each session.
    failed_checks: HashMap<String, u32>,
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
        }
    }

    /// Takes in a session as it was before the startup pass, and schedules what
    /// that pass leaves to do for it: learning which processes to wait on, the
    /// merge check and redelivery.
    pub(super) fn restore(&mut self, session: &Session, listed: bool, now: DateTime<Utc>) {
        let seen = self.look(session, listed);
        for (pass, concerned) in [
            (Pass::DeadSession, seen.pane.is_some()),
            (Pass::MergedClose, seen.idle),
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
            self.subscriptions.unwatch(id);
        }
        let can_now_receive = seen.redeliverable
            && !before.is_some_and(|before| before.redeliverable && before.status == seen.status);
        let lost_tasks = seen.orphaned_tasks && !before.is_some_and(|before| before.orphaned_tasks);
        if can_now_receive || lost_tasks {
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
                subscriptions.unwatch(id);
                jobs.forget_session(id);
                jobs.run_at(Pass::Tmpdir, id, Some(now));
            }
            kept
        });
    }

    /// Looks again at the sessions waiting on the pull request at `url`.
    pub(super) fn check_pull_request(&mut self, url: &str, now: DateTime<Utc>) {
        for id in self.subscriptions.sessions_of(url) {
            self.jobs.run_at(Pass::MergedClose, &id, Some(now));
        }
    }

    /// Looks again at the sessions whose subscription GitHub ended, which
    /// subscribes anew if the pull request is still open.
    pub(super) fn subscription_ended(&mut self, url: &str, generation: u64, now: DateTime<Utc>) {
        for id in self.subscriptions.end(url, generation) {
            self.jobs.run_at(Pass::MergedClose, &id, Some(now));
        }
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
        let checked = with_live_probe(|probe| {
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

    async fn close_merged_sessions(&mut self, now: DateTime<Utc>, config: &Config) {
        let due = self.jobs.take_due(Pass::MergedClose, now);
        if due.is_empty() {
            return;
        }
        let checked = merged_close::close_merged_sessions_with_session_reader(
            self.dry_run,
            &config.agent,
            || {
                let mut sessions = Vec::new();
                for id in &due {
                    if let Some(mut session) = store::load_session_from(&self.dirs.sessions, id)? {
                        include_pending_status_in(&mut session, &self.dirs.bg_tasks);
                        sessions.push(session);
                    }
                }
                Ok(sessions)
            },
        )
        .await;
        self.take_in_check(checked, &due, now);
    }

    /// Follows the pull requests a check of `due` found, or has them checked
    /// again, a limited number of times, if it could not look.
    fn take_in_check(&mut self, checked: Result<MergedCheck>, due: &[String], now: DateTime<Utc>) {
        // Unlike `sweep run`, nothing else would come back to these sessions.
        let checked = checked.and_then(|checked| {
            anyhow::ensure!(!checked.unreached, "pull requests could not be fetched");
            Ok(checked)
        });
        let mut again = Vec::new();
        for id in due {
            let failures = self.failed_checks.remove(id).unwrap_or_default();
            // One that is given up on starts over at its next event.
            if checked.is_err() && failures < MERGED_CHECK_RETRIES {
                self.failed_checks.insert(id.clone(), failures + 1);
                again.push(id.clone());
            }
        }
        let checked = retry_if_failed(&mut self.jobs, checked, Pass::MergedClose, &again, now);
        if let Some(checked) = checked {
            self.follow_open_prs(checked.open_prs, GitHubClient::get);
        }
    }

    /// Subscribes to the open pull requests a check found, and takes the
    /// sessions whose pull request is not open off theirs.
    fn follow_open_prs(
        &mut self,
        open_prs: HashMap<String, Option<String>>,
        client: impl Fn() -> Result<&'static GitHubClient>,
    ) {
        for (id, url) in open_prs {
            let Some(url) = url else {
                self.subscriptions.unwatch(&id);
                continue;
            };
            // The check that found it used this client, so there is nothing to
            // report if it is missing.
            if !self.dry_run
                && let Ok(client) = client()
            {
                self.subscriptions.watch(client, &id, &url);
            }
        }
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
        undelivered_redelivery::spawn_recent_among(sessions, self.dry_run);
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
        let pane = session
            .tmux_info
            .as_ref()
            .filter(|_| listed && dead_sessions::claims_process(session))
            .map(|tmux_info| tmux_info.pane_id.clone());
        let stopped = matches!(
            session.status,
            SessionStatus::Stopped | SessionStatus::Paused
        );
        Seen {
            status: session.status,
            pane,
            idle: listed && stopped && !session.has_pending_bg_tasks() && tasks.is_none(),
            redeliverable: listed && undelivered_redelivery::can_receive_redelivery(session),
            link_ports,
            unheld_reviews,
            orphaned_tasks: tasks == Some(false),
        }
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

    use chrono::TimeZone;
    use rstest::rstest;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::test_support::deferred_stop_delegate;
    use crate::shared::human_in_the_loop::LockGuard;

    const SESSION_ID: &str = "fixture-delegate";
    const PR_URL: &str = "https://github.com/owner/repo/pull/1";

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

    fn followups(root: &Path) -> Followups {
        Followups::new(
            Dirs {
                sessions: root.join("sessions"),
                bg_tasks: root.join("bg-tasks"),
                crit_sessions: root.join("crit-sessions"),
                tmp: root.join("tmp"),
            },
            false,
            mpsc::unbounded_channel().0,
        )
    }

    /// As after a check that found the pull request of `SESSION_ID` open at
    /// `url`, or not open. The task that subscribes to it never runs in a test
    /// that does not await.
    fn found_open_pr(followups: &mut Followups, url: Option<&str>) {
        let client: &'static GitHubClient = Box::leak(Box::new(
            GitHubClient::with_base_url("http://github.invalid", "test-token").expect("client"),
        ));
        followups.follow_open_prs(
            HashMap::from([(SESSION_ID.to_string(), url.map(str::to_string))]),
            || Ok(client),
        );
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

    fn with_status(status: SessionStatus) -> Session {
        in_pane("%7", status)
    }

    fn stopped() -> Session {
        with_status(SessionStatus::Stopped)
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
    #[case::paused(
        Some(stopped()),
        with_status(SessionStatus::Paused),
        vec![Pass::MergedClose, Pass::Redelivery]
    )]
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
    #[case::running(
        with_status(SessionStatus::Running),
        vec![Pass::DeadSession, Pass::Redelivery]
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

    #[rstest]
    #[case::still_idle(with_status(SessionStatus::Paused), true, vec![SESSION_ID.to_string()])]
    #[case::resumed(with_status(SessionStatus::Running), true, vec![])]
    #[case::closed(with_status(SessionStatus::Ended), true, vec![])]
    #[case::archived(stopped(), false, vec![])]
    #[tokio::test]
    async fn session_waits_on_its_pull_request_only_while_idle(
        #[case] session: Session,
        #[case] listed: bool,
        #[case] expected: Vec<String>,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        found_open_pr(&mut followups, Some(PR_URL));

        followups.observe(&session, listed, Utc::now());

        assert_eq!(followups.subscriptions.sessions_of(PR_URL), expected);
    }

    #[rstest]
    #[tokio::test]
    async fn deleted_session_no_longer_waits_on_its_pull_request() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        followups.observe(&stopped(), true, Utc::now());
        found_open_pr(&mut followups, Some(PR_URL));

        followups.retain(&HashSet::new(), Utc::now());

        assert_eq!(
            followups.subscriptions.sessions_of(PR_URL),
            Vec::<String>::new()
        );
    }

    #[rstest]
    #[case::open(false, &[Some(PR_URL)], vec![SESSION_ID.to_string()])]
    #[case::no_longer_open(false, &[Some(PR_URL), None], vec![])]
    #[case::open_in_a_dry_run(true, &[Some(PR_URL)], vec![])]
    #[tokio::test]
    async fn check_decides_whether_a_session_waits_on_a_pull_request(
        #[case] dry_run: bool,
        #[case] found: &[Option<&str>],
        #[case] expected: Vec<String>,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        followups.dry_run = dry_run;

        for url in found {
            found_open_pr(&mut followups, *url);
        }

        assert_eq!(followups.subscriptions.sessions_of(PR_URL), expected);
    }

    #[rstest]
    #[case::changed(Followups::check_pull_request, vec![SESSION_ID.to_string()])]
    #[case::subscription_ended(
        |followups: &mut Followups, url: &str, now| followups.subscription_ended(url, 1, now),
        vec![]
    )]
    #[tokio::test]
    async fn pull_request_event_checks_the_sessions_waiting_on_it(
        #[case] report: fn(&mut Followups, &str, DateTime<Utc>),
        #[case] still_waiting: Vec<String>,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        found_open_pr(&mut followups, Some(PR_URL));

        report(&mut followups, PR_URL, now);

        assert_eq!(
            (
                followups.jobs.take_due(Pass::MergedClose, now),
                followups.subscriptions.sessions_of(PR_URL),
            ),
            (vec![SESSION_ID.to_string()], still_waiting),
        );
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

    /// What a check that GitHub did not answer finds.
    fn unreached() -> MergedCheck {
        MergedCheck {
            unreached: true,
            ..MergedCheck::default()
        }
    }

    #[rstest]
    fn merge_check_that_could_not_reach_github_is_retried() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();

        followups.take_in_check(Ok(unreached()), &[SESSION_ID.to_string()], now);

        assert_eq!(followups.next_deadline(), after(now, RETRY_AFTER));
    }

    #[rstest]
    fn merge_check_that_keeps_failing_is_given_up_on_until_asked_again() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        let far_future = Utc.with_ymd_and_hms(2100, 1, 1, 0, 0, 0).unwrap();

        // The failures that are retried, the one given up on, and a later one.
        let retried: Vec<bool> = (0..MERGED_CHECK_RETRIES + 2)
            .map(|_| {
                followups.take_in_check(Ok(unreached()), &[SESSION_ID.to_string()], now);
                !followups
                    .jobs
                    .take_due(Pass::MergedClose, far_future)
                    .is_empty()
            })
            .collect();

        let mut expected = vec![true; MERGED_CHECK_RETRIES as usize];
        expected.extend([false, true]);
        assert_eq!(retried, expected);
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

        assert_eq!(
            (
                followups.jobs.take_due(Pass::Redelivery, now),
                followups.jobs.take_due(Pass::DeadSession, now),
                followups.next_deadline(),
                followups.awaited_exits().collect::<Vec<_>>(),
            ),
            (
                vec!["fixture-waiting".to_string()],
                vec![],
                after(now, EXIT_GRACE),
                vec![4343],
            ),
        );
    }
}
