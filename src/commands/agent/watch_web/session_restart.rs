use std::path::Path;

use anyhow::{Context, Result, ensure};
use chrono::Utc;

use super::store;
use super::types::{Engine, Session, SessionStatus};

#[derive(Debug, thiserror::Error)]
#[error("session cannot be restarted")]
pub(in crate::commands::agent::watch_web) struct SessionNotRestartableError;

pub(super) trait Host: Send + Sync {
    fn stop_agent(&self, session: &Session) -> Result<()>;
    fn respawn_session(&self, session: &Session) -> Result<()>;
}

pub(super) struct LiveHost;

impl Host for LiveHost {
    fn stop_agent(&self, session: &Session) -> Result<()> {
        let host = super::rewind::LiveHost;
        if session.engine == Engine::Codex {
            host.stop_agent_with_codex_graceful_quit(session)
        } else {
            super::rewind::Host::stop_agent(&host, session)
        }
    }

    fn respawn_session(&self, session: &Session) -> Result<()> {
        crate::commands::agent::resume::respawn_stuck_session(session)
            .map(|_| ())
            .map_err(anyhow::Error::from)
    }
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
        session.cwd.is_dir(),
        "session working directory does not exist: {}",
        session.cwd.display()
    );

    let session = mark_restart_started(sessions_dir, &session.session_id)?;
    if let Err(error) = host.stop_agent(&session) {
        if let Err(marker_error) = clear_restart_marker(sessions_dir, &session.session_id) {
            return Err(error).context(format!(
                "could not clear the restart marker after stop failed: {marker_error:#}"
            ));
        }
        return Err(error);
    }

    pause_session_after_stop(sessions_dir, &session.session_id)?;
    host.respawn_session(&session)
}

fn mark_restart_started(sessions_dir: &Path, session_id: &str) -> Result<Session> {
    let mut marked_session = None;
    store::update_session_in(sessions_dir, session_id, |session| {
        if !can_restart(session) {
            return false;
        }
        session.sweep_signaled = true;
        session.updated_at = Utc::now();
        marked_session = Some(session.clone());
        true
    })?;
    marked_session.ok_or_else(|| anyhow::Error::new(SessionNotRestartableError))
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
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::types::TmuxInfo;

    struct FakeHost {
        calls: Mutex<Vec<String>>,
    }

    impl Host for FakeHost {
        fn stop_agent(&self, _session: &Session) -> Result<()> {
            self.calls.lock().unwrap().push("stop".to_string());
            Ok(())
        }

        fn respawn_session(&self, session: &Session) -> Result<()> {
            self.calls.lock().unwrap().push(format!(
                "respawn:{}",
                crate::commands::agent::resurrect::resume_command_for_session(session)
            ));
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
        };

        restart_session(&directory.path().join("sessions"), &session, &host).unwrap();

        assert_eq!(
            host.calls.into_inner().unwrap(),
            vec!["stop", format!("respawn:{expected_resume_command}")],
        );
        let restarted =
            store::load_session_from(&directory.path().join("sessions"), &session.session_id)
                .unwrap()
                .unwrap();
        assert_eq!(
            (restarted.status, restarted.sweep_signaled),
            (SessionStatus::Paused, false)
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
        };

        assert!(restart_session(&directory.path().join("sessions"), &session, &host).is_err());
        assert!(host.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn failed_respawn_leaves_the_session_paused() {
        struct FailingRespawnHost;

        impl Host for FailingRespawnHost {
            fn stop_agent(&self, _session: &Session) -> Result<()> {
                Ok(())
            }

            fn respawn_session(&self, _session: &Session) -> Result<()> {
                anyhow::bail!("pane respawn failed")
            }
        }

        let (directory, session) = restart_fixture();
        store::save_session_to(&directory.path().join("sessions"), &session).unwrap();

        assert!(
            restart_session(
                &directory.path().join("sessions"),
                &session,
                &FailingRespawnHost
            )
            .is_err()
        );
        let paused =
            store::load_session_from(&directory.path().join("sessions"), &session.session_id)
                .unwrap()
                .unwrap();
        assert_eq!(
            (paused.status, paused.sweep_signaled),
            (SessionStatus::Paused, false)
        );
    }
}
