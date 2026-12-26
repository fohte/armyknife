use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use chrono::{DateTime, TimeDelta, Utc};

use super::super::{
    bg_tasks, parent_notification, store, types::Session, unreported_stop_notification,
};
use crate::infra::process::is_process_alive;
use crate::shared::config::AgentConfig;

const QUIET_PERIOD: TimeDelta = TimeDelta::minutes(30);
/// Longer, as work still running usually brings the delegate back by itself.
const BUSY_QUIET_PERIOD: TimeDelta = TimeDelta::hours(2);

/// The earliest time to look at each held record again. Without it, a wait that
/// has just ended would be reported before the delegate gets to resume.
pub(super) type Rechecks = HashMap<String, DateTime<Utc>>;

/// `a agent bg run` tasks are not part of the stored record. Their registry is
/// read without its lock, which is taken before the store's elsewhere.
fn has_work_running(session: &Session, tasks_root: &Path) -> bool {
    session.has_pending_bg_tasks()
        || match bg_tasks::marker_pids_in(tasks_root, &session.session_id) {
            Ok(pids) => pids.is_some_and(|pids| pids.into_iter().any(is_process_alive)),
            Err(error) => {
                tracing::warn!(
                    event = "agent.bg_run.registry_read_failed",
                    session = %session.session_id,
                    error = %format!("{error:#}"),
                );
                true
            }
        }
}

fn judge(
    record: &store::PendingDeferredStop,
    agent_config: &AgentConfig,
    tasks_root: &Path,
    rechecks: &Rechecks,
) -> store::DeferredStopVerdict {
    use store::DeferredStopOutcome::{Discard, Keep, Notify};

    let owing = record
        .delegate
        .as_ref()
        .filter(|session| !session.is_done(agent_config));
    let (outcome, quiet) = match owing {
        None => (Discard, QUIET_PERIOD),
        Some(session) if session.is_waiting_on_others() => (Keep, QUIET_PERIOD),
        Some(session) if has_work_running(session, tasks_root) => (Notify, BUSY_QUIET_PERIOD),
        Some(_) => (Notify, QUIET_PERIOD),
    };
    let due = record.last_activity + quiet;
    store::DeferredStopVerdict {
        due: rechecks
            .get(&record.session_id)
            .map_or(due, |&recheck| due.max(recheck)),
        outcome,
    }
}

/// Returns when the next pending record is due.
pub(super) fn next_due(
    sessions_dir: &Path,
    agent_config: &AgentConfig,
    rechecks: &Rechecks,
) -> Result<Option<DateTime<Utc>>> {
    next_due_at(
        sessions_dir,
        agent_config,
        &bg_tasks::tasks_dir()?,
        rechecks,
    )
}

fn next_due_at(
    sessions_dir: &Path,
    agent_config: &AgentConfig,
    tasks_root: &Path,
    rechecks: &Rechecks,
) -> Result<Option<DateTime<Utc>>> {
    store::next_deferred_stop_due(sessions_dir, |record| {
        judge(record, agent_config, tasks_root, rechecks)
    })
}

pub(super) fn notify_ready(
    sessions_dir: &Path,
    agent_config: &AgentConfig,
    rechecks: &mut Rechecks,
    dry_run: bool,
) -> Result<usize> {
    notify_ready_at(
        sessions_dir,
        agent_config,
        &bg_tasks::tasks_dir()?,
        rechecks,
        Utc::now(),
        dry_run,
        |stop, message| {
            parent_notification::spawn(&stop.session_id, &stop.parent_session_id, message);
        },
    )
}

