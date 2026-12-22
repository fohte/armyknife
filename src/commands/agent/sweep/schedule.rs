//! Which sessions the sweep daemon has to look at next, and when.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, Utc};

use super::super::types::{Engine, Session, SessionStatus};
use super::pause::{Evaluation, RETRY_AFTER, Wait, after};

/// How long a running Codex session stays quiet before its turn status is
/// checked, and how often the check repeats.
const CODEX_QUIET_PERIOD: Duration = Duration::from_secs(5 * 60);

struct Tracked {
    /// Last seen state, which tells the daemon's own writes from new changes.
    record: Session,
    pause: Wait,
    /// No hook reports a failed or interrupted Codex turn, so a running Codex
    /// session is checked once it goes quiet.
    codex_at: Option<DateTime<Utc>>,
}

impl Tracked {
    /// Whether `session` still waits on the pending tasks this wait is for.
    fn waits_on_the_tasks_of(&self, session: &Session) -> bool {
        self.pause != Wait::default()
            && self.record.status == SessionStatus::Stopped
            && session.status == SessionStatus::Stopped
            && session.has_pending_bg_tasks()
            && self.record.pending_bg_task_ids == session.pending_bg_task_ids
            && self.record.pending_agent_task_ids == session.pending_agent_task_ids
    }
}

#[derive(Default)]
pub(super) struct Schedule {
    sessions: BTreeMap<String, Tracked>,
}

impl Schedule {
    /// Takes in a session record. An unchanged record keeps its deadlines.
    /// `pause_timeout` is `None` when auto-pause is off.
    pub(super) fn observe(
        &mut self,
        session: Session,
        now: DateTime<Utc>,
        pause_timeout: Option<Duration>,
    ) {
        if session.archived_at.is_some() || session.status == SessionStatus::Ended {
            self.remove(&session.session_id);
            return;
        }
        let previous = self.sessions.get(&session.session_id);
        if previous.is_some_and(|tracked| tracked.record == session) {
            return;
        }
        let codex_at =
            if session.engine == Engine::Codex && session.status == SessionStatus::Running {
                previous
                    .and_then(|tracked| tracked.codex_at)
                    .max(after(session.updated_at, CODEX_QUIET_PERIOD))
            } else {
                None
            };
        // A subagent's hooks rewrite a Stopped record on every tool call, so
        // the wait is kept instead of looking the process up again each time.
        let kept = previous
            .filter(|tracked| tracked.waits_on_the_tasks_of(&session))
            .map(|tracked| tracked.pause);
        // The marker write wakes the daemon, so preserve a full hook interval
        // before checking the process again.
        let paused_reap_grace = previous
            .filter(|tracked| {
                if tracked.record.status != SessionStatus::Paused
                    || tracked.record.sweep_signaled
                    || session.status != SessionStatus::Paused
                    || !session.sweep_signaled
                {
                    return false;
                }
                let mut previous_record = tracked.record.clone();
                previous_record.sweep_signaled = true;
                previous_record == session
            })
            .map(|_| Wait {
                at: after(now, RETRY_AFTER),
                exit: None,
            })
            .or_else(|| {
                (previous.is_none()
                    && session.status == SessionStatus::Paused
                    && session.sweep_signaled)
                    .then_some(Wait {
                        at: after(now, RETRY_AFTER),
                        exit: None,
                    })
            });
        let pause = kept.or(paused_reap_grace).unwrap_or_else(|| {
            let at = match session.status {
                SessionStatus::Paused => Some(now),
                SessionStatus::Stopped => pause_timeout.and_then(|timeout| {
                    // Stale task ids are cleared once the agent is gone, without
                    // waiting for the idle timeout.
                    if session.has_pending_bg_tasks() {
                        Some(now)
                    } else {
                        after(session.updated_at, timeout)
                    }
                }),
                _ => None,
            };
            Wait { at, exit: None }
        });
        self.sessions.insert(
            session.session_id.clone(),
            Tracked {
                record: session,
                pause,
                codex_at,
            },
        );
    }

