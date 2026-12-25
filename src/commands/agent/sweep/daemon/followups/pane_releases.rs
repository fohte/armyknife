//! Releases the panes of the paused sessions that are due, and schedules when
//! to look at the kept ones again.

use std::time::Duration;

use chrono::{DateTime, Utc};

use super::super::super::configured_pause_timeout;
use super::super::super::pane_release::{self, Outcome, PaneHost};
use super::super::super::pause::after;
use super::super::jobs::Pass;
use super::{Followups, retry_if_failed};
use crate::shared::config::Config;

impl Followups {
    pub(super) fn release_panes(
        &mut self,
        host: &impl PaneHost,
        now: DateTime<Utc>,
        config: &Config,
    ) {
        let due = self.jobs.take_due(Pass::PaneRelease, now);
        if due.is_empty() {
            return;
        }
        let released =
            pane_release::release(&self.dirs.sessions, host, Some(&due), now, self.dry_run);
        let released = retry_if_failed(&mut self.jobs, released, Pass::PaneRelease, &due, now);
        for (id, outcome) in released.into_iter().flatten() {
            let again_at = match outcome {
                Outcome::TooNew(at) => Some(at),
                // A zero timeout must not make the daemon spin.
                Outcome::Kept => after(
                    now,
                    configured_pause_timeout(config).max(Duration::from_secs(60)),
                ),
                Outcome::Released | Outcome::Settled => None,
            };
            self.jobs.run_at(Pass::PaneRelease, &id, again_at);
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use rstest::rstest;
    use tempfile::TempDir;

    use super::super::tests::{SESSION_ID, followups};
    use super::*;
    use crate::commands::agent::sweep::pane_release::testing::{FakeHost, now, paused, save};
    use crate::commands::agent::types::Session;

    #[rstest]
    #[case::released(TimeDelta::hours(1), false, None, None)]
    #[case::record_too_new(TimeDelta::seconds(10), false, None, Some(TimeDelta::seconds(50)))]
    #[case::pane_shown(TimeDelta::hours(1), true, None, Some(TimeDelta::minutes(30)))]
    #[case::pane_shown_with_auto_pause_off(
        TimeDelta::hours(1),
        true,
        Some("10m"),
        Some(TimeDelta::minutes(10))
    )]
    fn paused_pane_is_looked_at_again_only_when_that_can_help(
        #[case] age: TimeDelta,
        #[case] viewed: bool,
        #[case] timeout_with_auto_pause_off: Option<&str>,
        #[case] again_after: Option<TimeDelta>,
    ) {
        let mut config = Config::default();
        if let Some(timeout) = timeout_with_auto_pause_off {
            config.agent.auto_pause.enabled = false;
            config.agent.auto_pause.timeout = timeout.to_string();
        }
        let root = TempDir::new().expect("temp dir");
        let mut followups = followups(root.path());
        let now = now();
        let session = Session {
            updated_at: now - age,
            ..paused(SESSION_ID, "%7")
        };
        save(&root.path().join("sessions"), &session);
        let host = FakeHost::default();
        host.add_shell("%7", SESSION_ID, 100);
        if viewed {
            host.set_viewed("%7");
        }
        followups
            .jobs
            .run_at(Pass::PaneRelease, SESSION_ID, Some(now));

        followups.release_panes(&host, now, &config);

        assert_eq!(
            followups.next_deadline(),
            again_after.map(|delay| now + delay)
        );
    }
}
