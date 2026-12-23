//! The merge check of sessions, and following the open pull requests it finds.

use std::collections::HashMap;

use anyhow::Result;
use chrono::{DateTime, Utc};

use super::super::jobs::Pass;
use super::{Followups, retry_if_failed};
use crate::commands::agent::session_status::include_pending_status_in_with_cleanup;
use crate::commands::agent::store;
use crate::commands::agent::sweep::merged_close::{self, MergedCheck};
use crate::infra::github::GitHubClient;
use crate::shared::config::Config;

/// A failure that never lifts, such as a repository that can no longer be read,
/// would otherwise turn the retries of a merge check into polling.
const MERGED_CHECK_RETRIES: u32 = 12;

impl Followups {
    /// Looks again at the sessions waiting on the pull request at `url`.
    pub(in super::super) fn check_pull_request(&mut self, url: &str, now: DateTime<Utc>) {
        for (pass, id) in self.subscriptions.watchers_of(url) {
            self.jobs.run_at(pass, &id, Some(now));
        }
    }

    /// Looks again at the sessions whose subscription GitHub ended, which
    /// subscribes anew if the pull request is still waited on.
    pub(in super::super) fn subscription_ended(
        &mut self,
        url: &str,
        generation: u64,
        now: DateTime<Utc>,
    ) {
        for (pass, id) in self.subscriptions.end(url, generation) {
            self.jobs.run_at(pass, &id, Some(now));
        }
    }

