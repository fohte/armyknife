mod pane_recovery;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use chrono::Utc;

use super::super::pane;
use super::super::session_init;
use super::super::store;
use super::super::types::{Engine, Session, SessionStatus, TMUX_SESSION_OPTION, TmuxInfo};
use super::RestoreArgs;
use super::state_file::{
    RestoredPaneSession, format_pane_position, read_state_file, state_file_path,
};
use crate::infra::process::ProcessSnapshot;
use crate::infra::tmux::{self, PaneInfoWithPid};
use crate::shared::log::short_run_id;
use pane_recovery::prepare_restored_panes;

#[derive(Debug, Clone, PartialEq, Eq)]
struct PauseCandidate {
    session_id: String,
    pane_targets: Vec<(u32, Engine)>,
    status: SessionStatus,
    updated_at: chrono::DateTime<Utc>,
}

#[derive(Debug, PartialEq, Eq)]
enum RestoreWarning {
    SessionUpdateFailed(String),
    SessionRecordRestoreFailed(String),
}

#[derive(Debug, PartialEq, Eq)]
struct PaneRestorePlan {
    commands: Vec<Vec<String>>,
    pause_candidate: Option<PauseCandidate>,
    warnings: Vec<RestoreWarning>,
}

#[derive(Debug, PartialEq, Eq)]
enum PauseWarning {
    ProcessSnapshotUnavailable(Vec<String>),
    SessionPauseFailed { session_id: String, error: String },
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
    let (panes_by_position, pane_listing_succeeded): (HashMap<String, PaneInfoWithPid>, bool) =
        match tmux::list_all_panes() {
            Ok(panes) => (
                panes
                    .into_iter()
                    .map(|pane| {
                        (
                            format_pane_position(
                                &pane.session_name,
                                pane.window_index,
                                pane.pane_index,
                            ),
                            pane,
                        )
                    })
                    .collect(),
                true,
            ),
            Err(error) => {
                tracing::warn!(
                    event = "agent.resurrect.restore.pane_listing_failed",
                    %error,
                );
                (HashMap::new(), false)
            }
        };

