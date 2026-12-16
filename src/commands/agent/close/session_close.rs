use std::collections::HashSet;
use std::future::Future;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::children::{
    close_descendants, include_closed_children_context, plan_children_to_close,
    validate_close_sessions,
};
use super::{CloseArgs, Session, TmuxInfo};
use crate::infra::tmux;

pub(super) async fn close_session_value(
    session: &Session,
    args: &CloseArgs,
    child_parent_session_id: Option<&str>,
) -> Result<()> {
    let mut closed_children = Vec::new();
    let result = close_session_value_with_children(
        session,
        args,
        child_parent_session_id,
        &mut closed_children,
    )
    .await;
    include_closed_children_context(result, &closed_children)
}

pub(super) async fn close_session_value_without_child_plan(
    session: &Session,
    args: &CloseArgs,
) -> Result<()> {
    close_session_value_with_policy(
        session,
        args,
        None,
        crate::shared::worktree_delete::UnmergedWorktreePolicy::Confirm,
    )
    .await
}

async fn close_session_value_with_children(
    session: &Session,
    args: &CloseArgs,
    child_parent_session_id: Option<&str>,
    closed_children: &mut Vec<String>,
) -> Result<()> {
    super::child::ensure_target_session(Some(session), child_parent_session_id)?;
    let all_sessions = super::super::store::list_all_sessions()?;
    let descendants =
        plan_children_to_close(session, &all_sessions, args.children, &mut io::stderr())?;
    if !descendants.is_empty() {
        super::validate_close_session(session, args.force, false)?;
        close_descendants(
            session,
            descendants,
            closed_children,
            super::super::store::list_all_sessions,
            |sessions| validate_close_sessions(sessions, args.force, false),
            |child| {
                let mut child_args = args.clone();
                child_args.target = Some(child.session_id.clone());
                child_args.child = false;
                child_args.children = None;
                child_args.keep_worktree = false;
                async move {
                    close_session_value_with_policy(
                        &child,
                        &child_args,
                        None,
                        crate::shared::worktree_delete::UnmergedWorktreePolicy::Confirm,
                    )
                    .await
                }
            },
        )
        .await?;
    }
    close_session_value_with_policy(
        session,
        args,
        child_parent_session_id,
        crate::shared::worktree_delete::UnmergedWorktreePolicy::Confirm,
    )
    .await
}

pub(crate) async fn close_session_value_from_watch_web(
    session: &Session,
    keep_worktree: bool,
    stop_and_close: bool,
    close_children: Option<bool>,
    discard: Option<crate::shared::worktree_delete::discard::ConfirmedDiscards>,
) -> Result<()> {
    let mut closed_children = Vec::new();
    let result = close_session_value_from_watch_web_with_children(
        session,
        keep_worktree,
        stop_and_close,
        close_children,
        discard,
        &mut closed_children,
    )
    .await;
    include_closed_children_context(result, &closed_children)
}

