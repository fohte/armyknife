use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::Utc;

use super::super::pane;
use super::super::session_init;
use super::super::store;
use super::super::types::{Engine, Session, SessionStatus, TMUX_SESSION_OPTION, TmuxInfo};
use super::state_file::{
    RestoredPaneSession, format_pane_position, read_state_file, state_file_path,
};
use super::{RestoreArgs, load_engine};
use crate::infra::process::ProcessSnapshot;
use crate::infra::tmux::{self, PaneInfoWithPid};
use crate::shared::log::short_run_id;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RestoreSessionStatus {
    Missing,
    Known(SessionStatus),
    Unavailable,
}

/// Restores pane session IDs from the state file without starting agents.
pub(super) fn run_restore(_args: &RestoreArgs) -> Result<()> {
    let run_id = short_run_id();
    let span = tracing::info_span!("agent.resurrect.restore", run_id = %run_id);
    let _entered = span.enter();

    let state_file = state_file_path()?;
    let sessions_dir = store::sessions_dir()?;

    if !state_file.exists() {
        tracing::info!(
            event = "agent.resurrect.restore.skip",
            reason = "no state file"
        );
        return Ok(());
    }

    let pane_sessions = read_state_file(&state_file)?;
    tracing::info!(
        event = "agent.resurrect.restore.start",
        pane_count = pane_sessions.len(),
    );

    if pane_sessions.is_empty() {
        tracing::info!(
            event = "agent.resurrect.restore.skip",
            reason = "empty state file"
        );
        return Ok(());
    }

    let snapshot = ProcessSnapshot::capture();
    let socket_path = match tmux::current_socket_path() {
        Ok(socket_path) => socket_path,
        Err(error) => {
            tracing::warn!(
                event = "agent.resurrect.restore.socket_path_lookup_failed",
                %error,
            );
            None
        }
    };
    let panes_by_position: HashMap<String, PaneInfoWithPid> = tmux::list_all_panes()
        .unwrap_or_default()
        .into_iter()
        .map(|pane| {
            (
                format_pane_position(&pane.session_name, pane.window_index, pane.pane_index),
                pane,
            )
        })
        .collect();

    let mut commands = Vec::new();
    let mut queued_count = 0;
    for (pane_position, saved_pane_session) in &pane_sessions {
        let Some(pane_info) = panes_by_position.get(pane_position) else {
            tracing::warn!(event = "agent.resurrect.restore.pane_skipped", pane_position = %pane_position);
            continue;
        };
        let pane_session = match resolve_replaced_pane_session(&sessions_dir, saved_pane_session) {
            Ok(pane_session) => pane_session,
            Err(error) => {
                tracing::warn!(
                    event = "agent.resurrect.restore.replacement_resolution_failed",
                    session_id = %saved_pane_session.session_id,
                    %error,
                );
                saved_pane_session.clone()
            }
        };
        let pane_id = &pane_info.pane_id;
        let tmux_info = tmux_info_from_pane(pane_info, socket_path.as_deref());

        // Update the pane identity before the batched option write so hooks see
        // the restored pane id even when they run immediately afterward.
        let session_status = match store::update_session_tmux_pane_id_in(
            &sessions_dir,
            &pane_session.session_id,
            pane_id,
        ) {
            Ok(Some(status)) => RestoreSessionStatus::Known(status),
            Ok(None) => RestoreSessionStatus::Missing,
            Err(error) => {
                tracing::warn!(
                    event = "agent.resurrect.restore.pane_id_update_failed",
                    session_id = %pane_session.session_id,
                    %error,
                );
                RestoreSessionStatus::Unavailable
            }
        };

        match session_status {
            RestoreSessionStatus::Known(status) => {
                if let Err(error) =
                    update_session_tmux_info(&sessions_dir, &pane_session.session_id, &tmux_info)
                {
                    tracing::warn!(
                        event = "agent.resurrect.restore.tmux_info_update_failed",
                        session_id = %pane_session.session_id,
                        %error,
                    );
                }
                if !matches!(status, SessionStatus::Paused | SessionStatus::Ended) {
                    let engine = pane_session
                        .engine
                        .unwrap_or_else(|| load_engine(&sessions_dir, &pane_session.session_id));
                    if !pane::process::pane_has_live_agent_process(
                        pane_info.pane_pid,
                        engine,
                        snapshot.as_ref(),
                    ) && let Err(error) =
                        pause_session_if_not_terminal(&sessions_dir, &pane_session.session_id)
                    {
                        tracing::warn!(
                            event = "agent.resurrect.restore.pause_failed",
                            session_id = %pane_session.session_id,
                            %error,
                        );
                    }
                }
            }
            RestoreSessionStatus::Missing => {
                if let Err(error) =
                    restore_missing_session(&sessions_dir, &pane_session, pane_info, &tmux_info)
                {
                    tracing::warn!(
                        event = "agent.resurrect.restore.session_record_restore_failed",
                        session_id = %pane_session.session_id,
                        %error,
                    );
                }
            }
            RestoreSessionStatus::Unavailable => {}
        }

        commands.push(restore_pane_option_command(
            pane_id,
            &pane_session.session_id,
        ));
        queued_count += 1;
        tracing::info!(event = "agent.resurrect.restore.pane_queued", pane_position = %pane_position);
    }

    let batch_result = tmux::run_batch(&commands);
    if let Err(error) = &batch_result {
        tracing::warn!(event = "agent.resurrect.restore.batch_failed", %error);
    }
    tracing::info!(
        event = "agent.resurrect.restore.summary",
        queued = queued_count,
        total = pane_sessions.len(),
        batch_ok = batch_result.is_ok(),
    );

    Ok(())
}

