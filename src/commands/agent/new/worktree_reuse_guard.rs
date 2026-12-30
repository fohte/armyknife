//! Keeps a new session out of a linked worktree that another session uses.

use std::path::Path;

use anyhow::{Context, Result};

use crate::commands::agent::error::CcError;
use crate::commands::agent::types::{Session, TmuxInfo};
use crate::commands::agent::worktree_usage::worktree_user_ids;
use crate::infra::git::has_recent_launch;

/// Refuses to reuse the worktree at `worktree_path` while a session uses it or
/// is being launched in it.
pub(super) fn ensure_worktree_is_free(
    worktree_path: &Path,
    git_dir: &Path,
    list_sessions: impl FnOnce() -> Result<Vec<Session>>,
    is_pane_alive: impl FnMut(&TmuxInfo) -> Option<bool>,
) -> Result<()> {
    match inspect_worktree_usage(worktree_path, git_dir, list_sessions, is_pane_alive, || {
        format!(
            "Failed to list agent sessions, so worktree '{}' is not reused",
            worktree_path.display()
        )
    })? {
        WorktreeUsage::Free => Ok(()),
        WorktreeUsage::InUse(session_ids) => Err(CcError::WorktreeInUse {
            path: worktree_path.to_path_buf(),
            session_ids,
        }
        .into()),
        WorktreeUsage::LaunchInProgress => {
            Err(CcError::WorktreeLaunchInProgress(worktree_path.to_path_buf()).into())
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum WorktreeUsage {
    Free,
    InUse(Vec<String>),
    LaunchInProgress,
}

pub(super) fn inspect_worktree_usage(
    worktree_path: &Path,
    git_dir: &Path,
    list_sessions: impl FnOnce() -> Result<Vec<Session>>,
    mut is_pane_alive: impl FnMut(&TmuxInfo) -> Option<bool>,
    session_list_error: impl FnOnce() -> String,
) -> Result<WorktreeUsage> {
    let sessions = list_sessions().with_context(session_list_error)?;
    let session_ids = worktree_user_ids(&sessions, worktree_path, is_pane_alive);
    if !session_ids.is_empty() {
        return Ok(WorktreeUsage::InUse(session_ids));
    }
    if has_recent_launch(git_dir)? {
        return Ok(WorktreeUsage::LaunchInProgress);
    }
    Ok(WorktreeUsage::Free)
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::time::{Duration, SystemTime};

    use anyhow::anyhow;
    use rstest::{fixture, rstest};
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::infra::git::WorktreeLaunchMarker;

    struct Worktree {
        path: TempDir,
        git_dir: TempDir,
    }

    #[fixture]
    fn worktree() -> Worktree {
        Worktree {
            path: tempfile::tempdir().unwrap(),
            git_dir: tempfile::tempdir().unwrap(),
        }
    }

    fn session(session_id: &str, cwd: &Path) -> Session {
        serde_json::from_value(json!({
            "session_id": session_id,
            "cwd": cwd,
            "status": "stopped",
            "tmux_info": {
                "session_name": "sample",
                "window_name": "sample",
                "window_index": 0,
                "pane_id": "%1",
            },
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
        }))
        .unwrap()
    }

    fn check(
        worktree: &Worktree,
        sessions: Result<Vec<Session>>,
        pane_alive: Option<bool>,
    ) -> Result<(), String> {
        ensure_worktree_is_free(
            worktree.path.path(),
            worktree.git_dir.path(),
            || sessions,
            |_| pane_alive,
        )
        .map_err(|error| error.to_string())
    }

    #[rstest]
    #[case::live_pane_at_the_root("", Some(true))]
    #[case::live_pane_in_a_subdirectory("src", Some(true))]
    #[case::unknown_pane_liveness("", None)]
    fn refuses_a_worktree_that_a_session_uses(
        worktree: Worktree,
        #[case] subdirectory: &str,
        #[case] pane_alive: Option<bool>,
    ) {
        let cwd = worktree.path.path().join(subdirectory);
        std::fs::create_dir_all(&cwd).unwrap();

        let actual = check(
            &worktree,
            Ok(vec![session("sample-session", &cwd)]),
            pane_alive,
        );

        assert_eq!(
            actual,
            Err(format!(
                "Worktree '{}' is in use by agent session(s): sample-session. \
                 Use a different branch name, or close the session(s) with \
                 `a agent close <session-id> --keep-worktree`",
                worktree.path.path().display()
            )),
        );
    }

    #[rstest]
    fn reports_a_worktree_in_use_for_an_active_session(worktree: Worktree) {
        let actual = inspect_worktree_usage(
            worktree.path.path(),
            worktree.git_dir.path(),
            || Ok(vec![session("fixture-session", worktree.path.path())]),
            |_| Some(true),
            || "Failed to inspect fixture session state".to_string(),
        )
        .ok();

        assert_eq!(
            actual,
            Some(WorktreeUsage::InUse(vec!["fixture-session".to_string()])),
        );
    }

    #[rstest]
    #[case::still_running(false)]
    #[case::just_finished(true)]
    fn refuses_a_worktree_with_a_recent_launch_and_no_session_record(
        worktree: Worktree,
        #[case] finished: bool,
    ) {
        let marker = WorktreeLaunchMarker::place(worktree.git_dir.path()).unwrap();
        let _running = if finished {
            marker.finish();
            None
        } else {
            Some(marker)
        };

        let actual = check(&worktree, Ok(Vec::new()), Some(true));

        assert_eq!(
            actual,
            Err(format!(
                "Another agent session is starting, or has just started, in worktree '{}'. \
                 Use a different branch name, or retry in a minute",
                worktree.path.path().display()
            )),
        );
    }

    #[rstest]
    fn reports_a_recent_launch_without_blocking_an_explicit_reuse(worktree: Worktree) {
        let marker = WorktreeLaunchMarker::place(worktree.git_dir.path()).unwrap();

        let actual = inspect_worktree_usage(
            worktree.path.path(),
            worktree.git_dir.path(),
            || Ok(Vec::new()),
            |_| Some(true),
            || "Failed to inspect fixture session state".to_string(),
        )
        .ok();
        drop(marker);

        assert_eq!(actual, Some(WorktreeUsage::LaunchInProgress));
    }

    #[rstest]
    fn reuses_a_worktree_with_only_a_dead_session_and_an_expired_marker(worktree: Worktree) {
        WorktreeLaunchMarker::place(worktree.git_dir.path())
            .unwrap()
            .finish();
        for entry in std::fs::read_dir(worktree.git_dir.path()).unwrap() {
            File::options()
                .write(true)
                .open(entry.unwrap().path())
                .unwrap()
                .set_modified(SystemTime::now() - Duration::from_secs(61))
                .unwrap();
        }
        let sessions = vec![session("dead-session", worktree.path.path())];

        assert_eq!(check(&worktree, Ok(sessions), Some(false)), Ok(()));
    }

    #[rstest]
    fn reuses_a_worktree_that_no_session_is_inside(worktree: Worktree) {
        let sessions = vec![session("outside-session", worktree.git_dir.path())];

        assert_eq!(check(&worktree, Ok(sessions), Some(true)), Ok(()));
    }

    #[rstest]
    fn refuses_when_sessions_cannot_be_listed(worktree: Worktree) {
        let actual = check(&worktree, Err(anyhow!("store unavailable")), Some(true));

        assert_eq!(
            actual,
            Err(format!(
                "Failed to list agent sessions, so worktree '{}' is not reused",
                worktree.path.path().display()
            )),
        );
    }
}
