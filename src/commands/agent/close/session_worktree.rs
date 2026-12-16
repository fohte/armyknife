use std::io::{self, Write};
use std::path::Path;

use anyhow::Result;

use super::{Session, TmuxInfo};
use crate::infra::tmux;

pub(super) struct SessionWorktreeContext<'a> {
    pub(super) session: &'a Session,
    pub(super) force: bool,
    pub(super) parent_session_id: Option<&'a str>,
    pub(super) worktree_root: &'a Path,
}

pub(super) fn find_shared_worktree_session_ids(
    context: &SessionWorktreeContext<'_>,
) -> Result<Vec<String>> {
    let sessions = super::super::store::list_sessions()?;
    let mut pane_liveness = tmux::PaneLiveness::default();
    collect_shared_worktree_session_ids(
        context,
        &sessions,
        super::super::store::load_session,
        |info| {
            pane_liveness.cache_socket(
                info.socket_path.as_deref(),
                tmux::list_all_pane_ids_for_socket,
            );
            pane_liveness.is_alive(info.socket_path.as_deref(), &info.pane_id)
        },
    )
}

pub(super) fn collect_shared_worktree_session_ids(
    context: &SessionWorktreeContext<'_>,
    sessions: &[Session],
    load_session: impl FnOnce(&str) -> Result<Option<Session>>,
    mut is_pane_alive: impl FnMut(&TmuxInfo) -> Option<bool>,
) -> Result<Vec<String>> {
    let mut session_ids = sessions
        .iter()
        .filter(|session| {
            session.session_id != context.session.session_id
                && super::worktree::path_is_within_worktree(&session.cwd, context.worktree_root)
                && !session
                    .tmux_info
                    .as_ref()
                    .is_some_and(|info| is_pane_alive(info) == Some(false))
        })
        .map(|session| session.session_id.clone())
        .collect::<Vec<_>>();

    // A missing caller record cannot establish that its cwd is outside this worktree.
    if let Some(parent_session_id) = context.parent_session_id
        && !sessions
            .iter()
            .any(|session| session.session_id == parent_session_id)
        && load_session(parent_session_id)?.is_none()
    {
        session_ids.push(parent_session_id.to_string());
    }

    session_ids.sort();
    session_ids.dedup();
    Ok(session_ids)
}

pub(super) fn write_worktree_kept_warning(
    writer: &mut impl Write,
    session_ids: &[String],
) -> io::Result<()> {
    writeln!(
        writer,
        "Keeping worktree because these agent sessions still use it: {}",
        session_ids.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::commands::agent::close::test_support::{session, tmux_info};

    fn linked_session(session_id: &str, cwd: &str, pane_id: Option<&str>) -> Session {
        let mut session = session();
        session.session_id = session_id.to_string();
        session.cwd = PathBuf::from(cwd);
        session.tmux_info = pane_id.map(|pane_id| {
            let mut info = tmux_info();
            info.pane_id = pane_id.to_string();
            info
        });
        session
    }

    #[test]
    fn collects_only_live_sessions_inside_the_worktree_and_missing_parent() {
        let target = linked_session("target", "/tmp/worktrees/feature", Some("%target"));
        let sessions = vec![
            target.clone(),
            linked_session("child", "/tmp/worktrees/feature/src", Some("%child")),
            linked_session("stale", "/tmp/worktrees/feature", Some("%stale")),
            linked_session("outside", "/tmp/other-repo", Some("%outside")),
            linked_session("unknown", "/tmp/worktrees/feature/docs", None),
        ];
        let context = SessionWorktreeContext {
            session: &target,
            force: false,
            parent_session_id: Some("missing-parent"),
            worktree_root: Path::new("/tmp/worktrees/feature"),
        };

        let actual = collect_shared_worktree_session_ids(
            &context,
            &sessions,
            |_| Ok(None),
            |info| Some(info.pane_id != "%stale"),
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            actual,
            Ok(vec![
                "child".to_string(),
                "missing-parent".to_string(),
                "unknown".to_string(),
            ]),
        );
    }

    #[test]
    fn treats_an_unresolved_child_caller_as_using_the_worktree() {
        let mut target = linked_session("child", "/tmp/worktrees/feature", Some("%child"));
        target.ancestor_session_ids = vec!["parent-session".to_string()];
        let context = SessionWorktreeContext {
            session: &target,
            force: false,
            parent_session_id: Some("parent-session"),
            worktree_root: Path::new("/tmp/worktrees/feature"),
        };

        let actual = collect_shared_worktree_session_ids(
            &context,
            &[target.clone()],
            |_| Ok(None),
            |_| None,
        )
        .map_err(|error| error.to_string());

        assert_eq!(actual, Ok(vec!["parent-session".to_string()]));
    }
}
