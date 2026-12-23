//! The wait check of sessions, and following the pull requests they still wait
//! on.

use std::collections::HashMap;

use anyhow::Result;
use chrono::{DateTime, Utc};

use super::super::super::pause::{RETRY_AFTER, after};
use super::super::super::settled_waits::{self, Checked};
use super::super::jobs::Pass;
use super::Followups;
use crate::commands::agent::wait::LiveSource;
use crate::infra::github::GitHubClient;

impl Followups {
    pub(super) async fn check_waits(&mut self, now: DateTime<Utc>) {
        let due = self.jobs.take_due(Pass::WaitCheck, now);
        if due.is_empty() {
            return;
        }
        // Read now, as the passes above can have changed the records.
        let sessions = self.load(Pass::WaitCheck, &due, now);
        let checked = settled_waits::check_waits(
            &self.dirs.sessions,
            &sessions,
            self.dry_run,
            &LiveSource,
            settled_waits::save_message,
        )
        .await;
        self.take_in_waits(checked, now, GitHubClient::get);
    }

    fn take_in_waits(
        &mut self,
        checked: HashMap<String, Checked>,
        now: DateTime<Utc>,
        client: impl Fn() -> Result<&'static GitHubClient>,
    ) {
        for (id, checked) in checked {
            let urls = match checked {
                Checked::Pending(urls) => {
                    // Only pull requests report changes, and even their events can be missed.
                    self.jobs
                        .run_at(Pass::WaitCheck, &id, after(now, RETRY_AFTER));
                    urls
                }
                Checked::Notified => {
                    self.jobs.run_at(Pass::Redelivery, &id, Some(now));
                    Vec::new()
                }
                Checked::NotWaiting => Vec::new(),
            };
            self.subscriptions
                .unwatch_except(Pass::WaitCheck, &id, &urls);
            if !self.dry_run
                && !urls.is_empty()
                && let Ok(client) = client()
            {
                for url in &urls {
                    self.subscriptions.watch(client, Pass::WaitCheck, &id, url);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use rstest::rstest;
    use tempfile::TempDir;

    use super::super::tests::{SESSION_ID, followups, stopped, with_status};
    use super::*;
    use crate::commands::agent::types::SessionStatus;

    const PR_URL: &str = "https://github.com/owner/repo/pull/1";

    /// The task that subscribes never runs in a test that does not await.
    fn take_in(followups: &mut Followups, checked: Checked, now: DateTime<Utc>) {
        let client: &'static GitHubClient = Box::leak(Box::new(
            GitHubClient::with_base_url("http://github.invalid", "test-token").expect("client"),
        ));
        followups.take_in_waits(
            HashMap::from([(SESSION_ID.to_string(), checked)]),
            now,
            || Ok(client),
        );
    }

    fn pending() -> Checked {
        Checked::Pending(vec![PR_URL.to_string()])
    }

    fn wait_check_of_fixture() -> Vec<(Pass, String)> {
        vec![(Pass::WaitCheck, SESSION_ID.to_string())]
    }

    #[rstest]
    #[tokio::test]
    async fn pending_wait_follows_its_pull_request_and_is_checked_again() {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();

        take_in(&mut followups, pending(), now);

        assert_eq!(
            (
                followups.subscriptions.watchers_of(PR_URL),
                followups.next_deadline(),
            ),
            (wait_check_of_fixture(), after(now, RETRY_AFTER)),
        );
    }

    #[rstest]
    #[case::notified(Checked::Notified, vec![SESSION_ID.to_string()])]
    #[case::not_waiting(Checked::NotWaiting, vec![])]
    #[tokio::test]
    async fn finished_wait_is_no_longer_followed(
        #[case] checked: Checked,
        #[case] redelivered: Vec<String>,
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        take_in(&mut followups, pending(), now);

        take_in(&mut followups, checked, now);

        assert_eq!(
            (
                followups.subscriptions.watchers_of(PR_URL),
                followups.jobs.take_due(Pass::Redelivery, now),
            ),
            (vec![], redelivered),
        );
    }

    #[rstest]
    #[case::resumed(|followups: &mut Followups, now| {
        followups.observe(&with_status(SessionStatus::Running), true, now);
    })]
    #[case::removed(|followups: &mut Followups, now| followups.retain(&HashSet::new(), now))]
    #[tokio::test]
    async fn session_that_stops_waiting_is_no_longer_followed(
        #[case] leave: fn(&mut Followups, DateTime<Utc>),
    ) {
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = Utc::now();
        followups.observe(&stopped(), true, now);
        take_in(&mut followups, pending(), now);

        leave(&mut followups, now);

        assert_eq!(
            (
                followups.subscriptions.watchers_of(PR_URL),
                followups
                    .jobs
                    .take_due(Pass::WaitCheck, now + chrono::Duration::days(1)),
            ),
            (vec![], vec![]),
        );
    }
}
