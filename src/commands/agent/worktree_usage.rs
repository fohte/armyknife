//! Which agent sessions use a linked worktree.

use std::path::Path;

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
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let worktree_root = worktree_root
        .canonicalize()
        .unwrap_or_else(|_| worktree_root.to_path_buf());
    path.starts_with(worktree_root)
}