    pub(super) async fn close_merged_sessions(&mut self, now: DateTime<Utc>, config: &Config) {
        let due = self.jobs.take_due(Pass::MergedClose, now);
        if due.is_empty() {
            return;
        }
        let checked = merged_close::close_merged_sessions_with_session_reader(
            self.dry_run,
            &config.agent,
            |remove_empty_directory| {
                let mut sessions = Vec::new();
                for id in &due {
                    if let Some(mut session) = store::load_session_from(&self.dirs.sessions, id)? {
                        include_pending_status_in_with_cleanup(
                            &mut session,
                            &self.dirs.bg_tasks,
                            remove_empty_directory,
                        );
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
        // Nothing else would come back to these sessions.
        let checked = checked.and_then(|checked| {
            anyhow::ensure!(!checked.unreached, "pull requests could not be fetched");
            Ok(checked)
        });
        let mut again = Vec::new();
        for id in due {
            let failures = self.failed_checks.remove(id).unwrap_or_default();
            if checked.is_ok() {
                continue;
            }
            if failures < MERGED_CHECK_RETRIES {
                self.failed_checks.insert(id.clone(), failures + 1);
                again.push(id.clone());
            } else {
                // The count starts over the next time the session is checked.
                tracing::warn!(event = "agent.sweep.merged_check_given_up", session = %id);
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
                self.subscriptions
                    .unwatch_except(Pass::MergedClose, &id, &[]);
                continue;
            };
            // The check that found it used this client, so there is nothing to
            // report if it is missing.
            if !self.dry_run
                && let Ok(client) = client()
            {
                self.subscriptions
                    .watch(client, Pass::MergedClose, &id, &url);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs::{self, File, FileTimes};
    use std::time::{Duration, SystemTime};

    use chrono::TimeZone;
    use rstest::rstest;
    use serde_json::json;
    use tempfile::TempDir;

    use super::super::tests::{
        SESSION_ID, followups, followups_with_dry_run, stopped, with_status,
    };
    use super::*;
    use crate::commands::agent::store;
    use crate::commands::agent::sweep::pause::{RETRY_AFTER, after};
    use crate::commands::agent::types::{Session, SessionStatus};
    use crate::shared::config::Config;
    use crate::shared::testing::capture_json_events;

    const PR_URL: &str = "https://github.com/owner/repo/pull/1";

    #[rstest]
    #[case::normal_run_cleans_empty_directory(false, false)]
    #[case::dry_run_preserves_empty_directory(true, true)]
    #[tokio::test]
    async fn merged_close_removes_session_directory_after_stale_marker_only_outside_dry_run(
        #[case] dry_run: bool,
        #[case] expected_directory_exists: bool,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups_with_dry_run(root.path(), dry_run);
        let now = Utc::now();
        let session = stopped();
        store::save_session_to(&root.path().join("sessions"), &session).expect("save session");
        let task_dir = root
            .path()
            .join("bg-tasks")
            .join(crate::shared::hex::encode(SESSION_ID.as_bytes()));
        fs::create_dir_all(&task_dir).expect("create task dir");
        let marker = task_dir.join("00000000-0000-4000-8000-000000000001.pending");
        fs::write(&marker, "invalid marker").expect("write stale marker");
        File::open(&marker)
            .expect("stale marker should be opened")
            .set_times(
                FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(10 * 60)),
            )
            .expect("stale marker time should be set");
        followups
            .jobs
            .run_at(Pass::MergedClose, SESSION_ID, Some(now));

        followups.run_due(now, &[], &Config::default()).await;

        assert_eq!(task_dir.exists(), expected_directory_exists);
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

    fn merge_check_of_fixture() -> Vec<(Pass, String)> {
        vec![(Pass::MergedClose, SESSION_ID.to_string())]
    }

    #[rstest]
    #[case::still_idle(with_status(SessionStatus::Paused), true, merge_check_of_fixture())]
    #[case::resumed(with_status(SessionStatus::Running), true, vec![])]
    #[case::closed(with_status(SessionStatus::Ended), true, vec![])]
    #[case::archived(stopped(), false, vec![])]
    #[tokio::test]
    async fn session_waits_on_its_pull_request_only_while_idle(
        #[case] session: Session,
        #[case] listed: bool,
        #[case] expected: Vec<(Pass, String)>,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        found_open_pr(&mut followups, Some(PR_URL));

        followups.observe(&session, listed, Utc::now());

        assert_eq!(followups.subscriptions.watchers_of(PR_URL), expected);
    }

    #[rstest]
    #[tokio::test]
    async fn deleted_session_no_longer_waits_on_its_pull_request() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        followups.observe(&stopped(), true, Utc::now());
        found_open_pr(&mut followups, Some(PR_URL));

        followups.retain(&HashSet::new(), Utc::now());

        assert_eq!(followups.subscriptions.watchers_of(PR_URL), vec![]);
    }

    #[rstest]
    #[case::open(false, &[Some(PR_URL)], merge_check_of_fixture())]
    #[case::no_longer_open(false, &[Some(PR_URL), None], vec![])]
    #[case::open_in_a_dry_run(true, &[Some(PR_URL)], vec![])]
    #[tokio::test]
    async fn check_decides_whether_a_session_waits_on_a_pull_request(
        #[case] dry_run: bool,
        #[case] found: &[Option<&str>],
        #[case] expected: Vec<(Pass, String)>,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        followups.dry_run = dry_run;

        for url in found {
            found_open_pr(&mut followups, *url);
        }

        assert_eq!(followups.subscriptions.watchers_of(PR_URL), expected);
    }

    #[rstest]
    #[case::changed(Followups::check_pull_request, merge_check_of_fixture())]
    #[case::subscription_ended(
        |followups: &mut Followups, url: &str, now| followups.subscription_ended(url, 1, now),
        vec![]
    )]
    #[tokio::test]
    async fn pull_request_event_checks_the_sessions_waiting_on_it(
        #[case] report: fn(&mut Followups, &str, DateTime<Utc>),
        #[case] still_waiting: Vec<(Pass, String)>,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        found_open_pr(&mut followups, Some(PR_URL));

        report(&mut followups, PR_URL, now);

        assert_eq!(
            (
                followups.jobs.take_due(Pass::MergedClose, now),
                followups.subscriptions.watchers_of(PR_URL),
            ),
            (vec![SESSION_ID.to_string()], still_waiting),
        );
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
        let (retried, logged) = capture_json_events(tracing::Level::WARN, || {
            (0..MERGED_CHECK_RETRIES + 2)
                .map(|_| {
                    followups.take_in_check(Ok(unreached()), &[SESSION_ID.to_string()], now);
                    !followups
                        .jobs
                        .take_due(Pass::MergedClose, far_future)
                        .is_empty()
                })
                .collect::<Vec<bool>>()
        });

        let mut expected = vec![true; MERGED_CHECK_RETRIES as usize];
        expected.extend([false, true]);
        let failed = json!({
            "event": "agent.sweep.daemon_pass_failed",
            "pass": "MergedClose",
            "error": "pull requests could not be fetched",
        });
        let mut expected_logs = vec![failed.clone(); MERGED_CHECK_RETRIES as usize];
        expected_logs.extend([
            json!({ "event": "agent.sweep.merged_check_given_up", "session": SESSION_ID }),
            failed.clone(),
            failed,
        ]);
        assert_eq!((retried, logged), (expected, expected_logs));
    }
}