fn tmux_info_from_pane(pane_info: &PaneInfoWithPid, socket_path: Option<&str>) -> TmuxInfo {
    TmuxInfo {
        session_name: pane_info.session_name.clone(),
        window_name: pane_info.window_name.clone(),
        window_index: pane_info.window_index,
        pane_id: pane_info.pane_id.clone(),
        socket_path: socket_path.map(str::to_string),
    }
}

fn update_session_tmux_info(
    sessions_dir: &Path,
    session_id: &str,
    tmux_info: &TmuxInfo,
) -> Result<()> {
    store::update_session_in(sessions_dir, session_id, |session| {
        if session.tmux_info.as_ref() == Some(tmux_info) {
            return false;
        }
        session.tmux_info = Some(tmux_info.clone());
        session.updated_at = Utc::now();
        true
    })
}

fn pause_session_if_not_terminal(sessions_dir: &Path, session_id: &str) -> Result<()> {
    store::update_session_in(sessions_dir, session_id, |session| {
        if matches!(session.status, SessionStatus::Paused | SessionStatus::Ended) {
            return false;
        }
        session.status = SessionStatus::Paused;
        session.updated_at = Utc::now();
        true
    })
}

fn restore_missing_session(
    sessions_dir: &Path,
    pane_session: &RestoredPaneSession,
    pane_info: &PaneInfoWithPid,
    tmux_info: &TmuxInfo,
) -> Result<()> {
    let cwd = PathBuf::from(&pane_info.pane_current_path);
    let initialized =
        session_init::load_or_capture(sessions_dir, &pane_session.session_id, &cwd, |_| ())?;
    let now = Utc::now();
    let mut session = initialized.existing_session.unwrap_or_else(|| Session {
        launch_id: None,
        archived_at: None,
        pr_context: None,
        created_pr_urls: Vec::new(),
        crit_urls: Vec::new(),
        crit_not_waiting_urls: Default::default(),
        web_uis: Vec::new(),
        pending_human_review_ids: Default::default(),
        session_id: pane_session.session_id.clone(),
        cwd,
        transcript_path: None,
        tty: None,
        tmux_info: None,
        status: SessionStatus::Paused,
        agent_status: None,
        agent_status_clear_pending: false,
        created_at: now,
        updated_at: now,
        last_prompted_at: None,
        last_message: None,
        current_tool: None,
        current_tool_name: None,
        label: None,
        work_type: pane_session.work_type.clone(),
        vibe_enabled: false,
        launched_with_vibe: pane_session.launched_with_vibe,
        work_type_pinned: false,
        child_launch: Default::default(),
        ancestor_session_ids: pane_session.ancestor_session_ids.clone(),
        pending_bg_task_ids: Default::default(),
        pending_agent_task_ids: Default::default(),
        pending_permission_agent_ids: Default::default(),
        pending_permission_request_ids: Default::default(),
        read_at: None,
        sweep_signaled: false,
        stop_blocked_by_armyknife: false,
        engine: pane_session.engine.unwrap_or(Engine::Claude),
        model: None,
        effort: None,
    });

    let mut changed = session.restore_from_archive();
    if !matches!(session.status, SessionStatus::Paused | SessionStatus::Ended) {
        session.status = SessionStatus::Paused;
        changed = true;
    }
    if session.tmux_info.as_ref() != Some(tmux_info) {
        session.tmux_info = Some(tmux_info.clone());
        changed = true;
    }
    if changed {
        session.updated_at = now;
        initialized.lock.save(&session)?;
    }
    Ok(())
}