fn notify_ready_at(
    sessions_dir: &Path,
    agent_config: &AgentConfig,
    tasks_root: &Path,
    rechecks: &mut Rechecks,
    now: DateTime<Utc>,
    dry_run: bool,
    mut notify: impl FnMut(&store::DeferredStop, &str),
) -> Result<usize> {
    let Some(template) = agent_config.unreported_stop_notification.as_deref() else {
        return Ok(0);
    };
    if dry_run {
        return Ok(0);
    }
    let mature = store::take_mature_deferred_stops(sessions_dir, now, |record| {
        let verdict = judge(record, agent_config, tasks_root, rechecks);
        if verdict.outcome == store::DeferredStopOutcome::Keep && verdict.due <= now {
            rechecks.insert(record.session_id.clone(), now + QUIET_PERIOD);
        }
        verdict
    })?;
    let mut notified = 0;
    for stop in mature {
        let message = unreported_stop_notification::render(
            template,
            &stop.session_id,
            stop.last_message.as_deref().unwrap_or_default(),
        );
        tracing::info!(
            event = "agent.sweep.deferred_unreported_stop_notified",
            session = %stop.session_id,
            parent_session = %stop.parent_session_id,
            stopped_at = %stop.stopped_at,
        );
        notify(&stop, &message);
        notified += 1;
    }
    Ok(notified)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::{TimeZone, Utc};
    use indoc::indoc;
    use rstest::fixture;
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::store::{record_deferred_stop, save_session_to};
    use crate::commands::agent::test_support::{deferred_stop_delegate, wait_status};
    use crate::commands::agent::types::{Engine, SessionStatus};
    use crate::shared::config::{AgentStatusConfig, AgentStatusState};

    const TEMPLATE: &str = indoc! {"
        <delegation-update>
        Session: {session_id}
        Last message: {last_message}
        </delegation-update>"
    };

    #[fixture]
    fn sessions_dir() -> TempDir {
        TempDir::new().expect("temporary directory should be created")
    }

    fn stopped_delegate() -> Session {
        let mut session = deferred_stop_delegate();
        session.last_message = Some("A fictional progress summary.".to_string());
        session
    }

    fn record(session: &Session, sessions_dir: &TempDir, stopped_at: chrono::DateTime<Utc>) {
        save_session_to(sessions_dir.path(), session).unwrap();
        record_deferred_stop(sessions_dir.path(), session, "fixture-parent", stopped_at).unwrap();
    }

    fn agent_config() -> AgentConfig {
        let mut config = AgentConfig {
            unreported_stop_notification: Some(TEMPLATE.to_string()),
            ..AgentConfig::default()
        };
        config.statuses.insert(
            "finished_work".to_string(),
            AgentStatusConfig {
                state: AgentStatusState::Done,
            },
        );
        config
    }

    fn sweep(
        sessions_dir: &TempDir,
        rechecks: &mut Rechecks,
        now: DateTime<Utc>,
        dry_run: bool,
        notify: impl FnMut(&store::DeferredStop, &str),
    ) -> usize {
        notify_ready_at(
            sessions_dir.path(),
            &agent_config(),
            &sessions_dir.path().join("bg-tasks"),
            rechecks,
            now,
            dry_run,
            notify,
        )
        .unwrap()
    }

    fn at_minute(minutes: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 1, 9, 0, 0).unwrap() + TimeDelta::minutes(minutes)
    }

    /// Sweeps at each minute after the Stop, and returns those that notified.
    fn notified_minutes(
        sessions_dir: &TempDir,
        rechecks: &mut Rechecks,
        minutes: &[i64],
    ) -> Vec<i64> {
        minutes
            .iter()
            .copied()
            .filter(|&minute| {
                sweep(sessions_dir, rechecks, at_minute(minute), false, |_, _| {}) > 0
            })
            .collect()
    }

    fn next_due_minute(sessions_dir: &TempDir, rechecks: &Rechecks) -> Option<i64> {
        next_due_at(
            sessions_dir.path(),
            &agent_config(),
            &sessions_dir.path().join("bg-tasks"),
            rechecks,
        )
        .unwrap()
        .map(|due| (due - at_minute(0)).num_minutes())
    }

    #[derive(Clone, Copy)]
    enum State {
        Idle,
        Done,
        CritReview,
        DraftReview,
        UnsettledWait,
        SettledWait,
        UnregisteredWait,
        BackgroundTask,
        Subagent,
        BackgroundRun,
        WaitWithBackgroundTask,
    }

    fn apply(state: State, session: &mut Session, sessions_dir: &TempDir) {
        match state {
            State::Idle => {}
            State::Done => session.agent_status = Some(wait_status("finished_work", None)),
            State::CritReview => session.crit_urls = vec!["http://localhost:1234".to_string()],
            State::DraftReview => {
                session
                    .pending_human_review_ids
                    .insert("fixture-review".to_string());
            }
            State::UnsettledWait => {
                session.agent_status = Some(wait_status("wait", Some(false)));
            }
            State::SettledWait => session.agent_status = Some(wait_status("wait", Some(true))),
            State::UnregisteredWait => session.agent_status = Some(wait_status("wait", None)),
            State::BackgroundTask => {
                session
                    .pending_bg_task_ids
                    .insert("fixture-task".to_string());
            }
            State::Subagent => {
                session
                    .pending_agent_task_ids
                    .insert("fixture-agent".to_string());
            }
            State::BackgroundRun => {
                let directory = sessions_dir
                    .path()
                    .join("bg-tasks")
                    .join(crate::shared::hex::encode(session.session_id.as_bytes()));
                std::fs::create_dir_all(&directory).unwrap();
                std::fs::write(
                    directory.join(format!("{}.pending", uuid::Uuid::new_v4())),
                    serde_json::json!({
                        "parent_pid": std::process::id(),
                        "worker_pid": null,
                        "command_pid": null,
                    })
                    .to_string(),
                )
                .unwrap();
            }
            State::WaitWithBackgroundTask => {
                apply(State::UnsettledWait, session, sessions_dir);
                apply(State::BackgroundTask, session, sessions_dir);
            }
        }
    }

    #[rstest::rstest]
    #[case::idle(State::Idle, vec![30], None)]
    #[case::done(State::Done, vec![], None)]
    #[case::crit_review(State::CritReview, vec![], Some(210))]
    #[case::draft_review(State::DraftReview, vec![], Some(210))]
    #[case::unsettled_wait(State::UnsettledWait, vec![], Some(210))]
    #[case::settled_wait(State::SettledWait, vec![30], None)]
    #[case::unregistered_wait(State::UnregisteredWait, vec![30], None)]
    #[case::background_task(State::BackgroundTask, vec![120], None)]
    #[case::subagent(State::Subagent, vec![120], None)]
    #[case::background_run(State::BackgroundRun, vec![120], None)]
    #[case::wait_with_background_task(State::WaitWithBackgroundTask, vec![], Some(210))]
    fn notifies_according_to_what_the_delegate_stopped_on(
        #[case] state: State,
        #[case] expected: Vec<i64>,
        #[case] expected_next_due: Option<i64>,
        #[values(Engine::Claude, Engine::Codex)] engine: Engine,
        sessions_dir: TempDir,
    ) {
        let mut session = stopped_delegate();
        session.engine = engine;
        apply(state, &mut session, &sessions_dir);
        record(&session, &sessions_dir, at_minute(0));
        let mut rechecks = Rechecks::new();

        let notified = notified_minutes(&sessions_dir, &mut rechecks, &[29, 30, 119, 120, 180]);

        assert_eq!(
            (notified, next_due_minute(&sessions_dir, &rechecks)),
            (expected, expected_next_due),
        );
    }

    #[rstest::rstest]
    #[case::wait_ends(State::UnsettledWait, &[45, 59, 60], vec![60])]
    #[case::background_work_ends(State::BackgroundTask, &[45], vec![45])]
    fn follows_a_change_after_an_earlier_sweep(
        #[case] state: State,
        #[case] later_sweeps: &[i64],
        #[case] expected: Vec<i64>,
        sessions_dir: TempDir,
    ) {
        let mut session = stopped_delegate();
        apply(state, &mut session, &sessions_dir);
        record(&session, &sessions_dir, at_minute(0));
        let mut rechecks = Rechecks::new();
        let earlier = notified_minutes(&sessions_dir, &mut rechecks, &[30]);

        session.agent_status = None;
        session.pending_bg_task_ids.clear();
        save_session_to(sessions_dir.path(), &session).unwrap();
        let later = notified_minutes(&sessions_dir, &mut rechecks, later_sweeps);

        assert_eq!((earlier, later), (vec![], expected));
    }

    #[rstest::rstest]
    #[case::mature_stopped(Utc.with_ymd_and_hms(2026, 10, 1, 9, 30, 0).unwrap(), SessionStatus::Stopped, 1)]
    #[case::too_early(Utc.with_ymd_and_hms(2026, 10, 1, 9, 29, 59).unwrap(), SessionStatus::Stopped, 0)]
    #[case::mature_paused(Utc.with_ymd_and_hms(2026, 10, 1, 9, 30, 0).unwrap(), SessionStatus::Paused, 1)]
    fn sends_a_single_existing_template_notification(
        #[case] now: chrono::DateTime<Utc>,
        #[case] status: SessionStatus,
        #[case] expected_count: usize,
        sessions_dir: TempDir,
    ) {
        let mut session = stopped_delegate();
        session.status = status;
        let stopped_at = Utc.with_ymd_and_hms(2026, 10, 1, 9, 0, 0).unwrap();
        record(&session, &sessions_dir, stopped_at);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let calls_for_notify = Arc::clone(&calls);
        let mut rechecks = Rechecks::new();

        let notified = sweep(
            &sessions_dir,
            &mut rechecks,
            now,
            false,
            move |stop, message| {
                calls_for_notify
                    .lock()
                    .unwrap()
                    .push((stop.parent_session_id.clone(), message.to_string()))
            },
        );
        let next_sweep_count = sweep(&sessions_dir, &mut rechecks, now, false, |_, _| {
            panic!("a consumed deferred record must not be notified again")
        });

        assert_eq!(
            (notified, next_sweep_count, calls.lock().unwrap().clone()),
            (
                expected_count,
                0,
                if expected_count == 1 {
                    vec![(
                        "fixture-parent".to_string(),
                        indoc! {"
                            <delegation-update>
                            Session: fixture-delegate
                            Last message: A fictional progress summary.
                            </delegation-update>"
                        }
                        .to_string(),
                    )]
                } else {
                    Vec::new()
                },
            ),
        );
    }

    #[rstest::rstest]
    #[case::running(SessionStatus::Running)]
    #[case::waiting_for_input(SessionStatus::WaitingInput)]
    fn drops_a_mature_record_after_the_delegate_resumes(
        #[case] status: SessionStatus,
        sessions_dir: TempDir,
    ) {
        let mut session = stopped_delegate();
        let stopped_at = Utc.with_ymd_and_hms(2026, 10, 1, 9, 0, 0).unwrap();
        record(&session, &sessions_dir, stopped_at);
        session.status = status;
        save_session_to(sessions_dir.path(), &session).unwrap();

        let notified = sweep(
            &sessions_dir,
            &mut Rechecks::new(),
            stopped_at + chrono::Duration::minutes(31),
            false,
            |_, _| panic!("a resumed delegate must not be notified"),
        );

        assert_eq!(notified, 0);
    }

    #[rstest::rstest]
    fn dry_run_does_not_consume_deferred_records(sessions_dir: TempDir) {
        let session = stopped_delegate();
        let stopped_at = Utc.with_ymd_and_hms(2026, 10, 1, 9, 0, 0).unwrap();
        record(&session, &sessions_dir, stopped_at);
        let mut rechecks = Rechecks::new();
        let now = stopped_at + chrono::Duration::minutes(31);

        let dry_run_count = sweep(&sessions_dir, &mut rechecks, now, true, |_, _| {
            panic!("dry run must not send a notification")
        });
        let actual_count = sweep(&sessions_dir, &mut rechecks, now, false, |_, _| {});

        assert_eq!((dry_run_count, actual_count), (0, 1));
    }
}