async fn close_session_value_from_watch_web_with_children(
    session: &Session,
    keep_worktree: bool,
    stop_and_close: bool,
    close_children: Option<bool>,
    mut discard: Option<crate::shared::worktree_delete::discard::ConfirmedDiscards>,
    closed_children: &mut Vec<String>,
) -> Result<()> {
    let descendants = super::watch_web_children::plan_watch_web_children_to_close(
        session,
        close_children,
        super::super::store::list_all_sessions,
    )?;
    if let Some(discards) = &discard {
        let mut closing_session_ids = descendants
            .iter()
            .map(|descendant| descendant.session_id.as_str())
            .collect::<HashSet<_>>();
        closing_session_ids.insert(session.session_id.as_str());
        if discards
            .keys()
            .any(|session_id| !closing_session_ids.contains(session_id.as_str()))
        {
            return Err(
                crate::shared::worktree_delete::discard::DiscardMismatchError::new(
                    crate::shared::worktree_delete::discard::DiscardVerificationError::TargetChanged,
                )
                .into(),
            );
        }
    }
    if !descendants.is_empty() {
        super::validate_close_session(session, false, stop_and_close)?;
        close_descendants(
            session,
            descendants,
            closed_children,
            super::super::store::list_all_sessions,
            |sessions| validate_close_sessions(sessions, false, stop_and_close),
            |child| {
                let child_discard =
                    take_confirmed_discard(&mut discard, &child.session_id).map(|discard| {
                        crate::shared::worktree_delete::discard::ConfirmedDiscards::from([(
                            child.session_id.clone(),
                            discard,
                        )])
                    });
                Box::pin(async move {
                    close_session_value_from_watch_web(
                        &child,
                        false,
                        stop_and_close,
                        Some(false),
                        child_discard,
                    )
                    .await
                })
            },
        )
        .await?;
    }
    let discard = take_confirmed_discard(&mut discard, &session.session_id);
    let linked_worktree_root = super::worktree::linked_worktree_root(&session.cwd);
    ensure_confirmed_discard_matches_target(
        discard.as_ref(),
        linked_worktree_root.is_some() && !keep_worktree,
    )?;
    let runtime = super::LiveCloseRuntime;
    let runtime_ref = &runtime;

    let result = close_session_value_from_watch_web_with_dependencies(
        session,
        keep_worktree,
        stop_and_close,
        linked_worktree_root,
        runtime_ref,
        |worktree_root, unmerged_policy| async move {
            let prepare_worktree_root = worktree_root.clone();
            let prepare = async move {
                match discard {
                    Some(confirmed) => {
                        crate::shared::worktree_delete::discard::prepare_discard(
                            &prepare_worktree_root,
                            confirmed,
                        )
                        .await
                    }
                    None => {
                        crate::shared::worktree_delete::prepare(
                            &prepare_worktree_root,
                            false,
                            unmerged_policy,
                        )
                        .await
                    }
                }
            };
            close_session_value_with_worktree(
                SessionWorktreeContext {
                    session,
                    force: false,
                    parent_session_id: None,
                    worktree_root: &worktree_root,
                },
                find_shared_worktree_session_ids,
                prepare,
                |session, force| {
                    super::close_tracked_session_with_runtime_and_stop_under_delivery_lock(
                        session,
                        force,
                        stop_and_close,
                        runtime_ref,
                    )
                },
                || {
                    super::worktree::close_worktree_session_with_stop_under_delivery_lock(
                        session,
                        false,
                        None,
                        stop_and_close,
                    )
                },
                |plan| crate::shared::worktree_delete::execute(plan, false),
                &mut io::stderr(),
            )
            .await
        },
    )
    .await;
    if result.is_ok() {
        closed_children.push(session.session_id.clone());
    }
    result
}

fn take_confirmed_discard(
    discards: &mut Option<crate::shared::worktree_delete::discard::ConfirmedDiscards>,
    session_id: &str,
) -> Option<crate::shared::worktree_delete::discard::ConfirmedDiscard> {
    discards
        .as_mut()
        .and_then(|discards| discards.remove(session_id))
}

fn ensure_confirmed_discard_matches_target(
    discard: Option<&crate::shared::worktree_delete::discard::ConfirmedDiscard>,
    has_linked_worktree: bool,
) -> Result<()> {
    if discard.is_some() && !has_linked_worktree {
        return Err(
            crate::shared::worktree_delete::discard::DiscardMismatchError::new(
                crate::shared::worktree_delete::discard::DiscardVerificationError::TargetChanged,
            )
            .into(),
        );
    }
    Ok(())
}

async fn close_session_value_from_watch_web_with_dependencies<R, Fut>(
    session: &Session,
    keep_worktree: bool,
    stop_and_close: bool,
    linked_worktree_root: Option<PathBuf>,
    runtime: &R,
    close_with_worktree: impl FnOnce(
        PathBuf,
        crate::shared::worktree_delete::UnmergedWorktreePolicy,
    ) -> Fut,
) -> Result<()>
where
    R: super::CloseRuntime,
    Fut: Future<Output = Result<()>>,
{
    let args = CloseArgs {
        target: Some(session.session_id.clone()),
        keep_worktree,
        ..CloseArgs::default()
    };
    close_session_value_with_dependencies(
        session,
        &args,
        None,
        CloseSessionDependencies {
            linked_worktree_root,
            runtime,
            delivery_lock_held: true,
            stop_and_close,
        },
        |worktree_root| {
            close_with_worktree(
                worktree_root,
                crate::shared::worktree_delete::UnmergedWorktreePolicy::Reject,
            )
        },
    )
    .await
}