    let resolved_pane_sessions: HashMap<String, RestoredPaneSession> = pane_sessions
        .iter()
        .map(|(pane_position, saved_pane_session)| {
            let pane_session =
                match resolve_replaced_pane_session(&sessions_dir, saved_pane_session) {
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
            (pane_position.clone(), pane_session)
        })
        .collect();

    let mut commands = Vec::new();
    let mut pause_candidates = Vec::new();
    let mut queued_count = 0;
    let restored_panes = prepare_restored_panes(
        &sessions_dir,
        &resolved_pane_sessions,
        &panes_by_position,
        pane_listing_succeeded,
        tmux::create_restore_window,
    );
    for restored_pane in restored_panes {
        let pane_position = restored_pane.pane_position;
        let pane_session = restored_pane.pane_session;
        let pane_info = restored_pane.pane_info;
        let tmux_info = tmux_info_from_pane(&pane_info, socket_path.as_deref());

        // Update the pane identity before the batched option write so hooks see
        // the restored pane id even when they run immediately afterward.
        let plan = prepare_restored_pane(
            &sessions_dir,
            &pane_session,
            &pane_info,
            &tmux_info,
            store::update_session_tmux_info_in(&sessions_dir, &pane_session.session_id, &tmux_info),
        );
        for warning in plan.warnings {
            match warning {
                RestoreWarning::SessionUpdateFailed(error) => tracing::warn!(
                    event = "agent.resurrect.restore.pane_id_update_failed",
                    session_id = %pane_session.session_id,
                    error = %error,
                ),
                RestoreWarning::SessionRecordRestoreFailed(error) => tracing::warn!(
                    event = "agent.resurrect.restore.session_record_restore_failed",
                    session_id = %pane_session.session_id,
                    error = %error,
                ),
            }
        }
        if let Some(candidate) = plan.pause_candidate {
            pause_candidates.push(candidate);
        }

        commands.extend(plan.commands);
        queued_count += 1;
        tracing::info!(event = "agent.resurrect.restore.pane_queued", pane_position = %pane_position);
    }

    let snapshot = if pause_candidates.is_empty() {
        None
    } else {
        ProcessSnapshot::capture()
    };
    let pause_warnings = if let Some(snapshot) = snapshot.as_ref() {
        let mut has_live_agent = |pane_pid, engine| {
            pane::process::pane_has_live_agent_process(pane_pid, engine, Some(snapshot))
        };
        pause_candidates_if_idle(&sessions_dir, pause_candidates, Some(&mut has_live_agent))
    } else {
        pause_candidates_if_idle(&sessions_dir, pause_candidates, None)
    };
    for warning in pause_warnings {
        match warning {
            PauseWarning::ProcessSnapshotUnavailable(session_ids) => tracing::warn!(
                event = "agent.resurrect.restore.process_snapshot_unavailable",
                candidate_count = session_ids.len(),
                ?session_ids,
            ),
            PauseWarning::SessionPauseFailed { session_id, error } => tracing::warn!(
                event = "agent.resurrect.restore.pause_failed",
                %session_id,
                error = %error,
            ),
        }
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

fn restore_pane_commands(pane_id: &str, session_id: &str) -> Vec<Vec<String>> {
    vec![tmux::pane_option_command(
        pane_id,
        TMUX_SESSION_OPTION,
        Some(session_id),
    )]
}

fn prepare_restored_pane(
    sessions_dir: &Path,
    pane_session: &RestoredPaneSession,
    pane_info: &PaneInfoWithPid,
    tmux_info: &TmuxInfo,
    session_update: Result<Option<(SessionStatus, chrono::DateTime<Utc>, Engine)>>,
) -> PaneRestorePlan {
    let mut plan = PaneRestorePlan {
        commands: restore_pane_commands(&pane_info.pane_id, &pane_session.session_id),
        pause_candidate: None,
        warnings: Vec::new(),
    };

    match session_update {
        Ok(Some((status, updated_at, engine))) => {
            if !matches!(status, SessionStatus::Paused | SessionStatus::Ended) {
                plan.pause_candidate = Some(PauseCandidate {
                    session_id: pane_session.session_id.clone(),
                    pane_targets: pane_info
                        .pane_pid
                        .map(|pane_pid| (pane_pid, engine))
                        .into_iter()
                        .collect(),
                    status,
                    updated_at,
                });
            }
        }
        Ok(None) => {
            if let Err(error) =
                restore_missing_session(sessions_dir, pane_session, pane_info, tmux_info)
            {
                plan.warnings
                    .push(RestoreWarning::SessionRecordRestoreFailed(
                        error.to_string(),
                    ));
            }
        }
        Err(error) => plan
            .warnings
            .push(RestoreWarning::SessionUpdateFailed(error.to_string())),
    }
    plan
}

fn pause_candidates_if_idle(
    sessions_dir: &Path,
    candidates: Vec<PauseCandidate>,
    has_live_agent: Option<&mut dyn FnMut(u32, Engine) -> bool>,
) -> Vec<PauseWarning> {
    let mut candidates_by_session: HashMap<String, PauseCandidate> = HashMap::new();
    for mut candidate in candidates {
        match candidates_by_session.entry(candidate.session_id.clone()) {
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                let current = entry.get_mut();
                current.pane_targets.append(&mut candidate.pane_targets);
                if candidate.updated_at > current.updated_at {
                    current.status = candidate.status;
                    current.updated_at = candidate.updated_at;
                }
            }
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(candidate);
            }
        }
    }

    let Some(has_live_agent) = has_live_agent else {
        if candidates_by_session.is_empty() {
            return Vec::new();
        }
        let mut session_ids: Vec<_> = candidates_by_session.into_keys().collect();
        session_ids.sort();
        return vec![PauseWarning::ProcessSnapshotUnavailable(session_ids)];
    };

    candidates_by_session
        .into_values()
        .filter_map(|candidate| {
            let pane_has_live_agent = candidate
                .pane_targets
                .iter()
                .any(|(pane_pid, engine)| has_live_agent(*pane_pid, *engine));
            pause_session_if_unchanged(
                sessions_dir,
                &candidate.session_id,
                candidate.status,
                candidate.updated_at,
                pane_has_live_agent,
            )
            .err()
            .map(|error| PauseWarning::SessionPauseFailed {
                session_id: candidate.session_id,
                error: error.to_string(),
            })
        })
        .collect()
}

fn pause_session_if_unchanged(
    sessions_dir: &Path,
    session_id: &str,
    expected_status: SessionStatus,
    expected_updated_at: chrono::DateTime<Utc>,
    pane_has_live_agent: bool,
) -> Result<()> {
    if pane_has_live_agent
        || matches!(
            expected_status,
            SessionStatus::Paused | SessionStatus::Ended
        )
    {
        return Ok(());
    }
    store::update_session_in(sessions_dir, session_id, |session| {
        if session.status != expected_status || session.updated_at != expected_updated_at {
            return false;
        }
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
    // The ID wins over the state file, which can carry a wrongly guessed engine.
    let engine = Engine::from_session_id(&pane_session.session_id).or(pane_session.engine);
    let cwd = PathBuf::from(&pane_info.pane_current_path);
    let initialized =
        session_init::load_or_capture(sessions_dir, &pane_session.session_id, &cwd, |_| ())?;
    let now = Utc::now();
    let mut session = match (initialized.existing_session, engine) {
        (Some(session), _) => session,
        (None, Some(engine)) => Session {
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
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine,
            model: None,
            effort: None,
            persistent_skill: None,
        },
        (None, None) => anyhow::bail!("cannot tell which engine the session belongs to"),
    };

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

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use rstest::{fixture, rstest};

    use super::*;
    use crate::commands::agent::types::ChildLaunchPermission;
    use tempfile::TempDir;

    #[fixture]
    fn sessions_dir() -> TempDir {
        TempDir::new().expect("sessions dir")
    }

    #[fixture]
    fn stored_session() -> Session {
        serde_json::from_value(serde_json::json!({
            "session_id": "fixture-session",
            "cwd": "/fixture/worktree",
            "transcript_path": null,
            "tmux_info": null,
            "status": "running",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        }))
        .expect("session should deserialize")
    }

    #[fixture]
    fn restored_pane_session() -> RestoredPaneSession {
        RestoredPaneSession {
            session_id: "fixture-session".to_string(),
            ancestor_session_ids: vec!["fixture-root".to_string()],
            engine: Some(Engine::Codex),
            launched_with_vibe: true,
            work_type: Some("fixture-work-type".to_string()),
        }
    }

    #[fixture]
    fn restored_pane_info() -> PaneInfoWithPid {
        PaneInfoWithPid {
            session_name: "fixture-session-name".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 2,
            pane_index: 0,
            pane_id: "%9".to_string(),
            pane_pid: Some(321),
            pane_current_path: "/fixture/worktree".to_string(),
        }
    }

    #[fixture]
    fn restored_tmux_info(restored_pane_info: PaneInfoWithPid) -> TmuxInfo {
        tmux_info_from_pane(&restored_pane_info, Some("/fixture/tmux.sock"))
    }

    fn normalized_session(session: &Session) -> serde_json::Value {
        let mut value = serde_json::to_value(session).expect("session should serialize");
        value["created_at"] = serde_json::json!("normalized-time");
        value["updated_at"] = serde_json::json!("normalized-time");
        value
    }

    fn pause_candidate(session: &Session, pane_targets: &[(u32, Engine)]) -> PauseCandidate {
        PauseCandidate {
            session_id: session.session_id.clone(),
            pane_targets: pane_targets.to_vec(),
            status: session.status,
            updated_at: session.updated_at,
        }
    }

    #[rstest]
    fn resolves_a_replaced_session_to_its_current_successor(sessions_dir: TempDir) {
        let mut previous: Session = serde_json::from_value(serde_json::json!({
            "session_id": "fixture-previous",
            "cwd": "/fixture/worktree",
            "transcript_path": null,
            "tmux_info": null,
            "status": "ended",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        }))
        .expect("previous session should deserialize");
        previous.ancestor_session_ids = vec!["fixture-root".to_string()];
        let mut replacement = previous.clone();
        replacement.session_id = "fixture-current".to_string();
        replacement.status = SessionStatus::Stopped;
        replacement.engine = Engine::Codex;
        replacement.launched_with_vibe = true;
        store::save_rewind_sessions(sessions_dir.path(), &previous, &replacement)
            .expect("replacement should save");

        let actual = resolve_replaced_pane_session(
            sessions_dir.path(),
            &RestoredPaneSession {
                session_id: "fixture-previous".to_string(),
                ancestor_session_ids: vec!["stale-root".to_string()],
                engine: None,
                launched_with_vibe: false,
                work_type: None,
            },
        )
        .expect("replacement should resolve");

        assert_eq!(
            actual,
            RestoredPaneSession {
                session_id: "fixture-current".to_string(),
                ancestor_session_ids: vec!["fixture-root".to_string()],
                engine: Some(Engine::Codex),
                launched_with_vibe: true,
                work_type: None,
            },
        );
    }

    #[test]
    fn restores_only_the_pane_session_option() {
        assert_eq!(
            restore_pane_commands("%5", "fixture-session"),
            vec![vec![
                "set-option".to_string(),
                "-p".to_string(),
                "-t".to_string(),
                "%5".to_string(),
                TMUX_SESSION_OPTION.to_string(),
                "fixture-session".to_string(),
            ]]
        );
    }

    #[rstest]
    #[case::codex_id_without_saved_engine(
        "00000000-0000-7000-8000-000000000001",
        None,
        Some(Engine::Codex),
        None
    )]
    #[case::codex_id_over_saved_engine(
        "00000000-0000-7000-8000-000000000001",
        Some(Engine::Claude),
        Some(Engine::Codex),
        None
    )]
    #[case::unknown_engine(
        "fixture-session",
        None,
        None,
        Some("cannot tell which engine the session belongs to")
    )]
    fn recreates_a_missing_record_only_with_a_known_engine(
        sessions_dir: TempDir,
        restored_pane_session: RestoredPaneSession,
        restored_pane_info: PaneInfoWithPid,
        restored_tmux_info: TmuxInfo,
        #[case] session_id: &str,
        #[case] saved_engine: Option<Engine>,
        #[case] expected_engine: Option<Engine>,
        #[case] expected_warning: Option<&str>,
    ) {
        let pane_session = RestoredPaneSession {
            session_id: session_id.to_string(),
            engine: saved_engine,
            ..restored_pane_session
        };

        let plan = prepare_restored_pane(
            sessions_dir.path(),
            &pane_session,
            &restored_pane_info,
            &restored_tmux_info,
            Ok(None),
        );
        let engine = store::load_session_from(sessions_dir.path(), session_id)
            .expect("session should load")
            .map(|session| session.engine);

        assert_eq!(
            (plan, engine),
            (
                PaneRestorePlan {
                    commands: restore_pane_commands("%9", session_id),
                    pause_candidate: None,
                    warnings: expected_warning
                        .map(|error| RestoreWarning::SessionRecordRestoreFailed(error.to_string()))
                        .into_iter()
                        .collect(),
                },
                expected_engine,
            ),
        );
    }

    #[rstest]
    fn recreates_a_paused_session_from_saved_and_tmux_metadata(
        sessions_dir: TempDir,
        restored_pane_session: RestoredPaneSession,
        restored_pane_info: PaneInfoWithPid,
        restored_tmux_info: TmuxInfo,
    ) {
        let plan = prepare_restored_pane(
            sessions_dir.path(),
            &restored_pane_session,
            &restored_pane_info,
            &restored_tmux_info,
            Ok(None),
        );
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
            tmux_info: Some(restored_tmux_info),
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
            status_after_permission: None,
            pending_permission_request_ids: BTreeMap::new(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine: Engine::Codex,
            model: None,
            effort: None,
            persistent_skill: None,
        };

        assert_eq!(
            (plan, normalized_session(&actual)),
            (
                PaneRestorePlan {
                    commands: restore_pane_commands("%9", "fixture-session"),
                    pause_candidate: None,
                    warnings: Vec::new(),
                },
                normalized_session(&expected),
            ),
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running, Some(SessionStatus::Running))]
    #[case::waiting_input(SessionStatus::WaitingInput, Some(SessionStatus::WaitingInput))]
    #[case::stopped(SessionStatus::Stopped, Some(SessionStatus::Stopped))]
    #[case::failed(SessionStatus::Failed, Some(SessionStatus::Failed))]
    #[case::paused(SessionStatus::Paused, None)]
    #[case::ended(SessionStatus::Ended, None)]
    fn plans_pause_check_only_for_nonterminal_statuses(
        sessions_dir: TempDir,
        stored_session: Session,
        restored_pane_session: RestoredPaneSession,
        restored_pane_info: PaneInfoWithPid,
        restored_tmux_info: TmuxInfo,
        #[case] status: SessionStatus,
        #[case] expected_candidate_status: Option<SessionStatus>,
    ) {
        let plan = prepare_restored_pane(
            sessions_dir.path(),
            &restored_pane_session,
            &restored_pane_info,
            &restored_tmux_info,
            Ok(Some((status, stored_session.updated_at, Engine::Codex))),
        );

        let pause_candidate = expected_candidate_status.map(|status| PauseCandidate {
            session_id: "fixture-session".to_string(),
            pane_targets: vec![(321, Engine::Codex)],
            status,
            updated_at: stored_session.updated_at,
        });
        assert_eq!(
            plan,
            PaneRestorePlan {
                commands: restore_pane_commands("%9", "fixture-session"),
                pause_candidate,
                warnings: Vec::new(),
            },
        );
    }

    #[rstest]
    fn plans_a_pause_check_without_processes_for_a_dead_pane(
        sessions_dir: TempDir,
        stored_session: Session,
        restored_pane_session: RestoredPaneSession,
        restored_pane_info: PaneInfoWithPid,
        restored_tmux_info: TmuxInfo,
    ) {
        let dead_pane = PaneInfoWithPid {
            pane_pid: None,
            ..restored_pane_info
        };

        let plan = prepare_restored_pane(
            sessions_dir.path(),
            &restored_pane_session,
            &dead_pane,
            &restored_tmux_info,
            Ok(Some((
                SessionStatus::Stopped,
                stored_session.updated_at,
                Engine::Claude,
            ))),
        );

        assert_eq!(
            plan,
            PaneRestorePlan {
                commands: restore_pane_commands("%9", "fixture-session"),
                pause_candidate: Some(PauseCandidate {
                    session_id: "fixture-session".to_string(),
                    pane_targets: Vec::new(),
                    status: SessionStatus::Stopped,
                    updated_at: stored_session.updated_at,
                }),
                warnings: Vec::new(),
            },
        );
    }

    #[rstest]
    fn only_restores_pane_option_and_warns_when_store_update_fails(
        sessions_dir: TempDir,
        restored_pane_session: RestoredPaneSession,
        restored_pane_info: PaneInfoWithPid,
        restored_tmux_info: TmuxInfo,
    ) {
        let plan = prepare_restored_pane(
            sessions_dir.path(),
            &restored_pane_session,
            &restored_pane_info,
            &restored_tmux_info,
            Err(anyhow::anyhow!("fixture store error")),
        );

        assert_eq!(
            plan,
            PaneRestorePlan {
                commands: restore_pane_commands("%9", "fixture-session"),
                pause_candidate: None,
                warnings: vec![RestoreWarning::SessionUpdateFailed(
                    "fixture store error".to_string(),
                )],
            },
        );
    }

    #[rstest]
    fn reports_unavailable_process_snapshot_for_pause_candidates(
        sessions_dir: TempDir,
        stored_session: Session,
    ) {
        store::save_session_to(sessions_dir.path(), &stored_session).expect("session should save");
        let warnings = pause_candidates_if_idle(
            sessions_dir.path(),
            vec![pause_candidate(&stored_session, &[(321, Engine::Claude)])],
            None,
        );
        let actual = store::load_session_from(sessions_dir.path(), "fixture-session")
            .expect("session should load")
            .expect("session should exist");

        assert_eq!(
            (warnings, normalized_session(&actual)),
            (
                vec![PauseWarning::ProcessSnapshotUnavailable(vec![
                    "fixture-session".to_string(),
                ])],
                normalized_session(&stored_session),
            ),
        );
    }

    #[rstest]
    fn keeps_a_session_active_when_any_duplicate_pane_has_a_live_agent(
        sessions_dir: TempDir,
        stored_session: Session,
    ) {
        store::save_session_to(sessions_dir.path(), &stored_session).expect("session should save");
        let mut has_live_agent = |pane_pid, _| pane_pid == 654;
        let warnings = pause_candidates_if_idle(
            sessions_dir.path(),
            vec![
                pause_candidate(&stored_session, &[(321, Engine::Claude)]),
                pause_candidate(&stored_session, &[(654, Engine::Claude)]),
            ],
            Some(&mut has_live_agent),
        );
        let actual = store::load_session_from(sessions_dir.path(), "fixture-session")
            .expect("session should load")
            .expect("session should exist");

        assert_eq!(
            (warnings, normalized_session(&actual)),
            (Vec::new(), normalized_session(&stored_session)),
        );
    }

    #[rstest]
    #[case::running_agent_alive(SessionStatus::Running, true, SessionStatus::Running)]
    #[case::running_agent_missing(SessionStatus::Running, false, SessionStatus::Paused)]
    #[case::waiting_agent_missing(SessionStatus::WaitingInput, false, SessionStatus::Paused)]
    #[case::stopped_agent_missing(SessionStatus::Stopped, false, SessionStatus::Paused)]
    #[case::failed_agent_missing(SessionStatus::Failed, false, SessionStatus::Paused)]
    #[case::paused_agent_missing(SessionStatus::Paused, false, SessionStatus::Paused)]
    #[case::ended_agent_missing(SessionStatus::Ended, false, SessionStatus::Ended)]
    fn pauses_only_sessions_without_a_live_agent(
        sessions_dir: TempDir,
        mut stored_session: Session,
        #[case] initial_status: SessionStatus,
        #[case] pane_has_live_agent: bool,
        #[case] expected_status: SessionStatus,
    ) {
        stored_session.status = initial_status;
        store::save_session_to(sessions_dir.path(), &stored_session).expect("session should save");

        let mut has_live_agent = |_: u32, _| pane_has_live_agent;
        let warnings = pause_candidates_if_idle(
            sessions_dir.path(),
            vec![PauseCandidate {
                session_id: "fixture-session".to_string(),
                pane_targets: vec![(321, Engine::Claude)],
                status: initial_status,
                updated_at: stored_session.updated_at,
            }],
            Some(&mut has_live_agent),
        );
        let actual = store::load_session_from(sessions_dir.path(), "fixture-session")
            .expect("session should load")
            .expect("session should exist");
        let mut expected = stored_session;
        expected.status = expected_status;
        assert_eq!(
            (warnings, normalized_session(&actual)),
            (Vec::new(), normalized_session(&expected)),
        );
    }

    #[rstest]
    fn does_not_pause_a_session_changed_after_restore_read_its_status(
        sessions_dir: TempDir,
        stored_session: Session,
    ) {
        store::save_session_to(sessions_dir.path(), &stored_session).expect("session should save");
        let expected_updated_at = stored_session.updated_at;
        store::update_session_in(sessions_dir.path(), "fixture-session", |current| {
            current.status = SessionStatus::WaitingInput;
            current.updated_at = expected_updated_at + chrono::Duration::seconds(1);
            true
        })
        .expect("concurrent update should succeed");

        pause_session_if_unchanged(
            sessions_dir.path(),
            "fixture-session",
            SessionStatus::Running,
            expected_updated_at,
            false,
        )
        .expect("stale restore snapshot should be ignored");

        let actual = store::load_session_from(sessions_dir.path(), "fixture-session")
            .expect("session should load")
            .expect("session should exist");
        let mut expected = stored_session;
        expected.status = SessionStatus::WaitingInput;
        expected.updated_at += chrono::Duration::seconds(1);
        assert_eq!(
            serde_json::to_value(actual).expect("actual session should serialize"),
            serde_json::to_value(expected).expect("expected session should serialize"),
        );
    }
}
