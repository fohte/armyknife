use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::super::{CloseArgs, CloseChildrenChoice, LiveCloseRuntime, Session};

pub(super) struct WorktreeCloseOperations<
    Prepare,
    CloseChildren,
    CloseRemainingChildren,
    Validate,
    Load,
    Close,
    Remove,
> {
    pub(super) close_children: CloseChildren,
    pub(super) close_remaining_children: CloseRemainingChildren,
    pub(super) prepare: Prepare,
    pub(super) validate_session: Validate,
    pub(super) load_session: Load,
    pub(super) close_session: Close,
    pub(super) remove_worktree: Remove,
}

pub(super) async fn close_worktree_child_sessions(
    target_sessions: Vec<Session>,
    worktree_root: PathBuf,
    current_pane_id: Option<String>,
    args: CloseArgs,
) -> Result<std::collections::HashSet<String>> {
    let target_session_ids = target_sessions
        .iter()
        .map(|session| session.session_id.clone())
        .collect::<std::collections::HashSet<_>>();
    let mut processed_session_ids = std::collections::HashSet::new();
    let mut closed_children = Vec::new();
    let mut closed_target_sessions = std::collections::HashSet::new();

    loop {
        let all_sessions = super::super::super::store::list_all_sessions()?;
        let planned_children = match super::super::children::plan_worktree_children_to_close(
            &target_sessions,
            &all_sessions,
            args.children,
            &mut io::sink(),
        ) {
            Ok(children) => children,
            Err(error)
                if error
                    .downcast_ref::<super::super::CloseChildrenChoiceRequired>()
                    .is_some() =>
            {
                super::super::children::plan_worktree_children_to_close(
                    &target_sessions,
                    &all_sessions,
                    args.children,
                    &mut io::stderr(),
                )?
            }
            Err(error) => return Err(error),
        };
        let planned_children = planned_children
            .into_iter()
            .filter(|child| !processed_session_ids.contains(&child.session_id))
            .collect::<Vec<_>>();
        if planned_children.is_empty() {
            return Ok(closed_target_sessions);
        }

        processed_session_ids.extend(
            planned_children
                .iter()
                .map(|child| child.session_id.clone()),
        );
        let closed_in_batch = close_planned_children_with(
            planned_children,
            PlannedChildrenCloseContext {
                target_session_ids: &target_session_ids,
                worktree_root: &worktree_root,
                current_pane_id: current_pane_id.as_deref(),
                args: &args,
                closed_children: &mut closed_children,
            },
            |session, force, pane_id| {
                super::validate_worktree_session(session, force, pane_id, &LiveCloseRuntime)?;
                super::close_validated_worktree_session_with_runtime(
                    session,
                    force,
                    pane_id,
                    &LiveCloseRuntime,
                )
            },
            |session, child_args| async move {
                super::super::session_close::close_session_value_without_child_plan(
                    &session,
                    &child_args,
                )
                .await
            },
        )
        .await?;
        closed_target_sessions.extend(closed_in_batch);

        if args.children != Some(CloseChildrenChoice::Close) {
            return Ok(closed_target_sessions);
        }
    }
}

pub(super) struct PlannedChildrenCloseContext<'a> {
    pub(super) target_session_ids: &'a std::collections::HashSet<String>,
    pub(super) worktree_root: &'a Path,
    pub(super) current_pane_id: Option<&'a str>,
    pub(super) args: &'a CloseArgs,
    pub(super) closed_children: &'a mut Vec<String>,
}