    /// Records what evaluating a session for pause found.
    pub(super) fn evaluated(&mut self, session_id: &str, evaluation: Option<Evaluation>) {
        let Some(Evaluation { session, wait }) = evaluation else {
            self.remove(session_id);
            return;
        };
        if let Some(tracked) = self.sessions.get_mut(session_id) {
            tracked.record = session;
            tracked.pause = wait;
        }
    }

    pub(super) fn retry_pause(&mut self, session_id: &str, now: DateTime<Utc>) {
        if let Some(tracked) = self.sessions.get_mut(session_id) {
            tracked.pause.at = after(now, RETRY_AFTER);
        }
    }

    pub(super) fn remove(&mut self, session_id: &str) {
        self.sessions.remove(session_id);
    }

    pub(super) fn retain(&mut self, existing_session_ids: &HashSet<String>) {
        self.sessions
            .retain(|session_id, _| existing_session_ids.contains(session_id));
    }

    /// Takes the sessions due for a pause evaluation. Their deadlines are
    /// cleared: the evaluation sets the next ones.
    pub(super) fn take_due_pause(&mut self, now: DateTime<Utc>) -> Vec<String> {
        self.sessions
            .iter_mut()
            .filter(|(_, tracked)| tracked.pause.at.is_some_and(|at| at <= now))
            .map(|(session_id, tracked)| {
                tracked.pause.at = None;
                session_id.clone()
            })
            .collect()
    }

    /// Takes the Codex sessions due for a turn status check, which repeats
    /// while they stay running.
    pub(super) fn take_due_codex(&mut self, now: DateTime<Utc>) -> Vec<String> {
        self.sessions
            .iter_mut()
            .filter(|(_, tracked)| tracked.codex_at.is_some_and(|at| at <= now))
            .map(|(session_id, tracked)| {
                tracked.codex_at = after(now, CODEX_QUIET_PERIOD);
                session_id.clone()
            })
            .collect()
    }

    /// Processes whose exit a session is waiting for.
    pub(super) fn awaited_exits(&self) -> impl Iterator<Item = u32> {
        self.sessions
            .values()
            .filter_map(|tracked| tracked.pause.exit)
    }

    /// Stops waiting for `pid` to exit, and has the sessions that waited for it
    /// looked at again no later than `look_again_at`.
    pub(super) fn stop_awaiting(&mut self, pid: u32, look_again_at: Option<DateTime<Utc>>) {
        for tracked in self.sessions.values_mut() {
            if tracked.pause.exit == Some(pid) {
                tracked.pause = Wait {
                    at: tracked.pause.at.into_iter().chain(look_again_at).min(),
                    exit: None,
                };
            }
        }
    }

    pub(super) fn next_deadline(&self) -> Option<DateTime<Utc>> {
        self.sessions
            .values()
            .flat_map(|tracked| [tracked.pause.at, tracked.codex_at])
            .flatten()
            .min()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use chrono::{TimeDelta, TimeZone};
    use rstest::rstest;

    use super::*;
    use crate::commands::agent::test_support::deferred_stop_delegate;

    const TIMEOUT: Option<Duration> = Some(Duration::from_secs(30 * 60));
    const ID: &str = "fixture-delegate";

    fn minutes(minutes: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 1, 9, 0, 0).unwrap() + TimeDelta::minutes(minutes)
    }

    fn session(status: SessionStatus, engine: Engine) -> Session {
        Session {
            status,
            engine,
            updated_at: minutes(0),
            ..deferred_stop_delegate()
        }
    }

    fn with_pending_task(mut session: Session) -> Session {
        session
            .pending_bg_task_ids
            .insert("fixture-task".to_string());
        session
    }

    fn ids(listed: bool) -> Vec<String> {
        listed.then(|| ID.to_string()).into_iter().collect()
    }

