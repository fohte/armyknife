use std::collections::HashMap;

use anyhow::Result;
use chrono::{DateTime, Utc};

use super::Daemon;
use crate::commands::agent::graceful_quit::GracefulQuitRequester;
use crate::commands::agent::signal::{LibcSignalSender, SignalSender};
use crate::commands::agent::sweep::SessionProbe;
use crate::commands::agent::sweep::pause::{self, PauseContext, SweepReport};
use crate::commands::agent::tmux_sync::{LiveTmuxStatusSyncer, TmuxStatusSyncer};
use crate::infra::process::process_start_time;

impl Daemon {
    /// Returns the start times of the processes that the evaluated sessions now
    /// wait for.
    pub(super) fn pause_due(&mut self, now: DateTime<Utc>) -> HashMap<u32, String> {
        let due = self.schedule.take_due_pause(now);
        if due.is_empty() {
            return HashMap::new();
        }
        let evaluated = super::super::with_live_probe(self.dry_run, |probe| {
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
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::Path;
    use std::time::Duration;

    use chrono::{TimeDelta, TimeZone};
    use rstest::{fixture, rstest};
    use tempfile::TempDir;
    use tokio::sync::mpsc;

    use super::super::{Dirs, Followups};
    use super::*;
    use crate::commands::agent::signal::test_support::RecordingSender;
    use crate::commands::agent::store;
    use crate::commands::agent::store::save_session_to;
    use crate::commands::agent::sweep::pause::{RETRY_AFTER, Wait, after};
    use crate::commands::agent::test_support::deferred_stop_delegate;
    use crate::commands::agent::types::{Session, SessionStatus};
    use crate::infra::process::ProcessStartInfo;
    use crate::shared::active_session::{DraftObservation, DraftProbe};
    use crate::shared::config::Config;

    #[fixture]
    fn test_directory() -> TempDir {
        TempDir::new().expect("temp dir")
    }

    fn daemon(sessions_dir: &Path) -> Daemon {
        let (events, _received) = mpsc::unbounded_channel();
        let dirs = Dirs {
            sessions: sessions_dir.to_path_buf(),
            bg_tasks: sessions_dir.join("bg-tasks"),
            crit_sessions: sessions_dir.join("crit-sessions"),
            tmp: sessions_dir.join("tmp"),
        };
        Daemon {
            sessions_dir: sessions_dir.to_path_buf(),
            config: Config::default(),
            dry_run: false,
            pause_timeout: Some(Duration::from_secs(30 * 60)),
            revision: 0,
            unread_changes: false,
            schedule: super::super::Schedule::default(),
            followups: Followups::new(dirs, false, events.clone()),
            watched: std::collections::HashSet::new(),
            events,
        }
    }

    fn stopped(session_id: &str) -> Session {
        Session {
            session_id: session_id.to_string(),
            ..deferred_stop_delegate()
        }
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
    fn keeps_the_deadlines_of_sessions_that_could_not_be_evaluated(test_directory: TempDir) {
        let directory = test_directory;
        let mut daemon = daemon(directory.path());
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
    fn rediscovers_a_paused_process_that_appears_after_a_daemon_evaluation(
        test_directory: TempDir,
    ) {
        let directory = test_directory;
        let now = Utc.with_ymd_and_hms(2100, 1, 1, 0, 0, 0).unwrap();
        let session_id = "fixture-late-paused-process";
        let mut session = stopped(session_id);
        session.status = SessionStatus::Paused;
        session.updated_at = now;
        session.tmux_info = None;
        save_session_to(directory.path(), &session).expect("save paused session");
        let mut daemon = daemon(directory.path());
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
}
