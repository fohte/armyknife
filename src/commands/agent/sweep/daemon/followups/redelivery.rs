//! Redelivery of the messages saved for a session, and when to try it again.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};

use super::super::super::pause::{RETRY_AFTER, after};
use super::super::super::undelivered_redelivery;
use super::super::jobs::Pass;
use super::Followups;
use crate::commands::agent::bg;

impl Followups {
    pub(super) fn redeliver(&mut self, now: DateTime<Utc>) {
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
        let (started, unscanned) = undelivered_redelivery::spawn_recent_among(
            sessions,
            &self.dirs.undelivered,
            self.dry_run,
        );
        // A redelivery can fail with no event to follow. The look that finds no
        // recent message left starts nothing, which ends the retries.
        for id in started.iter().chain(&unscanned) {
            self.jobs
                .run_at(Pass::Redelivery, id, after(now, RETRY_AFTER));
        }
    }

    /// The task IDs of the recently saved messages of the session.
    pub(super) fn recent_messages(&self, session_id: &str) -> BTreeSet<String> {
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
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    use rstest::rstest;
    use tempfile::TempDir;
    use uuid::Uuid;

    use super::super::tests::{SESSION_ID, followups, followups_with_dry_run, scheduled, stopped};
    use super::*;
    use crate::commands::agent::store;
    use crate::commands::agent::types::Session;

    const EARLIER_MESSAGE: &str = "a1b2c3d4-e5f6-4789-8abc-def012345678";
    const LATER_MESSAGE: &str = "b2c3d4e5-f607-489a-bcde-f0123456789a";

    /// Saves a message under `undelivered` as of `age` ago.
    fn save_message(undelivered: &Path, session_id: &str, task_id: &str, age: Duration) {
        let dir = undelivered.join(crate::shared::hex::encode(session_id.as_bytes()));
        fs::create_dir_all(&dir).expect("create undelivered dir");
        fs::File::create(dir.join(task_id))
            .and_then(|file| file.set_modified(SystemTime::now() - age))
            .expect("write message");
    }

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
        let undelivered = root.path().join("undelivered");
        let mut followups = followups(root.path());
        let now = Utc::now();
        if let Some(age) = seen_before {
            save_message(&undelivered, SESSION_ID, EARLIER_MESSAGE, age);
        }
        followups.observe(&stopped(), true, now);
        scheduled(&mut followups);
        // As after a check that found the process.
        followups.jobs.watch(Pass::DeadSession, SESSION_ID, [4242]);
        if let Some(age) = saved_after {
            save_message(&undelivered, SESSION_ID, LATER_MESSAGE, age);
        }

        followups.observe(&stopped(), true, now);

        assert_eq!(scheduled(&mut followups), expected);
    }

    enum Messages {
        Saved { age: Duration },
        Nothing,
        Unreadable,
    }

    #[rstest]
    #[case::message_left(Messages::Saved { age: Duration::ZERO }, true)]
    #[case::no_message(Messages::Nothing, false)]
    #[case::only_an_old_message(Messages::Saved { age: Duration::from_secs(25 * 60 * 60) }, false)]
    #[case::messages_unreadable(Messages::Unreadable, true)]
    fn redelivery_is_tried_again_while_a_recent_message_may_remain(
        #[case] messages: Messages,
        #[case] expected: bool,
    ) {
        let root = TempDir::new().expect("temp dir");
        let undelivered = root.path().join("undelivered");
        // Keeps the retry from starting a process.
        let mut followups = followups_with_dry_run(root.path(), true);
        let now = Utc::now();
        // Orphaned workers are still looked up in the default cache, which all tests share.
        let session = Session {
            session_id: format!("fixture-{}", Uuid::new_v4()),
            ..stopped()
        };
        store::save_session_to(&root.path().join("sessions"), &session).expect("save session");
        match messages {
            Messages::Saved { age } => {
                save_message(&undelivered, &session.session_id, EARLIER_MESSAGE, age);
            }
            Messages::Nothing => {}
            // A file where the session's directory belongs fails the scan.
            Messages::Unreadable => {
                fs::create_dir_all(&undelivered).expect("create undelivered dir");
                let name = crate::shared::hex::encode(session.session_id.as_bytes());
                fs::write(undelivered.join(name), "").expect("write file");
            }
        }
        followups
            .jobs
            .run_at(Pass::Redelivery, &session.session_id, Some(now));

        followups.redeliver(now);

        assert_eq!(
            followups.next_deadline(),
            expected.then(|| after(now, RETRY_AFTER)).flatten()
        );
    }
}
