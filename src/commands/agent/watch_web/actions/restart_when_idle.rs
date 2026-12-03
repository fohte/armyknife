use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use tokio::sync::{broadcast, watch};

use super::{ActionRuntime, PendingSessionResumes, SessionActionLocks};
use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, Session, SessionStatus};

pub(super) async fn run(
    sessions_dir: PathBuf,
    mut events: broadcast::Receiver<()>,
    mut shutdown: watch::Receiver<bool>,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
) {
    process_all(
        &sessions_dir,
        runtime.clone(),
        resume_pending.clone(),
        session_action_locks.clone(),
    )
    .await;
    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            event = events.recv() => match event {
                Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) => {
                    process_all(
                        &sessions_dir,
                        runtime.clone(),
                        resume_pending.clone(),
                        session_action_locks.clone(),
                    )
                    .await;
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
        }
    }
}

async fn process_all(
    sessions_dir: &std::path::Path,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
) {
    let path = sessions_dir.to_path_buf();
    let session_ids = match tokio::task::spawn_blocking(move || {
        store::watch_web_session_states_from(&path).map(|states| {
            states
                .into_iter()
                .filter(|state| state.restart_when_idle)
                .map(|state| state.session_id)
                .collect::<Vec<_>>()
        })
    })
    .await
    {
        Ok(Ok(session_ids)) => session_ids,
        Ok(Err(error)) => {
            tracing::warn!(%error, "failed to load pending restart-when-idle requests");
            return;
        }
        Err(error) => {
            tracing::warn!(%error, "pending restart-when-idle query worker failed");
            return;
        }
    };

    for session_id in session_ids {
        if let Err(error) = process_pending(
            sessions_dir.to_path_buf(),
            runtime.clone(),
            resume_pending.clone(),
            session_action_locks.clone(),
            session_id,
        )
        .await
        {
            tracing::warn!(%error, "failed to restart idle session");
        }
    }
}

pub(super) async fn process_pending(
    sessions_dir: PathBuf,
    runtime: Arc<dyn ActionRuntime>,
    resume_pending: PendingSessionResumes,
    session_action_locks: SessionActionLocks,
    session_id: String,
) -> Result<()> {
    let _guard = super::messages::lock_session_action(&session_action_locks, &session_id).await;
    let load_path = sessions_dir.clone();
    let load_id = session_id.clone();
    let loaded = tokio::task::spawn_blocking(move || {
        let session = store::load_session_from(&load_path, &load_id)?;
        let states = store::watch_web_session_states_from(&load_path)?;
        Ok::<_, anyhow::Error>((session, states))
    })
    .await
    .context("pending restart lookup worker failed")??;
    let Some(session) = loaded.0 else {
        return Ok(());
    };
    if !loaded
        .1
        .iter()
        .any(|state| state.session_id == session_id && state.restart_when_idle)
    {
        return Ok(());
    }
    if session.status == SessionStatus::Ended || session.archived_at.is_some() {
        set_pending(&sessions_dir, &session_id, false).await?;
        return Ok(());
    }
    if session.status != SessionStatus::Stopped {
        return Ok(());
    }
    if !super::super::session_restart::can_restart(&session) {
        return Ok(());
    }
    let mut session_with_pending = session;
    runtime.include_pending_status(&mut session_with_pending);
    let codex_idle =
        session_with_pending.engine != Engine::Codex || codex_thread_is_idle(&session_id).await;
    if !should_restart_when_idle(&session_with_pending, codex_idle) {
        return Ok(());
    }

    let session_start_generation = tokio::task::spawn_blocking({
        let sessions_dir = sessions_dir.clone();
        let session_id = session_id.clone();
        move || store::watch_web_session_start_generation_from(&sessions_dir, &session_id)
    })
    .await
    .context("session generation lookup worker failed")??;
    if resume_pending
        .is_pending(
            &session_id,
            session_with_pending.status,
            session_start_generation,
        )
        .await
    {
        return Ok(());
    }

    set_pending(&sessions_dir, &session_id, false).await?;
    let restart_session = session_with_pending.clone();
    let restart_path = sessions_dir.clone();
    tokio::task::spawn_blocking(move || runtime.restart_session(&restart_path, &restart_session))
        .await
        .context("session restart worker failed")??;
    resume_pending
        .mark_pending(session_id, session_start_generation)
        .await;
    Ok(())
}

