use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::super::super::store;
use super::super::state_file::RestoredPaneSession;
use crate::infra::tmux::PaneInfoWithPid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RestoredPane {
    pub(super) pane_position: String,
    pub(super) pane_session: RestoredPaneSession,
    pub(super) pane_info: PaneInfoWithPid,
}

pub(super) fn prepare_restored_panes(
    sessions_dir: &Path,
    pane_sessions: &HashMap<String, RestoredPaneSession>,
    panes_by_position: &HashMap<String, PaneInfoWithPid>,
    pane_listing_succeeded: bool,
    mut create_window: impl FnMut(&str, &Path, &str) -> crate::infra::tmux::Result<PaneInfoWithPid>,
) -> Vec<RestoredPane> {
    if !pane_listing_succeeded {
        return Vec::new();
    }

    let mut positions: Vec<_> = pane_sessions.iter().collect();
    positions.sort_by(|(left, _), (right, _)| left.cmp(right));
    let session_ids_with_existing_panes: HashSet<_> = positions
        .iter()
        .filter(|(pane_position, _)| panes_by_position.contains_key(*pane_position))
        .map(|(_, pane_session)| pane_session.session_id.clone())
        .collect();
    let mut assigned_session_ids = HashSet::new();
    let mut restored_panes = Vec::new();

    for (pane_position, pane_session) in positions {
        if let Some(pane_info) = panes_by_position.get(pane_position) {
            assigned_session_ids.insert(pane_session.session_id.clone());
            restored_panes.push(RestoredPane {
                pane_position: pane_position.clone(),
                pane_session: pane_session.clone(),
                pane_info: pane_info.clone(),
            });
            continue;
        }
        if session_ids_with_existing_panes.contains(&pane_session.session_id) {
            tracing::warn!(
                event = "agent.resurrect.restore.pane_skipped",
                pane_position = %pane_position,
                session_id = %pane_session.session_id,
                reason = "session already has a restored pane",
            );
            continue;
        }
        if assigned_session_ids.contains(&pane_session.session_id) {
            tracing::warn!(
                event = "agent.resurrect.restore.pane_skipped",
                pane_position = %pane_position,
                session_id = %pane_session.session_id,
                reason = "session already assigned",
            );
            continue;
        }

        let session = match store::load_session_from(sessions_dir, &pane_session.session_id) {
            Ok(Some(session)) => session,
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
        if !session.cwd.is_dir() {
            tracing::warn!(
                event = "agent.resurrect.restore.pane_skipped",
                pane_position = %pane_position,
                session_id = %pane_session.session_id,
                cwd = %session.cwd.display(),
                reason = "working directory missing",
            );
            continue;
        }
        let Some(tmux_session_name) = tmux_session_name_from_position(pane_position) else {
            tracing::warn!(
                event = "agent.resurrect.restore.pane_skipped",
                pane_position = %pane_position,
                session_id = %pane_session.session_id,
                reason = "invalid saved pane position",
            );
            continue;
        };
        let window_name = format!("restore-{}", pane_session.session_id);
        match create_window(tmux_session_name, &session.cwd, &window_name) {
            Ok(pane_info) => {
                assigned_session_ids.insert(pane_session.session_id.clone());
                restored_panes.push(RestoredPane {
                    pane_position: pane_position.clone(),
                    pane_session: pane_session.clone(),
                    pane_info,
                });
            }
            Err(error) => tracing::warn!(
                event = "agent.resurrect.restore.pane_skipped",
                pane_position = %pane_position,
                session_id = %pane_session.session_id,
                %error,
            ),
        }
    }

    restored_panes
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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::{RestoredPane, RestoredPaneSession, prepare_restored_panes};
    use crate::commands::agent::store;
    use crate::commands::agent::types::Session;
    use crate::infra::tmux::PaneInfoWithPid;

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
            ancestor_session_ids: Vec::new(),
            engine: None,
            launched_with_vibe: false,
            work_type: None,
        }
    }

    #[fixture]
    fn pane_info() -> PaneInfoWithPid {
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

    #[rstest]
    fn existing_saved_pane_prevents_a_fallback_window_for_the_same_session(
        sessions_dir: TempDir,
        stored_session: Session,
        restored_pane_session: RestoredPaneSession,
        pane_info: PaneInfoWithPid,
    ) {
        store::save_session_to(sessions_dir.path(), &stored_session).expect("session should save");
        let pane_sessions = HashMap::from([
            (
                "fixture-session-name:1.0".to_string(),
                restored_pane_session.clone(),
            ),
            (
                "fixture-session-name:2.0".to_string(),
                restored_pane_session.clone(),
            ),
        ]);
        let panes_by_position =
            HashMap::from([("fixture-session-name:2.0".to_string(), pane_info.clone())]);
        let mut create_calls = 0;

        let actual = prepare_restored_panes(
            sessions_dir.path(),
            &pane_sessions,
            &panes_by_position,
            true,
            |_, _, _| {
                create_calls += 1;
                Ok(pane_info.clone())
            },
        );

        assert_eq!(
            (actual, create_calls),
            (
                vec![RestoredPane {
                    pane_position: "fixture-session-name:2.0".to_string(),
                    pane_session: restored_pane_session,
                    pane_info,
                }],
                0,
            ),
        );
    }

    #[rstest]
    fn creates_one_fallback_window_from_the_saved_session_and_working_directory(
        sessions_dir: TempDir,
        mut stored_session: Session,
        restored_pane_session: RestoredPaneSession,
        pane_info: PaneInfoWithPid,
    ) {
        stored_session.cwd = sessions_dir.path().to_path_buf();
        store::save_session_to(sessions_dir.path(), &stored_session).expect("session should save");
        let pane_sessions = HashMap::from([
            (
                "fixture-session-name:1.0".to_string(),
                restored_pane_session.clone(),
            ),
            (
                "fixture-session-name:2.0".to_string(),
                restored_pane_session.clone(),
            ),
        ]);
        let mut create_calls = Vec::new();

        let actual = prepare_restored_panes(
            sessions_dir.path(),
            &pane_sessions,
            &HashMap::new(),
            true,
            |session_name, cwd, window_name| {
                create_calls.push((
                    session_name.to_string(),
                    cwd.to_path_buf(),
                    window_name.to_string(),
                ));
                Ok(pane_info.clone())
            },
        );

        assert_eq!(
            (actual, create_calls),
            (
                vec![RestoredPane {
                    pane_position: "fixture-session-name:1.0".to_string(),
                    pane_session: restored_pane_session,
                    pane_info,
                }],
                vec![(
                    "fixture-session-name".to_string(),
                    sessions_dir.path().to_path_buf(),
                    "restore-fixture-session".to_string(),
                )],
            ),
        );
    }

    #[rstest]
    fn does_not_create_fallback_windows_when_pane_listing_failed(
        sessions_dir: TempDir,
        stored_session: Session,
        restored_pane_session: RestoredPaneSession,
    ) {
        store::save_session_to(sessions_dir.path(), &stored_session).expect("session should save");
        let mut create_calls = 0;

        let actual = prepare_restored_panes(
            sessions_dir.path(),
            &HashMap::from([(
                "fixture-session-name:1.0".to_string(),
                restored_pane_session,
            )]),
            &HashMap::new(),
            false,
            |_, _, _| {
                create_calls += 1;
                Err(crate::infra::tmux::TmuxError::NotInTmux)
            },
        );

        assert_eq!((actual, create_calls), (Vec::new(), 0));
    }

    #[rstest]
    #[case::session_record_missing(false, 0)]
    #[case::tmux_window_creation_failed(true, 1)]
    fn skips_fallback_window_when_prerequisites_are_missing_or_creation_fails(
        sessions_dir: TempDir,
        stored_session: Session,
        restored_pane_session: RestoredPaneSession,
        #[case] session_record_exists: bool,
        #[case] expected_create_calls: usize,
    ) {
        if session_record_exists {
            let mut stored_session = stored_session;
            stored_session.cwd = sessions_dir.path().to_path_buf();
            store::save_session_to(sessions_dir.path(), &stored_session)
                .expect("session should save");
        }
        let mut create_calls = 0;
        let actual = prepare_restored_panes(
            sessions_dir.path(),
            &HashMap::from([(
                "fixture-session-name:1.0".to_string(),
                restored_pane_session,
            )]),
            &HashMap::new(),
            true,
            |_, _, _| {
                create_calls += 1;
                Err(crate::infra::tmux::TmuxError::NotInTmux)
            },
        );

        assert_eq!((actual, create_calls), (Vec::new(), expected_create_calls));
    }

    #[rstest]
    fn skips_fallback_window_when_the_saved_working_directory_is_missing(
        sessions_dir: TempDir,
        mut stored_session: Session,
        restored_pane_session: RestoredPaneSession,
    ) {
        stored_session.cwd = sessions_dir.path().join("missing-working-directory");
        store::save_session_to(sessions_dir.path(), &stored_session).expect("session should save");
        let mut create_calls = 0;
        let actual = prepare_restored_panes(
            sessions_dir.path(),
            &HashMap::from([(
                "fixture-session-name:1.0".to_string(),
                restored_pane_session,
            )]),
            &HashMap::new(),
            true,
            |_, _, _| {
                create_calls += 1;
                Err(crate::infra::tmux::TmuxError::NotInTmux)
            },
        );

        assert_eq!((actual, create_calls), (Vec::new(), 0));
    }
}