pub(super) async fn close_planned_children_with<W, E, Efut>(
    children: Vec<Session>,
    context: PlannedChildrenCloseContext<'_>,
    mut close_worktree_session: W,
    mut close_external_session: E,
) -> Result<std::collections::HashSet<String>>
where
    W: FnMut(&Session, bool, Option<&str>) -> Result<()>,
    E: FnMut(Session, CloseArgs) -> Efut,
    Efut: Future<Output = Result<()>>,
{
    let PlannedChildrenCloseContext {
        target_session_ids,
        worktree_root,
        current_pane_id,
        args,
        closed_children,
    } = context;
    let mut closed_target_sessions = std::collections::HashSet::new();
    for child_session in children {
        let session_id = child_session.session_id.clone();
        let is_worktree_session = target_session_ids.contains(&session_id)
            || super::path_is_within_worktree(&child_session.cwd, worktree_root);
        if is_worktree_session {
            let will_close = child_session.tmux_info.is_none()
                || super::should_gracefully_close_worktree_session(&child_session, current_pane_id);
            if will_close {
                if let Err(error) =
                    close_worktree_session(&child_session, args.force, current_pane_id)
                {
                    return super::super::children::include_closed_children_context(
                        Err(error.context(format!("Failed to close child session `{session_id}`"))),
                        closed_children,
                    );
                }
                closed_target_sessions.insert(session_id.clone());
                closed_children.push(session_id);
            }
            continue;
        }
        let mut child_args = args.clone();
        child_args.target = Some(session_id.clone());
        child_args.child = false;
        child_args.children = None;
        child_args.keep_worktree = false;

        if let Err(error) = close_external_session(child_session, child_args).await {
            return super::super::children::include_closed_children_context(
                Err(error.context(format!("Failed to close child session `{session_id}`"))),
                closed_children,
            );
        }
        closed_children.push(session_id);
    }
    Ok(closed_target_sessions)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};

    use super::super::super::test_support::session;
    use super::super::super::{CloseArgs, CloseChildrenChoice};
    use super::{PlannedChildrenCloseContext, close_planned_children_with};

    #[tokio::test]
    async fn closes_planned_children_through_injected_worktree_and_external_operations() {
        let mut worktree_child = session();
        worktree_child.session_id = "worktree-child".to_string();
        worktree_child.cwd = PathBuf::from("/tmp/test-repo/nested");
        worktree_child.tmux_info = None;

        let mut external_child = session();
        external_child.session_id = "external-child".to_string();
        external_child.cwd = PathBuf::from("/tmp/other-repo");
        external_child.tmux_info = None;

        let children = vec![worktree_child, external_child];
        let target_session_ids = std::collections::HashSet::from(["parent-session".to_string()]);
        let calls = RefCell::new(Vec::new());
        let mut closed_children = Vec::new();
        let args = CloseArgs {
            children: Some(CloseChildrenChoice::Close),
            ..CloseArgs::default()
        };

        let result = close_planned_children_with(
            children,
            PlannedChildrenCloseContext {
                target_session_ids: &target_session_ids,
                worktree_root: Path::new("/tmp/test-repo"),
                current_pane_id: None,
                args: &args,
                closed_children: &mut closed_children,
            },
            |child, _, _| {
                calls
                    .borrow_mut()
                    .push(format!("worktree:{}", child.session_id));
                Ok(())
            },
            |child, child_args| {
                let calls = &calls;
                async move {
                    calls.borrow_mut().push(format!(
                        "external:{}:{}:{}",
                        child.session_id,
                        child_args.target.unwrap_or_default(),
                        child_args.keep_worktree,
                    ));
                    Ok(())
                }
            },
        )
        .await;

        let closed_target_ids = result
            .map(|target_ids| {
                let mut target_ids = target_ids.into_iter().collect::<Vec<_>>();
                target_ids.sort();
                target_ids
            })
            .map_err(|error| error.to_string());

        assert_eq!(
            (closed_target_ids, closed_children, calls.into_inner(),),
            (
                Ok(vec!["worktree-child".to_string()]),
                vec!["worktree-child".to_string(), "external-child".to_string()],
                vec![
                    "worktree:worktree-child".to_string(),
                    "external:external-child:external-child:false".to_string(),
                ],
            ),
        );
    }
}