async fn close_session_value_with_policy(
    session: &Session,
    args: &CloseArgs,
    child_parent_session_id: Option<&str>,
    unmerged_policy: crate::shared::worktree_delete::UnmergedWorktreePolicy,
) -> Result<()> {
    let linked_worktree_root = super::worktree::linked_worktree_root(&session.cwd);
    let runtime = super::LiveCloseRuntime;
    let runtime_ref = &runtime;

    close_session_value_with_dependencies(
        session,
        args,
        child_parent_session_id,
        CloseSessionDependencies {
            linked_worktree_root,
            runtime: &runtime,
            delivery_lock_held: false,
            stop_and_close: false,
        },
        |worktree_root| async move {
            close_session_value_with_worktree(
                SessionWorktreeContext {
                    session,
                    force: args.force,
                    parent_session_id: child_parent_session_id,
                    worktree_root: &worktree_root,
                },
                find_shared_worktree_session_ids,
                crate::shared::worktree_delete::prepare(
                    &worktree_root,
                    args.force,
                    unmerged_policy,
                ),
                |session, force| {
                    super::close_tracked_session_with_runtime_and_stop(
                        session,
                        force,
                        false,
                        runtime_ref,
                    )
                },
                || {
                    let current_pane_id = crate::shared::caller_pane::resolve_caller_pane_id();
                    super::worktree::close_worktree_session_with_stop(
                        session,
                        args.force,
                        current_pane_id.as_deref(),
                        false,
                    )
                },
                |plan| crate::shared::worktree_delete::execute(plan, args.skip_hooks),
                &mut io::stderr(),
            )
            .await
        },
    )
    .await
}

struct CloseSessionDependencies<'a, R> {
    linked_worktree_root: Option<PathBuf>,
    runtime: &'a R,
    delivery_lock_held: bool,
    stop_and_close: bool,
}

async fn close_session_value_with_dependencies<R, Fut>(
    session: &Session,
    args: &CloseArgs,
    child_parent_session_id: Option<&str>,
    dependencies: CloseSessionDependencies<'_, R>,
    close_with_worktree: impl FnOnce(PathBuf) -> Fut,
) -> Result<()>
where
    R: super::CloseRuntime,
    Fut: Future<Output = Result<()>>,
{
    route_session_close(
        args,
        dependencies.linked_worktree_root,
        || {
            close_session_value_without_worktree(
                session,
                args,
                child_parent_session_id,
                |session, force| {
                    if dependencies.delivery_lock_held {
                        super::close_tracked_session_with_runtime_and_stop_under_delivery_lock(
                            session,
                            force,
                            dependencies.stop_and_close,
                            dependencies.runtime,
                        )
                    } else {
                        super::close_tracked_session_with_runtime_and_stop(
                            session,
                            force,
                            dependencies.stop_and_close,
                            dependencies.runtime,
                        )
                    }
                },
            )
        },
        close_with_worktree,
    )
    .await
}

async fn route_session_close<Fut>(
    args: &CloseArgs,
    linked_worktree_root: Option<PathBuf>,
    close_without_worktree: impl FnOnce() -> Result<()>,
    close_with_worktree: impl FnOnce(PathBuf) -> Fut,
) -> Result<()>
where
    Fut: Future<Output = Result<()>>,
{
    let worktree_root = if args.keep_worktree {
        None
    } else {
        linked_worktree_root
    };

    match worktree_root {
        Some(worktree_root) => close_with_worktree(worktree_root).await,
        None => close_without_worktree(),
    }
}

struct SessionWorktreeContext<'a> {
    session: &'a Session,
    force: bool,
    parent_session_id: Option<&'a str>,
    worktree_root: &'a Path,
}

