use std::path::Path;

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Duration, Utc};

use super::store;
use crate::commands::agent::stop::StopOutcome;
use crate::commands::agent::types::{Engine, Session, SessionStatus};

#[derive(Debug, thiserror::Error)]
#[error("session cannot be restarted")]
pub(in crate::commands::agent::watch_web) struct SessionNotRestartableError;

#[derive(Debug, thiserror::Error)]
#[error("agent is not running")]
pub(in crate::commands::agent::watch_web) struct AgentNotRunningError;

pub(in crate::commands::agent::watch_web) fn stopped_restart_grace_remaining(
    updated_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Option<std::time::Duration> {
    (Duration::seconds(10) - now.signed_duration_since(updated_at))
        .to_std()
        .ok()
}

/// Whether a restart loses no work. Unlike `Session::is_idle`, this counts a failed turn.
pub(in crate::commands::agent::watch_web) fn has_no_work_to_lose(session: &Session) -> bool {
    session.is_idle()
        || (session.status == SessionStatus::Failed
            && !session.has_active_work(session.status)
            && !session.has_pending_permission_requests())
}

/// Statuses a turn may start from as soon as a message arrives, which shows only in `updated_at`.
pub(in crate::commands::agent::watch_web) fn may_be_starting_turn(status: SessionStatus) -> bool {
    matches!(status, SessionStatus::Stopped | SessionStatus::Failed)
}

pub(super) trait Host: Send + Sync {
    fn stop_agent(&self, session: &Session) -> Result<StopOutcome>;
    fn respawn_session(&self, session: &Session, stop_outcome: StopOutcome) -> Result<()>;
}

pub(super) struct LiveHost;

impl Host for LiveHost {
    fn stop_agent(&self, session: &Session) -> Result<StopOutcome> {
        verify_pane_binding(session)?;
        crate::commands::agent::stop::stop_agent(session, session.engine == Engine::Codex)
    }

    fn respawn_session(&self, session: &Session, stop_outcome: StopOutcome) -> Result<()> {
        crate::commands::agent::resume::respawn_restarted_session(
            session,
            stop_outcome == StopOutcome::Stopped,
        )
        .map(|_| ())
        .map_err(anyhow::Error::from)
    }
}

fn verify_pane_binding(session: &Session) -> Result<()> {
    let Some(tmux_info) = session.tmux_info.as_ref() else {
        return Err(anyhow::Error::new(SessionNotRestartableError));
    };
    let socket_path = tmux_info.socket_path.as_deref();
    let recorded_session_id = crate::commands::agent::types::resolve_session_option(|option| {
        crate::infra::tmux::get_pane_option_for_socket(socket_path, &tmux_info.pane_id, option)
    });
    ensure!(
        recorded_session_id.as_deref() == Some(session.session_id.as_str()),
        "session pane is no longer bound to this session"
    );
    Ok(())
}

pub(in crate::commands::agent::watch_web) fn can_restart(session: &Session) -> bool {
    matches!(session.engine, Engine::Claude | Engine::Codex)
        && session.status != SessionStatus::Ended
        && session.archived_at.is_none()
        && session.tmux_info.is_some()
        && !session.sweep_signaled
}

pub(in crate::commands::agent::watch_web) fn restart_session(
    sessions_dir: &Path,
    session: &Session,
    host: &dyn Host,
) -> Result<()> {
    let _wake_lock = store::lock_session_for_wake(sessions_dir, &session.session_id)?;
    let session = store::load_session_from(sessions_dir, &session.session_id)?
        .context("session no longer exists")?;
    ensure!(can_restart(&session), SessionNotRestartableError);
    ensure!(
        restart_session_locked(sessions_dir, &session, host, false, None)?,
        SessionNotRestartableError
    );
    Ok(())
}

pub(super) fn restart_session_when_idle(
    sessions_dir: &Path,
    session: &Session,
    host: &dyn Host,
    is_idle: impl FnOnce(&Session) -> bool,
) -> Result<bool> {
    let _wake_lock = store::lock_session_for_wake(sessions_dir, &session.session_id)?;
    let Some(session) = store::load_session_from(sessions_dir, &session.session_id)? else {
        return Ok(false);
    };
    if !can_restart(&session) || !has_no_work_to_lose(&session) || !is_idle(&session) {
        return Ok(false);
    }
    restart_session_locked(sessions_dir, &session, host, true, Some(session.updated_at))
}

fn restart_session_locked(
    sessions_dir: &Path,
    session: &Session,
    host: &dyn Host,
    require_idle: bool,
    expected_updated_at: Option<DateTime<Utc>>,
) -> Result<bool> {
    ensure!(
        session.cwd.is_dir(),
        "session working directory does not exist: {}",
        session.cwd.display()
    );

    let Some(session) = mark_restart_started(
        sessions_dir,
        &session.session_id,
        require_idle,
        expected_updated_at,
    )?
    else {
        return Ok(false);
    };
    let stop_outcome = match host.stop_agent(&session) {
        Ok(outcome) => outcome,
        Err(error) => {
            return Err(error_after_clearing_restart_marker(
                sessions_dir,
                &session.session_id,
                error,
                "stop failed",
            ));
        }
    };

    if stop_outcome == StopOutcome::NotStopped {
        return Err(error_after_clearing_restart_marker(
            sessions_dir,
            &session.session_id,
            anyhow::Error::new(AgentNotRunningError),
            "the agent was not running",
        ));
    }

    if let Err(error) = pause_session_after_stop(sessions_dir, &session.session_id)
        .context("could not persist the paused session after stopping the agent")
    {
        return Err(error_after_clearing_restart_marker(
            sessions_dir,
            &session.session_id,
            error,
            "pausing failed",
        ));
    }
    host.respawn_session(&session, stop_outcome)?;
    Ok(true)
}

fn mark_restart_started(
    sessions_dir: &Path,
    session_id: &str,
    require_idle: bool,
    expected_updated_at: Option<DateTime<Utc>>,
) -> Result<Option<Session>> {
    let mut marked_session = None;
    store::update_session_in(sessions_dir, session_id, |session| {
        if !can_restart(session)
            || (require_idle
                && (!has_no_work_to_lose(session)
                    || (may_be_starting_turn(session.status)
                        && expected_updated_at.as_ref() != Some(&session.updated_at))))
        {
            return false;
        }
        session.sweep_signaled = true;
        session.updated_at = Utc::now();
        marked_session = Some(session.clone());
        true
    })?;
    Ok(marked_session)
}

fn clear_restart_marker(sessions_dir: &Path, session_id: &str) -> Result<()> {
    store::update_session_in(sessions_dir, session_id, |session| {
        if !session.sweep_signaled {
            return false;
        }
        session.sweep_signaled = false;
        session.updated_at = Utc::now();
        true
    })
}

fn error_after_clearing_restart_marker(
    sessions_dir: &Path,
    session_id: &str,
    error: anyhow::Error,
    reason: &str,
) -> anyhow::Error {
    match clear_restart_marker(sessions_dir, session_id) {
        Ok(()) => error,
        Err(marker_error) => error.context(format!(
            "could not clear the restart marker after {reason}: {marker_error:#}"
        )),
    }
}

fn pause_session_after_stop(sessions_dir: &Path, session_id: &str) -> Result<()> {
    store::update_session_in(sessions_dir, session_id, |session| {
        session.status = SessionStatus::Paused;
        session.sweep_signaled = false;
        session.updated_at = Utc::now();
        true
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::Utc;
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::types::TmuxInfo;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum FailurePoint {
        Stop,
        PausePersistence,
        Respawn,
    }

    struct FakeHost {
        calls: Mutex<Vec<String>>,
        failure_point: Option<FailurePoint>,
        stop_outcome: StopOutcome,
    }

    impl Host for FakeHost {
        fn stop_agent(&self, _session: &Session) -> Result<StopOutcome> {
            self.calls.lock().unwrap().push("stop".to_string());
            if self.failure_point == Some(FailurePoint::Stop) {
                anyhow::bail!("agent stop failed");
            }
            Ok(self.stop_outcome)
        }

        fn respawn_session(&self, session: &Session, stop_outcome: StopOutcome) -> Result<()> {
            self.calls.lock().unwrap().push(format!(
                "respawn:{stop_outcome:?}:{}",
                crate::commands::agent::resurrect::resume_command_for_session(session)
            ));
            if self.failure_point == Some(FailurePoint::Respawn) {
                anyhow::bail!("pane respawn failed");
            }
            Ok(())
        }
    }

    #[fixture]
    fn restart_fixture() -> (TempDir, Session) {
        let directory = tempfile::tempdir().unwrap();
        let session = Session {
            session_id: "fixture-session".to_string(),
            cwd: directory.path().to_path_buf(),
            tmux_info: Some(TmuxInfo {
                session_name: "fixture-session".to_string(),
                window_name: "fixture-window".to_string(),
                window_index: 0,
                pane_id: "%17".to_string(),
                socket_path: Some("/fixture/tmux.sock".to_string()),
            }),
            status: SessionStatus::Running,
            engine: Engine::Claude,
            archived_at: None,
            updated_at: Utc::now(),
            ..serde_json::from_value(serde_json::json!({
                "launch_id": null,
                "session_id": "fixture-session",
                "cwd": directory.path(),
                "transcript_path": null,
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-01T00:00:00Z",
                "status": "running",
                "last_message": null
            }))
            .unwrap()
        };
        (directory, session)
    }

    #[rstest]
    #[case::claude(Engine::Claude, "a agent resume fixture-session --engine claude")]
    #[case::codex(Engine::Codex, "a agent resume fixture-session --engine codex")]
    fn restart_stops_then_respawns_with_the_session_resume_command(
        restart_fixture: (TempDir, Session),
        #[case] engine: Engine,
        #[case] expected_resume_command: &str,
    ) {
        let (directory, mut session) = restart_fixture;
        session.engine = engine;
        store::save_session_to(&directory.path().join("sessions"), &session).unwrap();
        let host = FakeHost {
            calls: Mutex::new(Vec::new()),
            failure_point: None,
            stop_outcome: StopOutcome::Stopped,
        };

        let result = restart_session(&directory.path().join("sessions"), &session, &host)
            .map_err(|error| error.to_string());
        let restarted =
            store::load_session_from(&directory.path().join("sessions"), &session.session_id)
                .unwrap()
                .unwrap();
        assert_eq!(
            (
                result,
                host.calls.into_inner().unwrap(),
                restarted.status,
                restarted.sweep_signaled,
            ),
            (
                Ok(()),
                vec![
                    "stop".to_string(),
                    format!("respawn:Stopped:{expected_resume_command}"),
                ],
                SessionStatus::Paused,
                false,
            ),
        );
    }

    #[rstest]
    fn deferred_restart_rechecks_status_after_acquiring_the_wake_lock(
        restart_fixture: (TempDir, Session),
    ) {
        let (directory, stale_session) = restart_fixture;
        let sessions_dir = directory.path().join("sessions");
        let mut current_session = stale_session.clone();
        current_session.status = SessionStatus::Running;
        store::save_session_to(&sessions_dir, &current_session).unwrap();
        let host = FakeHost {
            calls: Mutex::new(Vec::new()),
            failure_point: None,
            stop_outcome: StopOutcome::Stopped,
        };

        let result = restart_session_when_idle(&sessions_dir, &stale_session, &host, |_| true);

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                host.calls.into_inner().unwrap(),
                store::load_session_from(&sessions_dir, &stale_session.session_id)
                    .unwrap()
                    .unwrap()
                    .status,
            ),
            (Ok(false), Vec::new(), SessionStatus::Running),
        );
    }

    #[rstest]
    #[case::stopped(SessionStatus::Stopped)]
    #[case::failed(SessionStatus::Failed)]
    fn deferred_restart_is_dropped_when_the_session_is_updated_just_before(
        restart_fixture: (TempDir, Session),
        #[case] status: SessionStatus,
    ) {
        let (directory, mut session) = restart_fixture;
        let sessions_dir = directory.path().join("sessions");
        session.status = status;
        store::save_session_to(&sessions_dir, &session).unwrap();
        let host = FakeHost {
            calls: Mutex::new(Vec::new()),
            failure_point: None,
            stop_outcome: StopOutcome::Stopped,
        };

        let result = restart_session_when_idle(&sessions_dir, &session, &host, |_| {
            store::update_session_in(&sessions_dir, &session.session_id, |current| {
                current.updated_at += chrono::Duration::seconds(1);
                true
            })
            .unwrap();
            true
        });

        assert_eq!(
            (result.unwrap(), host.calls.into_inner().unwrap()),
            (false, Vec::new()),
        );
    }

    #[rstest]
    #[case::stop(
        FailurePoint::Stop,
        "agent stop failed",
        vec!["stop"],
        SessionStatus::Stopped,
    )]
    #[case::respawn(
        FailurePoint::Respawn,
        "pane respawn failed",
        vec!["stop", "respawn:Stopped:a agent resume fixture-session --engine claude"],
        SessionStatus::Paused,
    )]
    fn deferred_restart_only_pauses_after_stopping_the_agent(
        restart_fixture: (TempDir, Session),
        #[case] failure_point: FailurePoint,
        #[case] expected_error: &str,
        #[case] expected_calls: Vec<&str>,
        #[case] expected_status: SessionStatus,
    ) {
        let (directory, mut session) = restart_fixture;
        let sessions_dir = directory.path().join("sessions");
        session.status = SessionStatus::Stopped;
        store::save_session_to(&sessions_dir, &session).unwrap();
        let host = FakeHost {
            calls: Mutex::new(Vec::new()),
            failure_point: Some(failure_point),
            stop_outcome: StopOutcome::Stopped,
        };

        let result = restart_session_when_idle(&sessions_dir, &session, &host, |_| true)
            .map_err(|error| error.to_string());
        let failed = store::load_session_from(&sessions_dir, &session.session_id)
            .unwrap()
            .unwrap();

        assert_eq!(
            (
                result,
                host.calls.into_inner().unwrap(),
                failed.status,
                failed.sweep_signaled,
            ),
            (
                Err(expected_error.to_owned()),
                expected_calls
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
                expected_status,
                false,
            ),
        );
    }

    #[rstest]
    fn paused_session_without_a_running_agent_is_not_respawned(
        restart_fixture: (TempDir, Session),
    ) {
        let (directory, mut session) = restart_fixture;
        let sessions_dir = directory.path().join("sessions");
        session.status = SessionStatus::Paused;
        store::save_session_to(&sessions_dir, &session).unwrap();
        let host = FakeHost {
            calls: Mutex::new(Vec::new()),
            failure_point: None,
            stop_outcome: StopOutcome::NotStopped,
        };

        let result = restart_session_when_idle(&sessions_dir, &session, &host, |_| true)
            .map_err(|error| error.to_string());
        let stored = store::load_session_from(&sessions_dir, &session.session_id)
            .unwrap()
            .unwrap();

        assert_eq!(
            (
                result,
                host.calls.into_inner().unwrap(),
                stored.status,
                stored.sweep_signaled,
            ),
            (
                Err("agent is not running".to_string()),
                vec!["stop".to_string()],
                SessionStatus::Paused,
                false,
            ),
        );
    }

    #[rstest]
    fn running_session_without_a_running_agent_keeps_its_status(
        restart_fixture: (TempDir, Session),
    ) {
        let (directory, session) = restart_fixture;
        let sessions_dir = directory.path().join("sessions");
        store::save_session_to(&sessions_dir, &session).unwrap();
        let host = FakeHost {
            calls: Mutex::new(Vec::new()),
            failure_point: None,
            stop_outcome: StopOutcome::NotStopped,
        };

        let result =
            restart_session(&sessions_dir, &session, &host).map_err(|error| error.to_string());
        let stored = store::load_session_from(&sessions_dir, &session.session_id)
            .unwrap()
            .unwrap();

        assert_eq!(
            (
                result,
                host.calls.into_inner().unwrap(),
                stored.status,
                stored.sweep_signaled,
            ),
            (
                Err("agent is not running".to_string()),
                vec!["stop".to_string()],
                SessionStatus::Running,
                false,
            ),
        );
    }

    #[rstest]
    #[case::subagent_outlives_the_turn(SessionStatus::Paused, &["fixture-subagent"], &[])]
    #[case::permission_request(SessionStatus::WaitingInput, &[], &["fixture-agent"])]
    #[case::subagent_outlives_a_failed_turn(SessionStatus::Failed, &["fixture-subagent"], &[])]
    #[case::permission_request_outlives_a_failed_turn(
        SessionStatus::Failed,
        &[],
        &["fixture-agent"]
    )]
    fn restart_waits_for_pending_background_and_permission_work(
        restart_fixture: (TempDir, Session),
        #[case] status: SessionStatus,
        #[case] subagents: &[&str],
        #[case] permission_agents: &[&str],
    ) {
        let (directory, mut session) = restart_fixture;
        let sessions_dir = directory.path().join("sessions");
        session.status = status;
        session.pending_agent_task_ids = subagents.iter().map(|id| id.to_string()).collect();
        session.pending_permission_agent_ids =
            permission_agents.iter().map(|id| id.to_string()).collect();
        store::save_session_to(&sessions_dir, &session).unwrap();
        let host = FakeHost {
            calls: Mutex::new(Vec::new()),
            failure_point: None,
            stop_outcome: StopOutcome::Stopped,
        };

        let result = restart_session_when_idle(&sessions_dir, &session, &host, |_| true);

        assert_eq!(
            (
                result.unwrap(),
                host.calls.into_inner().unwrap(),
                store::load_session_from(&sessions_dir, &session.session_id)
                    .unwrap()
                    .unwrap()
                    .status,
            ),
            (false, Vec::new(), status),
        );
    }

    #[rstest]
    #[case::ended(SessionStatus::Ended, false, true)]
    #[case::archived(SessionStatus::Paused, true, true)]
    #[case::missing_tmux(SessionStatus::Paused, false, false)]
    fn restart_rejects_ineligible_sessions(
        restart_fixture: (TempDir, Session),
        #[case] status: SessionStatus,
        #[case] archived: bool,
        #[case] has_tmux: bool,
    ) {
        let (directory, mut session) = restart_fixture;
        session.status = status;
        session.archived_at = archived.then(Utc::now);
        if !has_tmux {
            session.tmux_info = None;
        }
        store::save_session_to(&directory.path().join("sessions"), &session).unwrap();
        let host = FakeHost {
            calls: Mutex::new(Vec::new()),
            failure_point: None,
            stop_outcome: StopOutcome::Stopped,
        };

        let result = restart_session(&directory.path().join("sessions"), &session, &host)
            .map_err(|error| error.to_string());
        assert_eq!(
            (result, host.calls.into_inner().unwrap()),
            (Err("session cannot be restarted".to_string()), Vec::new()),
        );
    }

    #[rstest]
    #[case::stop(
        FailurePoint::Stop,
        "agent stop failed",
        vec!["stop"],
        SessionStatus::Running
    )]
    #[case::pause_persistence(
        FailurePoint::PausePersistence,
        "could not persist the paused session after stopping the agent",
        vec!["stop"],
        SessionStatus::Running,
    )]
    #[case::respawn(
        FailurePoint::Respawn,
        "pane respawn failed",
        vec!["stop", "respawn:Stopped:a agent resume fixture-session --engine claude"],
        SessionStatus::Paused,
    )]
    fn failed_restart_stages_leave_the_restart_marker_clear(
        restart_fixture: (TempDir, Session),
        #[case] failure_point: FailurePoint,
        #[case] expected_error: &str,
        #[case] expected_calls: Vec<&str>,
        #[case] expected_status: SessionStatus,
    ) {
        let (directory, session) = restart_fixture;
        let sessions_dir = directory.path().join("sessions");
        store::save_session_to(&sessions_dir, &session).unwrap();
        if failure_point == FailurePoint::PausePersistence {
            rusqlite::Connection::open(sessions_dir.join("sessions.db"))
                .unwrap()
                .execute_batch(indoc! {
                    "CREATE TRIGGER fail_restart_pause
                         BEFORE UPDATE OF data ON sessions
                         WHEN json_extract(NEW.data, '$.status') = 'paused'
                         BEGIN SELECT RAISE(ABORT, 'fixture pause persistence failed'); END;"
                })
                .unwrap();
        }
        let host = FakeHost {
            calls: Mutex::new(Vec::new()),
            failure_point: Some(failure_point),
            stop_outcome: StopOutcome::Stopped,
        };

        let result =
            restart_session(&sessions_dir, &session, &host).map_err(|error| error.to_string());
        let failed = store::load_session_from(&sessions_dir, &session.session_id)
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                result,
                host.calls.into_inner().unwrap(),
                failed.status,
                failed.sweep_signaled,
                can_restart(&failed),
            ),
            (
                Err(expected_error.to_owned()),
                expected_calls
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
                expected_status,
                false,
                true,
            ),
        );
    }
}