    #[rstest]
    #[case::stopped(
        session(SessionStatus::Stopped, Engine::Claude),
        TIMEOUT,
        Some(30),
        true,
        false
    )]
    #[case::paused(
        session(SessionStatus::Paused, Engine::Claude),
        TIMEOUT,
        Some(1),
        true,
        false
    )]
    #[case::stopped_with_pending_task(
        with_pending_task(session(SessionStatus::Stopped, Engine::Claude)),
        TIMEOUT,
        Some(1),
        true,
        false
    )]
    #[case::auto_pause_off(
        session(SessionStatus::Stopped, Engine::Claude),
        None,
        None,
        false,
        false
    )]
    #[case::running_claude(
        session(SessionStatus::Running, Engine::Claude),
        TIMEOUT,
        None,
        false,
        false
    )]
    #[case::running_codex(
        session(SessionStatus::Running, Engine::Codex),
        TIMEOUT,
        Some(5),
        false,
        true
    )]
    #[case::ended(
        session(SessionStatus::Ended, Engine::Codex),
        TIMEOUT,
        None,
        false,
        false
    )]
    fn schedules_an_observed_record(
        #[case] record: Session,
        #[case] pause_timeout: Option<Duration>,
        #[case] deadline: Option<i64>,
        #[case] pause: bool,
        #[case] codex: bool,
    ) {
        let mut schedule = Schedule::default();

        schedule.observe(record, minutes(1), pause_timeout);

        assert_eq!(
            (
                schedule.next_deadline(),
                schedule.take_due_pause(minutes(1000)),
                schedule.take_due_codex(minutes(1000)),
            ),
            (deadline.map(minutes), ids(pause), ids(codex)),
        );
    }

    #[rstest]
    fn gives_a_paused_process_a_sweep_interval_after_arming_reap() {
        let paused = session(SessionStatus::Paused, Engine::Claude);
        let mut schedule = Schedule::default();
        schedule.observe(paused.clone(), minutes(30), TIMEOUT);

        let armed = Session {
            sweep_signaled: true,
            ..paused
        };
        schedule.observe(armed, minutes(30), TIMEOUT);

        assert_eq!(
            (
                schedule.next_deadline(),
                schedule.take_due_pause(minutes(34)),
                schedule.take_due_pause(minutes(35)),
            ),
            (Some(minutes(35)), Vec::new(), ids(true)),
        );
    }

    #[rstest]
    fn gives_a_marked_paused_process_a_grace_after_daemon_restart() {
        let mut marked = session(SessionStatus::Paused, Engine::Claude);
        marked.sweep_signaled = true;
        let mut schedule = Schedule::default();

        schedule.observe(marked, minutes(30), TIMEOUT);

        assert_eq!(
            (
                schedule.next_deadline(),
                schedule.take_due_pause(minutes(34)),
                schedule.take_due_pause(minutes(35)),
            ),
            (Some(minutes(35)), Vec::new(), ids(true)),
        );
    }

    #[rstest]
    fn schedules_paused_process_reaping_when_auto_pause_is_disabled() {
        let mut schedule = Schedule::default();
        let mut paused = session(SessionStatus::Paused, Engine::Claude);
        paused.session_id = "fixture-paused-session".to_string();
        let mut stopped = session(SessionStatus::Stopped, Engine::Claude);
        stopped.session_id = "fixture-stopped-session".to_string();
        schedule.observe(paused, minutes(30), None);
        schedule.observe(stopped, minutes(30), None);

        assert_eq!(
            (
                schedule.next_deadline(),
                schedule.take_due_pause(minutes(30)),
                schedule.take_due_pause(minutes(30)),
            ),
            (
                Some(minutes(30)),
                vec!["fixture-paused-session".to_string()],
                Vec::new(),
            ),
        );
    }

    #[rstest]
    #[case::own_write_keeps_the_evaluated_deadline(0, 90)]
    #[case::new_change_replaces_it(10, 40)]
    fn keeps_an_evaluated_deadline_until_the_record_changes(
        #[case] updated_at: i64,
        #[case] expected: i64,
    ) {
        let stopped = session(SessionStatus::Stopped, Engine::Claude);
        let mut schedule = Schedule::default();
        schedule.observe(stopped.clone(), minutes(0), TIMEOUT);
        schedule.evaluated(
            ID,
            Some(Evaluation {
                session: stopped.clone(),
                wait: Wait {
                    at: Some(minutes(90)),
                    exit: None,
                },
            }),
        );

        let observed = Session {
            updated_at: minutes(updated_at),
            ..stopped
        };
        schedule.observe(observed, minutes(updated_at), TIMEOUT);

        assert_eq!(schedule.next_deadline(), Some(minutes(expected)));
    }

    #[rstest]
    #[case::only_activity_changed(
        Wait { at: None, exit: Some(4242) },
        "fixture-task",
        false,
        vec![4242]
    )]
    #[case::pending_tasks_changed(
        Wait { at: None, exit: Some(4242) },
        "fixture-other-task",
        true,
        vec![]
    )]
    #[case::nothing_awaited(Wait::default(), "fixture-task", true, vec![])]
    fn looks_a_process_up_again_only_when_there_is_something_to_learn(
        #[case] wait: Wait,
        #[case] task_id: &str,
        #[case] due: bool,
        #[case] awaited: Vec<u32>,
    ) {
        let waiting = with_pending_task(session(SessionStatus::Stopped, Engine::Claude));
        let mut schedule = Schedule::default();
        schedule.observe(waiting.clone(), minutes(0), TIMEOUT);
        schedule.evaluated(
            ID,
            Some(Evaluation {
                session: waiting.clone(),
                wait,
            }),
        );

        let rewritten = Session {
            updated_at: minutes(1),
            pending_bg_task_ids: BTreeSet::from([task_id.to_string()]),
            ..waiting
        };
        schedule.observe(rewritten, minutes(1), TIMEOUT);

        assert_eq!(
            (
                schedule.take_due_pause(minutes(1)),
                schedule.awaited_exits().collect::<Vec<_>>(),
            ),
            (ids(due), awaited),
        );
    }

    #[rstest]
    #[case::sets_when_to_look_again(None, 4242, Some(6), vec![])]
    #[case::keeps_an_earlier_deadline(Some(3), 4242, Some(3), vec![])]
    #[case::leaves_other_processes(None, 999, None, vec![4242])]
    fn stops_awaiting_a_process(
        #[case] deadline: Option<i64>,
        #[case] pid: u32,
        #[case] expected_deadline: Option<i64>,
        #[case] awaited: Vec<u32>,
    ) {
        let stopped = session(SessionStatus::Stopped, Engine::Claude);
        let mut schedule = Schedule::default();
        schedule.observe(stopped.clone(), minutes(0), TIMEOUT);
        schedule.evaluated(
            ID,
            Some(Evaluation {
                session: stopped,
                wait: Wait {
                    at: deadline.map(minutes),
                    exit: Some(4242),
                },
            }),
        );

        schedule.stop_awaiting(pid, Some(minutes(6)));

        assert_eq!(
            (
                schedule.next_deadline(),
                schedule.awaited_exits().collect::<Vec<_>>(),
            ),
            (expected_deadline.map(minutes), awaited),
        );
    }

    #[rstest]
    fn repeats_the_codex_check_while_the_session_stays_running() {
        let mut schedule = Schedule::default();
        schedule.observe(
            session(SessionStatus::Running, Engine::Codex),
            minutes(0),
            TIMEOUT,
        );

        let taken = schedule.take_due_codex(minutes(7));

        assert_eq!(
            (taken, schedule.next_deadline()),
            (ids(true), Some(minutes(12))),
        );
    }

    #[rstest]
    fn forgets_sessions_that_left_the_store() {
        let mut schedule = Schedule::default();
        schedule.observe(
            session(SessionStatus::Stopped, Engine::Claude),
            minutes(0),
            TIMEOUT,
        );

        schedule.retain(&HashSet::new());

        assert_eq!(schedule.next_deadline(), None);
    }
}