async fn close_session_value_with_worktree<P, F>(
    context: SessionWorktreeContext<'_>,
    find_shared_sessions: impl FnOnce(&SessionWorktreeContext<'_>) -> Result<Vec<String>>,
    prepare_worktree: impl Future<Output = Result<P>>,
    close_shared_session: impl FnOnce(&Session, bool) -> Result<()>,
    close_worktree_session: impl FnOnce() -> Result<()>,
    remove_worktree: impl FnOnce(P) -> F,
    warning_writer: &mut impl Write,
) -> Result<()>
where
    F: Future<Output = Result<()>>,
{
    super::child::ensure_target_session(Some(context.session), context.parent_session_id)?;

    let shared_session_ids = find_shared_sessions(&context)?;
    if !shared_session_ids.is_empty() {
        close_shared_session(context.session, context.force)?;
        if let Err(error) = write_worktree_kept_warning(warning_writer, &shared_session_ids) {
            tracing::warn!(
                event = "agent.close.worktree_kept_warning_failed",
                error = %error,
            );
        }
        return Ok(());
    }

    super::worktree::close_with_worktree_plan(
        prepare_worktree,
        close_worktree_session,
        remove_worktree,
    )
    .await
}

fn find_shared_worktree_session_ids(context: &SessionWorktreeContext<'_>) -> Result<Vec<String>> {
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

fn collect_shared_worktree_session_ids(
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

fn write_worktree_kept_warning(writer: &mut impl Write, session_ids: &[String]) -> io::Result<()> {
    writeln!(
        writer,
        "Keeping worktree because these agent sessions still use it: {}",
        session_ids.join(", ")
    )
}

fn close_session_value_without_worktree(
    session: &Session,
    args: &CloseArgs,
    child_parent_session_id: Option<&str>,
    close_session: impl FnOnce(&Session, bool) -> Result<()>,
) -> Result<()> {
    super::child::ensure_target_session(Some(session), child_parent_session_id)?;
    close_session(session, args.force)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};

    use chrono::Utc;
    use rstest::{fixture, rstest};

    use super::super::test_support::{
        FakeRuntime, kill_pane_call, pane_exists_call, pane_session_call, resolve_pid_call, session,
    };
    use super::*;
    use crate::commands::agent::types::SessionStatus;

    fn linked_session(session_id: &str, cwd: &str, pane_id: Option<&str>) -> Session {
        let mut session = session();
        session.session_id = session_id.to_string();
        session.cwd = PathBuf::from(cwd);
        if let Some(pane_id) = pane_id {
            if let Some(info) = &mut session.tmux_info {
                info.pane_id = pane_id.to_string();
            }
        } else {
            session.tmux_info = None;
        }
        session
    }

    #[test]
    fn confirmed_discards_are_matched_to_their_session_ids() {
        let child_discard = crate::shared::worktree_delete::discard::ConfirmedDiscard {
            path: "/worktrees/child".to_string(),
            branch: Some("feature/child".to_string()),
            changes: Vec::new(),
            commits: vec!["child-commit".to_string()],
        };
        let mut discards = Some(
            crate::shared::worktree_delete::discard::ConfirmedDiscards::from([(
                "child-session".to_string(),
                child_discard.clone(),
            )]),
        );

        let parent_discard = take_confirmed_discard(&mut discards, "parent-session");
        let parent_is_valid_without_a_worktree =
            ensure_confirmed_discard_matches_target(parent_discard.as_ref(), false).is_ok();
        let matched_child_discard = take_confirmed_discard(&mut discards, "child-session");
        let no_discard_entries_remain = discards.is_some_and(|discards| discards.is_empty());

        assert_eq!(
            (
                parent_discard,
                parent_is_valid_without_a_worktree,
                matched_child_discard,
                no_discard_entries_remain,
            ),
            (None, true, Some(child_discard), true),
        );
    }

    #[test]
    fn confirmed_discard_still_requires_a_linked_worktree_for_its_session() {
        let discard = crate::shared::worktree_delete::discard::ConfirmedDiscard {
            path: "/worktrees/child".to_string(),
            branch: Some("feature/child".to_string()),
            changes: Vec::new(),
            commits: Vec::new(),
        };

        assert_eq!(
            (
                ensure_confirmed_discard_matches_target(Some(&discard), false).is_ok(),
                ensure_confirmed_discard_matches_target(Some(&discard), true).is_ok(),
            ),
            (false, true),
        );
    }

    fn context<'a>(
        session: &'a Session,
        force: bool,
        parent_session_id: Option<&'a str>,
    ) -> SessionWorktreeContext<'a> {
        SessionWorktreeContext {
            session,
            force,
            parent_session_id,
            worktree_root: Path::new("/tmp/worktrees/feature"),
        }
    }

    #[fixture]
    fn shared_worktree_sessions() -> (Session, Vec<Session>) {
        let mut target_session =
            linked_session("target", "/tmp/worktrees/feature", Some("%target"));
        target_session.ancestor_session_ids = vec!["parent-session".to_string()];
        let sessions = vec![
            target_session.clone(),
            linked_session(
                "parent-session",
                "/tmp/worktrees/feature/src",
                Some("%parent"),
            ),
            linked_session("live-session", "/tmp/worktrees/feature", Some("%live")),
            linked_session(
                "unknown-session",
                "/tmp/worktrees/feature/src",
                Some("%unknown"),
            ),
            linked_session("untracked-session", "/tmp/worktrees/feature", None),
            linked_session("dead-session", "/tmp/worktrees/feature", Some("%dead")),
            linked_session("outside-session", "/tmp/other-repo", Some("%outside")),
        ];
        (target_session, sessions)
    }

    fn pane_liveness(info: &TmuxInfo) -> Option<bool> {
        match info.pane_id.as_str() {
            "%live" | "%parent" => Some(true),
            "%dead" => Some(false),
            _ => None,
        }
    }

    #[rstest]
    #[case::direct_child(
        vec!["parent-session"],
        Ok(()),
        vec!["close session safely"],
    )]
    #[case::non_child(
        vec!["other-session"],
        Err("Agent session `session-1` is not a direct child of the calling session"),
        vec![],
    )]
    fn validates_a_kept_session_before_closing_it(
        mut session: Session,
        #[case] ancestors: Vec<&str>,
        #[case] expected_result: std::result::Result<(), &str>,
        #[case] expected_calls: Vec<&str>,
    ) {
        session.ancestor_session_ids = ancestors.into_iter().map(str::to_string).collect();
        let args = CloseArgs {
            target: Some(session.session_id.clone()),
            child: true,
            ..CloseArgs::default()
        };
        let calls = RefCell::new(Vec::new());

        let result = close_session_value_without_worktree(
            &session,
            &args,
            Some("parent-session"),
            |_, force| {
                calls.borrow_mut().push(if force {
                    "close session with force"
                } else {
                    "close session safely"
                });
                Ok(())
            },
        );

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner(),
            ),
            (expected_result.map_err(str::to_string), expected_calls,),
        );
    }

    #[tokio::test]
    async fn keep_worktree_closes_session_without_preparing_worktree() {
        let mut session = session();
        session.status = SessionStatus::Paused;
        let args = CloseArgs {
            keep_worktree: true,
            ..CloseArgs::default()
        };
        let calls = RefCell::new(Vec::new());
        let runtime = FakeRuntime {
            pid: None,
            ..FakeRuntime::default()
        };

        let result = close_session_value_with_dependencies(
            &session,
            &args,
            None,
            CloseSessionDependencies {
                linked_worktree_root: Some(PathBuf::from("/tmp/worktrees/feature")),
                runtime: &runtime,
                delivery_lock_held: false,
                stop_and_close: false,
            },
            |_| async {
                calls.borrow_mut().push("prepare or delete worktree");
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner(),
                runtime.calls.into_inner(),
            ),
            (
                Ok(()),
                vec![],
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(session.engine),
                    pane_exists_call(),
                    pane_session_call(),
                    kill_pane_call(),
                ],
            )
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running)]
    #[case::waiting_for_input(SessionStatus::WaitingInput)]
    #[tokio::test]
    async fn keep_worktree_still_rejects_active_sessions(
        mut session: Session,
        #[case] status: SessionStatus,
    ) {
        session.status = status;
        let args = CloseArgs {
            keep_worktree: true,
            ..CloseArgs::default()
        };
        let calls = RefCell::new(Vec::new());
        let runtime = FakeRuntime::default();

        let result = close_session_value_with_dependencies(
            &session,
            &args,
            None,
            CloseSessionDependencies {
                linked_worktree_root: Some(PathBuf::from("/tmp/worktrees/feature")),
                runtime: &runtime,
                delivery_lock_held: false,
                stop_and_close: false,
            },
            |_| async {
                calls.borrow_mut().push("prepare or delete worktree");
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner(),
                runtime.calls.into_inner(),
            ),
            (
                Err(format!(
                    "Agent session `{}` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command",
                    session.session_id,
                )),
                vec![],
                vec![pane_exists_call(), pane_session_call()],
            ),
        );
    }

    #[tokio::test]
    async fn watch_web_stop_and_close_still_rejects_unmerged_worktrees() {
        let session = session();
        let runtime = FakeRuntime::default();
        let policy_rejected = RefCell::new(Vec::new());

        let result = close_session_value_from_watch_web_with_dependencies(
            &session,
            false,
            true,
            Some(PathBuf::from("/tmp/worktrees/feature")),
            &runtime,
            |_, policy| {
                policy_rejected
                    .borrow_mut()
                    .push(policy == crate::shared::worktree_delete::UnmergedWorktreePolicy::Reject);
                async move {
                    if policy == crate::shared::worktree_delete::UnmergedWorktreePolicy::Reject {
                        Err(crate::shared::worktree_delete::UnmergedWorktreeError::new(
                            "feature",
                            "pull request is still open",
                        )
                        .into())
                    } else {
                        Ok(())
                    }
                }
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                policy_rejected.into_inner(),
            ),
            (
                Err("Branch `feature` is not merged (pull request is still open); close the session while keeping its worktree to continue".to_string()),
                vec![true],
            ),
        );
    }

    #[tokio::test]
    async fn watch_web_linked_worktree_close_reuses_the_delivery_lock() {
        let session = session();
        let runtime = FakeRuntime::default();
        let worktree_close_calls = RefCell::new(Vec::new());

        let result = close_session_value_from_watch_web_with_dependencies(
            &session,
            false,
            false,
            Some(PathBuf::from("/tmp/worktrees/feature")),
            &runtime,
            |worktree_root, unmerged_policy| {
                let result =
                    super::super::worktree::close_worktree_session_with_runtime_under_delivery_lock(
                        &session, false, None, false, &runtime,
                    );
                worktree_close_calls.borrow_mut().push((
                    worktree_root,
                    unmerged_policy
                        == crate::shared::worktree_delete::UnmergedWorktreePolicy::Reject,
                ));
                async move { result }
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                worktree_close_calls.into_inner(),
                runtime.delivery_lock_requests.into_inner(),
            ),
            (
                Ok(()),
                vec![(PathBuf::from("/tmp/worktrees/feature"), true)],
                Vec::new(),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn watch_web_closes_a_paneless_session_and_marks_it_ended(mut session: Session) {
        session.tmux_info = None;
        session.status = SessionStatus::Paused;
        session.updated_at = Utc::now();
        let runtime = FakeRuntime::default();
        let worktree_close_called = RefCell::new(false);

        let result = close_session_value_from_watch_web_with_dependencies(
            &session,
            false,
            false,
            None,
            &runtime,
            |_, _| {
                *worktree_close_called.borrow_mut() = true;
                async { Ok(()) }
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.ended_sessions.into_inner(),
                runtime.calls.into_inner(),
                worktree_close_called.into_inner(),
            ),
            (Ok(()), vec![session.session_id], vec![], false),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn watch_web_stop_and_close_rejects_an_active_paneless_session(mut session: Session) {
        session.tmux_info = None;
        session.status = SessionStatus::Running;
        session.updated_at = Utc::now();
        let runtime = FakeRuntime::default();
        let worktree_close_called = RefCell::new(false);

        let result = close_session_value_from_watch_web_with_dependencies(
            &session,
            false,
            true,
            None,
            &runtime,
            |_, _| {
                *worktree_close_called.borrow_mut() = true;
                async { Ok(()) }
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.ended_sessions.into_inner(),
                runtime.calls.into_inner(),
                worktree_close_called.into_inner(),
            ),
            (
                Err("Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command".to_string()),
                vec![],
                vec![],
                false,
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn forced_close_keeps_worktree_for_active_sessions_and_reports_their_ids(
        shared_worktree_sessions: (Session, Vec<Session>),
    ) {
        let (target_session, sessions) = shared_worktree_sessions;
        let calls = RefCell::new(Vec::new());
        let mut warning = Vec::new();

        let result = close_session_value_with_worktree(
            context(&target_session, true, Some("parent-session")),
            |context| {
                calls.borrow_mut().push("find shared sessions");
                collect_shared_worktree_session_ids(
                    context,
                    &sessions,
                    |_| {
                        Err(anyhow::anyhow!(
                            "the registered caller should not be loaded"
                        ))
                    },
                    pane_liveness,
                )
            },
            async {
                calls.borrow_mut().push("prepare worktree");
                Ok::<(), anyhow::Error>(())
            },
            |session, force| {
                calls
                    .borrow_mut()
                    .push(if force && session.session_id == "target" {
                        "close target with force"
                    } else {
                        "close target safely"
                    });
                Ok(())
            },
            || {
                calls.borrow_mut().push("close worktree session");
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree");
                Ok(())
            },
            &mut warning,
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner(),
                String::from_utf8(warning).unwrap(),
            ),
            (
                Ok(()),
                vec!["find shared sessions", "close target with force"],
                "Keeping worktree because these agent sessions still use it: live-session, parent-session, unknown-session, untracked-session\n".to_string(),
            ),
        );
    }

    #[rstest]
    fn collects_only_other_non_stale_sessions_inside_the_worktree(
        shared_worktree_sessions: (Session, Vec<Session>),
    ) {
        let (target_session, sessions) = shared_worktree_sessions;
        let actual = collect_shared_worktree_session_ids(
            &context(&target_session, false, Some("parent-session")),
            &sessions,
            |_| {
                Err(anyhow::anyhow!(
                    "the registered caller should not be loaded"
                ))
            },
            pane_liveness,
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            actual,
            Ok(vec![
                "live-session".to_string(),
                "parent-session".to_string(),
                "unknown-session".to_string(),
                "untracked-session".to_string(),
            ]),
        );
    }

    #[test]
    fn treats_an_unresolved_child_caller_as_using_the_worktree() {
        let mut target_session = linked_session("child", "/tmp/worktrees/feature", Some("%child"));
        target_session.ancestor_session_ids = vec!["parent-session".to_string()];

        let actual = collect_shared_worktree_session_ids(
            &context(&target_session, false, Some("parent-session")),
            &[target_session.clone()],
            |_| Ok(None),
            |_| None,
        )
        .map_err(|error| error.to_string());

        assert_eq!(actual, Ok(vec!["parent-session".to_string()]));
    }

    #[tokio::test]
    async fn removes_worktree_when_only_stale_or_unrelated_sessions_remain() {
        let target_session = linked_session("target", "/tmp/worktrees/feature", Some("%target"));
        let sessions = vec![
            target_session.clone(),
            linked_session("dead-session", "/tmp/worktrees/feature", Some("%dead")),
            linked_session("outside-session", "/tmp/other-repo", Some("%outside")),
        ];
        let calls = RefCell::new(Vec::new());
        let mut warning = Vec::new();

        let result = close_session_value_with_worktree(
            context(&target_session, false, None),
            |context| {
                calls.borrow_mut().push("find shared sessions");
                collect_shared_worktree_session_ids(
                    context,
                    &sessions,
                    |_| Ok(None),
                    |info| Some(info.pane_id != "%dead"),
                )
            },
            async {
                calls.borrow_mut().push("prepare worktree");
                Ok::<(), anyhow::Error>(())
            },
            |_, _| {
                calls.borrow_mut().push("close shared session");
                Ok(())
            },
            || {
                calls.borrow_mut().push("close worktree session");
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree");
                Ok(())
            },
            &mut warning,
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner(),
                String::from_utf8(warning).unwrap(),
            ),
            (
                Ok(()),
                vec![
                    "find shared sessions",
                    "prepare worktree",
                    "close worktree session",
                    "remove worktree",
                ],
                String::new(),
            ),
        );
    }

    #[tokio::test]
    async fn session_id_child_close_rejects_non_children_before_worktree_prepare_even_with_force() {
        let mut target_session = session();
        target_session.ancestor_session_ids = vec!["other-parent".to_string()];
        let context = SessionWorktreeContext {
            session: &target_session,
            force: true,
            parent_session_id: Some("parent-session"),
            worktree_root: Path::new("/tmp/worktrees/feature"),
        };
        let calls = RefCell::new(Vec::new());
        let mut warning = Vec::new();

        let result = close_session_value_with_worktree(
            context,
            |_| {
                calls.borrow_mut().push("find shared sessions");
                Ok(vec![])
            },
            async {
                calls.borrow_mut().push("prepare worktree");
                Ok::<(), anyhow::Error>(())
            },
            |_, _| {
                calls.borrow_mut().push("close shared session");
                Ok(())
            },
            || {
                calls.borrow_mut().push("close worktree session");
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree");
                Ok(())
            },
            &mut warning,
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner(),
            ),
            (
                Err(
                    "Agent session `session-1` is not a direct child of the calling session"
                        .to_string()
                ),
                vec![],
            ),
        );
    }
}
