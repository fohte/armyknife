use std::collections::{HashMap, HashSet};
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
    let mut pause_candidates = Vec::new();
    let mut assigned_session_ids = HashSet::new();
    let mut queued_count = 0;
    for (pane_position, saved_pane_session) in &pane_sessions {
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
        let was_assigned = assigned_session_ids.contains(&pane_session.session_id);
        let pane_info = match pane_info_for_restore(
            &sessions_dir,
            pane_position,
            &pane_session.session_id,
            &panes_by_position,
            &mut assigned_session_ids,
            tmux::create_restore_window,
        ) {
            Ok(Some(pane_info)) => pane_info,
            Ok(None) if was_assigned => {
                tracing::warn!(
                    event = "agent.resurrect.restore.pane_skipped",
                    pane_position = %pane_position,
                    session_id = %pane_session.session_id,
                    reason = "session already assigned",
                );
                continue;
            }
            Ok(None) => {
                tracing::warn!(
                    event = "agent.resurrect.restore.pane_skipped",
                    pane_position = %pane_position,
                    session_id = %pane_session.session_id,
                    reason = "session record missing",
                );
                continue;
            }
            Err(error) => {
                tracing::warn!(
                    event = "agent.resurrect.restore.pane_skipped",
                    pane_position = %pane_position,
                    session_id = %pane_session.session_id,
                    %error,
                );
                continue;
            }
        };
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

fn pane_info_for_restore(
    sessions_dir: &Path,
    pane_position: &str,
    session_id: &str,
    panes_by_position: &HashMap<String, PaneInfoWithPid>,
    assigned_session_ids: &mut HashSet<String>,
    create_window: impl FnOnce(&str, &Path, &str) -> crate::infra::tmux::Result<PaneInfoWithPid>,
) -> Result<Option<PaneInfoWithPid>> {
    if let Some(pane_info) = panes_by_position.get(pane_position) {
        assigned_session_ids.insert(session_id.to_string());
        return Ok(Some(pane_info.clone()));
    }
    if assigned_session_ids.contains(session_id) {
        return Ok(None);
    }

    let Some(session) = store::load_session_from(sessions_dir, session_id)? else {
        return Ok(None);
    };
    let Some(tmux_session_name) = tmux_session_name_from_position(pane_position) else {
        anyhow::bail!("invalid saved pane position `{pane_position}`");
    };
    let window_name = format!("restore-{session_id}");
    let pane_info = create_window(tmux_session_name, &session.cwd, &window_name)?;
    assigned_session_ids.insert(session_id.to_string());
    Ok(Some(pane_info))
}

fn tmux_session_name_from_position(pane_position: &str) -> Option<&str> {
    let (session_name, indexes) = pane_position.rsplit_once(':')?;
    let (window_index, pane_index) = indexes.split_once('.')?;
    if session_name.is_empty()
        || window_index.parse::<u32>().is_err()
        || pane_index.parse::<u32>().is_err()
    {
        return None;
    }
    Some(session_name)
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
                    pane_targets: vec![(pane_info.pane_pid, engine)],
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
            pane_pid: 321,
            pane_current_path: "/fixture/worktree".to_string(),
        }
    }

    #[fixture]
    fn restored_tmux_info(restored_pane_info: PaneInfoWithPid) -> TmuxInfo {
        tmux_info_from_pane(&restored_pane_info, Some("/fixture/tmux.sock"))
    }

    #[rstest]
    fn creates_only_one_fallback_window_for_a_session(
        sessions_dir: TempDir,
        stored_session: Session,
        restored_pane_info: PaneInfoWithPid,
    ) {
        store::save_session_to(sessions_dir.path(), &stored_session).expect("session should save");
        let panes_by_position = HashMap::new();
        let mut assigned_session_ids = HashSet::new();
        let mut create_calls = Vec::new();

        let first = pane_info_for_restore(
            sessions_dir.path(),
            "fixture-session-name:2.0",
            "fixture-session",
            &panes_by_position,
            &mut assigned_session_ids,
            |session_name, cwd, window_name| {
                create_calls.push((
                    session_name.to_string(),
                    cwd.to_path_buf(),
                    window_name.to_string(),
                ));
                Ok(restored_pane_info.clone())
            },
        )
        .expect("first fallback window should be created");
        let second = pane_info_for_restore(
            sessions_dir.path(),
            "fixture-session-name:3.0",
            "fixture-session",
            &panes_by_position,
            &mut assigned_session_ids,
            |_, _, _| {
                create_calls.push((
                    "unexpected".to_string(),
                    PathBuf::new(),
                    "unexpected".to_string(),
                ));
                Ok(restored_pane_info.clone())
            },
        )
        .expect("already assigned session should be skipped");

        assert_eq!(
            (first, second, create_calls),
            (
                Some(restored_pane_info),
                None,
                vec![(
                    "fixture-session-name".to_string(),
                    PathBuf::from("/fixture/worktree"),
                    "restore-fixture-session".to_string(),
                )],
            ),
        );
    }

    #[rstest]
    fn skips_fallback_window_creation_when_the_session_record_is_missing(sessions_dir: TempDir) {
        let mut create_calls = 0;
        let actual = pane_info_for_restore(
            sessions_dir.path(),
            "fixture-session-name:2.0",
            "missing-session",
            &HashMap::new(),
            &mut HashSet::new(),
            |_, _, _| {
                create_calls += 1;
                Err(crate::infra::tmux::TmuxError::NotInTmux)
            },
        )
        .expect("missing session row should be skipped");

        assert_eq!((actual, create_calls), (None, 0));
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
            pending_permission_request_ids: BTreeMap::new(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            engine: Engine::Codex,
            model: None,
            effort: None,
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