async fn set_pending(
    sessions_dir: &std::path::Path,
    session_id: &str,
    pending: bool,
) -> Result<()> {
    let sessions_dir = sessions_dir.to_path_buf();
    let session_id = session_id.to_owned();
    tokio::task::spawn_blocking(move || {
        store::set_watch_web_restart_when_idle(&sessions_dir, &session_id, pending)
    })
    .await
    .context("restart-when-idle persistence worker failed")??;
    Ok(())
}

async fn codex_thread_is_idle(session_id: &str) -> bool {
    let session_id = session_id.to_owned();
    tokio::task::spawn_blocking(move || {
        let Ok(mut client) = crate::commands::agent::codex_steer::Client::connect() else {
            return false;
        };
        client
            .read_subagent_thread(&session_id, false)
            .ok()
            .and_then(|thread| {
                thread
                    .pointer("/thread/status/type")
                    .and_then(serde_json::Value::as_str)
                    .map(|status| status == "idle")
            })
            .unwrap_or(false)
    })
    .await
    .unwrap_or(false)
}

fn should_restart_when_idle(session: &Session, codex_idle: bool) -> bool {
    session.status == SessionStatus::Stopped
        && !session.has_pending_bg_tasks()
        && !session.has_pending_permission_requests()
        && (session.engine != Engine::Codex || codex_idle)
        && super::super::session_restart::can_restart(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::TmuxInfo;
    use rstest::{fixture, rstest};
    use std::collections::BTreeSet;
    use tempfile::TempDir;

    #[fixture]
    fn stopped_session() -> (TempDir, Session) {
        let directory = tempfile::tempdir().unwrap();
        let session = Session {
            session_id: "fixture-session".to_string(),
            cwd: directory.path().to_path_buf(),
            tmux_info: Some(TmuxInfo {
                session_name: "fixture-session".to_string(),
                window_name: "fixture-window".to_string(),
                window_index: 0,
                pane_id: "%17".to_string(),
                socket_path: None,
            }),
            status: SessionStatus::Stopped,
            engine: Engine::Claude,
            archived_at: None,
            ..serde_json::from_value(serde_json::json!({
                "launch_id": null,
                "session_id": "fixture-session",
                "cwd": directory.path(),
                "transcript_path": null,
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-01T00:00:00Z",
                "status": "stopped",
                "last_message": null
            }))
            .unwrap()
        };
        (directory, session)
    }

    #[rstest]
    #[case::all_conditions_hold(
        SessionStatus::Stopped,
        false,
        false,
        false,
        Engine::Claude,
        true,
        true
    )]
    #[case::turn_has_not_ended(
        SessionStatus::Running,
        false,
        false,
        false,
        Engine::Claude,
        true,
        false
    )]
    #[case::background_task_is_pending(
        SessionStatus::Stopped,
        true,
        false,
        false,
        Engine::Claude,
        true,
        false
    )]
    #[case::permission_request_is_pending(
        SessionStatus::Stopped,
        false,
        false,
        true,
        Engine::Claude,
        true,
        false
    )]
    #[case::subagent_is_pending(
        SessionStatus::Stopped,
        false,
        true,
        false,
        Engine::Claude,
        true,
        false
    )]
    #[case::codex_thread_is_active(
        SessionStatus::Stopped,
        false,
        false,
        false,
        Engine::Codex,
        false,
        false
    )]
    fn restart_waits_until_every_idle_condition_holds(
        stopped_session: (TempDir, Session),
        #[case] status: SessionStatus,
        #[case] has_background_task: bool,
        #[case] has_subagent: bool,
        #[case] has_permission_request: bool,
        #[case] engine: Engine,
        #[case] codex_idle: bool,
        #[case] expected: bool,
    ) {
        let (_directory, mut session) = stopped_session;
        session.status = status;
        session.engine = engine;
        session.pending_bg_task_ids = has_background_task
            .then(|| BTreeSet::from(["fixture-task".to_string()]))
            .unwrap_or_default();
        session.pending_agent_task_ids = has_subagent
            .then(|| BTreeSet::from(["fixture-agent-task".to_string()]))
            .unwrap_or_default();
        session.pending_permission_agent_ids = has_permission_request
            .then(|| BTreeSet::from(["fixture-agent".to_string()]))
            .unwrap_or_default();

        assert_eq!(should_restart_when_idle(&session, codex_idle), expected);
    }
}
