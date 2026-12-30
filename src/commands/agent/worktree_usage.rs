//! Which agent sessions use a linked worktree.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::types::{Session, TmuxInfo};
use crate::infra::tmux;

/// IDs of the `sessions` whose recorded cwd is inside `worktree_root`, unless
/// their pane is confirmed dead. Unknown pane liveness counts as use.
pub(super) fn worktree_user_ids<'a>(
    sessions: impl IntoIterator<Item = &'a Session>,
    worktree_root: &Path,
    mut is_pane_alive: impl FnMut(&TmuxInfo) -> Option<bool>,
) -> Vec<String> {
    sessions
        .into_iter()
        .filter(|session| {
            path_is_within_worktree(&session.cwd, worktree_root)
                && !session
                    .tmux_info
                    .as_ref()
                    .is_some_and(|info| is_pane_alive(info) == Some(false))
        })
        .map(|session| session.session_id.clone())
        .collect()
}

/// IDs of sessions using each linked worktree, canonicalizing session paths once.
pub(super) fn worktree_user_ids_by_root<'a>(
    sessions: impl IntoIterator<Item = &'a Session>,
    worktree_roots: &[PathBuf],
    mut is_pane_alive: impl FnMut(&TmuxInfo) -> Option<bool>,
) -> HashMap<std::path::PathBuf, Vec<String>> {
    let roots = worktree_roots
        .iter()
        .map(|root| canonicalize_or_keep(root))
        .collect::<Vec<_>>();
    let mut users = roots
        .iter()
        .cloned()
        .map(|root| (root, Vec::new()))
        .collect::<HashMap<_, _>>();

    for session in sessions {
        let cwd = canonicalize_or_keep(&session.cwd);
        let matching_roots = roots
            .iter()
            .filter(|root| cwd.starts_with(root.as_path()))
            .cloned()
            .collect::<Vec<_>>();
        if matching_roots.is_empty()
            || session
                .tmux_info
                .as_ref()
                .is_some_and(|info| is_pane_alive(info) == Some(false))
        {
            continue;
        }
        for root in matching_roots {
            if let Some(ids) = users.get_mut(&root) {
                ids.push(session.session_id.clone());
            }
        }
    }
    users
}

/// Pane liveness as reported by the tmux server each session recorded.
pub(super) fn tmux_pane_liveness() -> impl FnMut(&TmuxInfo) -> Option<bool> {
    let mut pane_liveness = tmux::PaneLiveness::default();
    move |info| {
        pane_liveness.cache_socket(
            info.socket_path.as_deref(),
            tmux::list_all_pane_ids_for_socket,
        );
        pane_liveness.is_alive(info.socket_path.as_deref(), &info.pane_id)
    }
}

pub(super) fn path_is_within_worktree(path: &Path, worktree_root: &Path) -> bool {
    canonicalize_or_keep(path).starts_with(canonicalize_or_keep(worktree_root))
}

fn canonicalize_or_keep(path: &Path) -> std::path::PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use serde_json::json;

    use super::*;

    fn session(session_id: &str, cwd: &Path, pane_id: Option<&str>) -> Session {
        serde_json::from_value(json!({
            "session_id": session_id,
            "cwd": cwd,
            "status": "stopped",
            "tmux_info": pane_id.map(|pane_id| json!({
                "session_name": "fixture-session",
                "window_name": "fixture-window",
                "window_index": 0,
                "pane_id": pane_id,
            })),
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
        }))
        .unwrap()
    }

    #[test]
    fn groups_live_sessions_by_worktree_with_the_reuse_guard_predicate() {
        let directory = tempfile::tempdir().unwrap();
        let outer = directory.path().join("outer");
        let inner = outer.join("inner");
        let outside = directory.path().join("outside");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let sessions = [
            session("session-live", &inner, Some("%1")),
            session("session-dead", &outer, Some("%2")),
            session("session-outside", &outside, Some("%3")),
        ];
        let liveness_checks = Cell::new(0);

        let users = worktree_user_ids_by_root(&sessions, &[outer.clone(), inner.clone()], |info| {
            liveness_checks.set(liveness_checks.get() + 1);
            Some(info.pane_id != "%2")
        });

        assert_eq!(
            (users, liveness_checks.get()),
            (
                HashMap::from([
                    (
                        outer.canonicalize().unwrap(),
                        vec!["session-live".to_owned()]
                    ),
                    (
                        inner.canonicalize().unwrap(),
                        vec!["session-live".to_owned()]
                    ),
                ]),
                2,
            ),
        );
    }
}
