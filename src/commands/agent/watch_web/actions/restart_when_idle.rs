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
        store::pending_watch_web_restart_when_idle_session_ids_from(&path)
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
        let restart_pending = store::watch_web_restart_when_idle_from(&load_path, &load_id)?;
        Ok::<_, anyhow::Error>((session, restart_pending))
    })
    .await
    .context("pending restart lookup worker failed")??;
    if !loaded.1 {
        return Ok(());
    }
    let Some(session) = loaded.0 else {
        set_pending(&sessions_dir, &session_id, false).await?;
        return Ok(());
    };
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
    if !should_restart_when_idle_except_codex(&session_with_pending) {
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

    let restart_session = session_with_pending.clone();
    let restart_path = sessions_dir.clone();
    let restart_result = tokio::task::spawn_blocking(move || {
        runtime.restart_session_when_idle(&restart_path, &restart_session)
    })
    .await
    .context("session restart worker failed")?;
    match restart_result {
        Ok(false) => Ok(()),
        Ok(true) => {
            set_pending(&sessions_dir, &session_id, false).await?;
            resume_pending
                .mark_pending(session_id, session_start_generation)
                .await;
            Ok(())
        }
        Err(error) => {
            set_pending(&sessions_dir, &session_id, false).await?;
            Err(error)
        }
    }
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

pub(super) fn should_restart_when_idle(session: &Session, codex_idle: bool) -> bool {
    should_restart_when_idle_except_codex(session)
        && (session.engine != Engine::Codex || codex_idle)
}

pub(super) fn should_restart_when_idle_except_codex(session: &Session) -> bool {
    session.status == SessionStatus::Stopped
        && !session.has_pending_bg_tasks()
        && !session.has_pending_permission_requests()
        && super::super::session_restart::can_restart(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::TmuxInfo;
    use rstest::{fixture, rstest};
    use std::collections::BTreeSet;
    use tempfile::TempDir;

    #[derive(Debug, Clone, Copy)]
    struct IdleConditions {
        status: SessionStatus,
        has_background_task: bool,
        has_subagent: bool,
        has_permission_request: bool,
        engine: Engine,
        codex_idle: bool,
    }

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
        IdleConditions {
            status: SessionStatus::Stopped,
            has_background_task: false,
            has_subagent: false,
            has_permission_request: false,
            engine: Engine::Claude,
            codex_idle: true,
        },
        true
    )]
    #[case::turn_has_not_ended(
        IdleConditions {
            status: SessionStatus::Running,
            has_background_task: false,
            has_subagent: false,
            has_permission_request: false,
            engine: Engine::Claude,
            codex_idle: true,
        },
        false
    )]
    #[case::background_task_is_pending(
        IdleConditions {
            status: SessionStatus::Stopped,
            has_background_task: true,
            has_subagent: false,
            has_permission_request: false,
            engine: Engine::Claude,
            codex_idle: true,
        },
        false
    )]
    #[case::permission_request_is_pending(
        IdleConditions {
            status: SessionStatus::Stopped,
            has_background_task: false,
            has_subagent: false,
            has_permission_request: true,
            engine: Engine::Claude,
            codex_idle: true,
        },
        false
    )]
    #[case::subagent_is_pending(
        IdleConditions {
            status: SessionStatus::Stopped,
            has_background_task: false,
            has_subagent: true,
            has_permission_request: false,
            engine: Engine::Claude,
            codex_idle: true,
        },
        false
    )]
    #[case::codex_thread_is_active(
        IdleConditions {
            status: SessionStatus::Stopped,
            has_background_task: false,
            has_subagent: false,
            has_permission_request: false,
            engine: Engine::Codex,
            codex_idle: false,
        },
        false
    )]
    fn restart_waits_until_every_idle_condition_holds(
        stopped_session: (TempDir, Session),
        #[case] conditions: IdleConditions,
        #[case] expected: bool,
    ) {
        let (_directory, mut session) = stopped_session;
        session.status = conditions.status;
        session.engine = conditions.engine;
        session.pending_bg_task_ids = if conditions.has_background_task {
            BTreeSet::from(["fixture-task".to_string()])
        } else {
            BTreeSet::new()
        };
        session.pending_agent_task_ids = if conditions.has_subagent {
            BTreeSet::from(["fixture-agent-task".to_string()])
        } else {
            BTreeSet::new()
        };
        session.pending_permission_agent_ids = if conditions.has_permission_request {
            BTreeSet::from(["fixture-agent".to_string()])
        } else {
            BTreeSet::new()
        };

        assert_eq!(
            should_restart_when_idle(&session, conditions.codex_idle),
            expected
        );
    }
}