fn resolve_replaced_pane_session(
    sessions_dir: &Path,
    pane_session: &RestoredPaneSession,
) -> Result<RestoredPaneSession> {
    let current_session_id =
        store::resolve_current_session_id_from(sessions_dir, &pane_session.session_id)?;
    if current_session_id == pane_session.session_id {
        return Ok(pane_session.clone());
    }

    let mut current_pane_session = pane_session.clone();
    current_pane_session.session_id = current_session_id.clone();
    if let Some(session) = store::load_session_from(sessions_dir, &current_session_id)? {
        current_pane_session.ancestor_session_ids = session.ancestor_session_ids;
        current_pane_session.engine = Some(session.engine);
        current_pane_session.launched_with_vibe = session.launched_with_vibe;
        current_pane_session.work_type = session.work_type;
    }
    Ok(current_pane_session)
}

fn restore_pane_option_command(pane_id: &str, session_id: &str) -> Vec<String> {
    vec![
        "set-option".to_string(),
        "-p".to_string(),
        "-t".to_string(),
        pane_id.to_string(),
        TMUX_SESSION_OPTION.to_string(),
        session_id.to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::commands::agent::types::ChildLaunchPermission;
    use tempfile::TempDir;

    #[test]
    fn restores_only_the_pane_option() {
        assert_eq!(
            restore_pane_option_command("%5", "fixture-session"),
            vec![
                "set-option".to_string(),
                "-p".to_string(),
                "-t".to_string(),
                "%5".to_string(),
                TMUX_SESSION_OPTION.to_string(),
                "fixture-session".to_string(),
            ]
        );
    }

    #[test]
    fn recreates_a_paused_session_from_saved_and_tmux_metadata() {
        let sessions_dir = TempDir::new().expect("sessions dir");
        let pane_session = RestoredPaneSession {
            session_id: "fixture-session".to_string(),
            ancestor_session_ids: vec!["fixture-root".to_string()],
            engine: Some(Engine::Codex),
            launched_with_vibe: true,
            work_type: Some("fixture-work-type".to_string()),
        };
        let pane_info = PaneInfoWithPid {
            session_name: "fixture-session-name".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 2,
            pane_index: 0,
            pane_id: "%9".to_string(),
            pane_pid: 321,
            pane_current_path: "/fixture/worktree".to_string(),
        };
        let tmux_info = tmux_info_from_pane(&pane_info, Some("/fixture/tmux.sock"));

        restore_missing_session(sessions_dir.path(), &pane_session, &pane_info, &tmux_info)
            .expect("session should be restored");
        let actual = store::load_session_from(sessions_dir.path(), "fixture-session")
            .expect("session should load")
            .expect("session should exist");
        let expected = Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: BTreeSet::new(),
            web_uis: Vec::new(),
            pending_human_review_ids: BTreeSet::new(),
            session_id: "fixture-session".to_string(),
            cwd: PathBuf::from("/fixture/worktree"),
            transcript_path: None,
            tty: None,
            tmux_info: Some(TmuxInfo {
                session_name: "fixture-session-name".to_string(),
                window_name: "fixture-window".to_string(),
                window_index: 2,
                pane_id: "%9".to_string(),
                socket_path: Some("/fixture/tmux.sock".to_string()),
            }),
            status: SessionStatus::Paused,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: Some("fixture-work-type".to_string()),
            vibe_enabled: false,
            launched_with_vibe: true,
            work_type_pinned: false,
            child_launch: ChildLaunchPermission::Allow,
            ancestor_session_ids: vec!["fixture-root".to_string()],
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
            pending_permission_request_ids: BTreeMap::new(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            engine: Engine::Codex,
            model: None,
            effort: None,
        };

        let mut actual = serde_json::to_value(actual).expect("actual session should serialize");
        let mut expected =
            serde_json::to_value(expected).expect("expected session should serialize");
        actual["created_at"] = serde_json::json!("normalized-time");
        actual["updated_at"] = serde_json::json!("normalized-time");
        expected["created_at"] = serde_json::json!("normalized-time");
        expected["updated_at"] = serde_json::json!("normalized-time");
        assert_eq!(actual, expected);
    }

    #[rstest]
    #[case::running_session(SessionStatus::Running, SessionStatus::Paused)]
    #[case::paused_session(SessionStatus::Paused, SessionStatus::Paused)]
    #[case::ended_session(SessionStatus::Ended, SessionStatus::Ended)]
    fn updates_only_nonterminal_sessions(
        #[case] initial_status: SessionStatus,
        #[case] expected_status: SessionStatus,
    ) {
        let sessions_dir = TempDir::new().expect("sessions dir");
        let mut session: Session = serde_json::from_value(serde_json::json!({
            "session_id": "fixture-session",
            "cwd": "/fixture/worktree",
            "transcript_path": null,
            "tmux_info": null,
            "status": "running",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        }))
        .unwrap();
        session.status = initial_status;
        store::save_session_to(sessions_dir.path(), &session).expect("session should save");

        pause_session_if_not_terminal(sessions_dir.path(), "fixture-session")
            .expect("session should pause");
        let actual = store::load_session_from(sessions_dir.path(), "fixture-session")
            .expect("session should load")
            .expect("session should exist");
        let mut expected = session;
        expected.status = expected_status;
        let mut actual = serde_json::to_value(actual).expect("actual session should serialize");
        let mut expected =
            serde_json::to_value(expected).expect("expected session should serialize");
        actual["updated_at"] = serde_json::json!("normalized-time");
        expected["updated_at"] = serde_json::json!("normalized-time");
        assert_eq!(actual, expected);
    }

    #[test]
    fn fills_tmux_info_for_an_existing_session_without_it() {
        let sessions_dir = TempDir::new().expect("sessions dir");
        let session: Session = serde_json::from_value(serde_json::json!({
            "session_id": "fixture-session",
            "cwd": "/fixture/worktree",
            "transcript_path": null,
            "tmux_info": null,
            "status": "running",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        }))
        .unwrap();
        store::save_session_to(sessions_dir.path(), &session).expect("session should save");
        let tmux_info = TmuxInfo {
            session_name: "fixture-session-name".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 2,
            pane_id: "%9".to_string(),
            socket_path: Some("/fixture/tmux.sock".to_string()),
        };

        update_session_tmux_info(sessions_dir.path(), "fixture-session", &tmux_info)
            .expect("tmux info should update");
        let actual = store::load_session_from(sessions_dir.path(), "fixture-session")
            .expect("session should load")
            .expect("session should exist");
        let mut expected = session;
        expected.tmux_info = Some(tmux_info);
        expected.updated_at = actual.updated_at;

        let mut actual = serde_json::to_value(actual).expect("actual session should serialize");
        let mut expected =
            serde_json::to_value(expected).expect("expected session should serialize");
        actual["updated_at"] = serde_json::json!("normalized-time");
        expected["updated_at"] = serde_json::json!("normalized-time");
        assert_eq!(actual, expected);
    }
}
