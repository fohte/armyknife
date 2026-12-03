use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::child;
use super::children::plan_worktree_children_to_close;
use super::{CloseArgs, CloseRuntime, Engine, EnvVars, LiveCloseRuntime, Session, SessionStatus};
use super::{prepare_close_session, worktree_delete};
use crate::infra::git::GitRepo;

pub(super) async fn close_worktree(
    worktree_root: &Path,
    args: &CloseArgs,
    refuse_current_session: bool,
    child_parent_session_id: Option<&str>,
) -> Result<()> {
    if refuse_current_session {
        ensure_caller_outside_worktree(worktree_root)?;
    }
    let sessions = super::super::store::list_sessions()?;
    let matching_sessions = select_worktree_sessions(&sessions, worktree_root);
    child::ensure_target_sessions(&matching_sessions, child_parent_session_id)?;
    let target_sessions = matching_sessions
        .iter()
        .map(|session| (*session).clone())
        .collect::<Vec<_>>();
    plan_worktree_children_to_close(
        &target_sessions,
        &super::super::store::list_all_sessions()?,
        args.children,
        &mut io::stderr(),
    )?;
    let caller_pane_id = if !matching_sessions.is_empty() {
        crate::shared::caller_pane::resolve_caller_pane_id()
    } else {
        None
    };
    let caller_session_id = if refuse_current_session {
        EnvVars::load().own_session_id()
    } else {
        None
    };
    let context = WorktreeCloseContext {
        args,
        sessions: &matching_sessions,
        worktree_root,
        child_parent_session_id,
        caller_session_id: caller_session_id.as_deref(),
        caller_pane_id: caller_pane_id.as_deref(),
    };
    let skip_hooks = args.skip_hooks;
    let child_args = args.clone();
    let child_close_pane_id = caller_pane_id.clone();
    let child_worktree_root = worktree_root.to_path_buf();
    let child_args_after_close = child_args.clone();
    let child_close_pane_id_after_close = child_close_pane_id.clone();
    let child_worktree_root_after_close = child_worktree_root.clone();
    close_worktree_with_children(
        context,
        refuse_current_session,
        WorktreeCloseOperations {
            close_children: move |latest_target_sessions| {
                close_worktree_child_sessions(
                    latest_target_sessions,
                    child_worktree_root.clone(),
                    child_close_pane_id.clone(),
                    child_args.clone(),
                )
            },
            close_remaining_children: move |latest_target_sessions| async move {
                close_worktree_child_sessions(
                    latest_target_sessions,
                    child_worktree_root_after_close,
                    child_close_pane_id_after_close,
                    child_args_after_close,
                )
                .await
                .map(|_| ())
            },
            prepare: worktree_delete::prepare(
                worktree_root,
                args.force,
                crate::shared::worktree_delete::UnmergedWorktreePolicy::Confirm,
            ),
            validate_session: |session, force, current_pane_id| {
                validate_worktree_session(session, force, current_pane_id, &LiveCloseRuntime)
            },
            load_session: super::super::store::load_session,
            close_session: |session, force, current_pane_id| {
                close_validated_worktree_session_with_runtime(
                    session,
                    force,
                    current_pane_id,
                    &LiveCloseRuntime,
                )
            },
            remove_worktree: |plan| async move { worktree_delete::execute(plan, skip_hooks).await },
        },
    )
    .await
}

pub(crate) async fn close_worktree_path(worktree_path: &Path) -> Result<()> {
    let args = CloseArgs {
        children: Some(super::CloseChildrenChoice::Keep),
        ..CloseArgs::default()
    };
    close_worktree(worktree_path, &args, true, None).await
}

/// Session records keep the launch cwd, so they miss a caller that entered
/// the worktree later (e.g. Claude Code's EnterWorktree). Check live process
/// cwds instead: worktree cleanup kills each tmux pane and process group with
/// a member inside the worktree.
fn ensure_caller_outside_worktree(worktree_root: &Path) -> Result<()> {
    let window_pane_pids = match crate::shared::caller_pane::resolve_caller_pane_id() {
        Some(pane_id) => crate::infra::tmux::get_window_pane_pids(&pane_id).ok(),
        None => Some(Vec::new()),
    };
    check_caller_pids_in_worktree(
        window_pane_pids.and_then(|roots| {
            crate::infra::process::find_caller_pids_in_path(worktree_root, &roots)
        }),
    )
}

fn check_caller_pids_in_worktree(caller_pids: Option<Vec<u32>>) -> Result<()> {
    match caller_pids {
        Some(pids) if pids.is_empty() => Ok(()),
        Some(pids) => bail!(
            "Processes of the caller run inside the target worktree (PIDs: {}); skipping close",
            pids.iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        None => bail!(
            "Could not check whether processes of the caller run inside the target worktree; skipping close"
        ),
    }
}

struct WorktreeCloseContext<'a> {
    args: &'a CloseArgs,
    sessions: &'a [&'a Session],
    worktree_root: &'a Path,
    child_parent_session_id: Option<&'a str>,
    caller_session_id: Option<&'a str>,
    caller_pane_id: Option<&'a str>,
}

struct WorktreeCloseOperations<
    Prepare,
    CloseChildren,
    CloseRemainingChildren,
    Validate,
    Load,
    Close,
    Remove,
> {
    close_children: CloseChildren,
    close_remaining_children: CloseRemainingChildren,
    prepare: Prepare,
    validate_session: Validate,
    load_session: Load,
    close_session: Close,
    remove_worktree: Remove,
}

#[cfg(test)]
async fn close_worktree_with<P, F>(
    context: WorktreeCloseContext<'_>,
    refuse_current_session: bool,
    prepare: impl Future<Output = Result<P>>,
    validate_session: impl FnMut(&Session, bool, Option<&str>) -> Result<()>,
    load_session: impl FnMut(&str) -> Result<Option<Session>>,
    close_session: impl FnMut(&Session, bool, Option<&str>) -> Result<()>,
    remove_worktree: impl FnOnce(P) -> F,
) -> Result<()>
where
    F: Future<Output = Result<()>>,
{
    close_worktree_with_children(
        context,
        refuse_current_session,
        WorktreeCloseOperations {
            close_children: |_| {
                std::future::ready(Ok::<_, anyhow::Error>(std::collections::HashSet::new()))
            },
            close_remaining_children: |_| std::future::ready(Ok::<_, anyhow::Error>(())),
            prepare,
            validate_session,
            load_session,
            close_session,
            remove_worktree,
        },
    )
    .await
}

async fn close_worktree_with_children<Plan, Prepare, F, C, Cfut, R, Rfut, V, L, S, D>(
    context: WorktreeCloseContext<'_>,
    refuse_current_session: bool,
    operations: WorktreeCloseOperations<Prepare, C, R, V, L, S, D>,
) -> Result<()>
where
    Prepare: Future<Output = Result<Plan>>,
    F: Future<Output = Result<()>>,
    C: FnOnce(Vec<Session>) -> Cfut,
    Cfut: Future<Output = Result<std::collections::HashSet<String>>>,
    R: FnOnce(Vec<Session>) -> Rfut,
    Rfut: Future<Output = Result<()>>,
    V: FnMut(&Session, bool, Option<&str>) -> Result<()>,
    L: FnMut(&str) -> Result<Option<Session>>,
    S: FnMut(&Session, bool, Option<&str>) -> Result<()>,
    D: FnOnce(Plan) -> F,
{
    let WorktreeCloseOperations {
        close_children,
        close_remaining_children,
        prepare,
        mut validate_session,
        mut load_session,
        mut close_session,
        remove_worktree,
    } = operations;
    validate_worktree_sessions(
        context.sessions,
        &context,
        refuse_current_session,
        &mut validate_session,
    )?;
    let plan = prepare.await?;
    let mut refreshed_sessions = Vec::with_capacity(context.sessions.len());
    for session in context.sessions {
        let latest_session = load_session(&session.session_id)?.with_context(|| {
            format!(
                "Could not reload agent session `{}` after worktree confirmation",
                session.session_id
            )
        })?;
        if path_is_within_worktree(&latest_session.cwd, context.worktree_root) {
            refreshed_sessions.push(latest_session);
        }
    }
    let refreshed_session_refs = refreshed_sessions.iter().collect::<Vec<&Session>>();
    validate_worktree_sessions(
        &refreshed_session_refs,
        &context,
        refuse_current_session,
        &mut validate_session,
    )?;
    let closed_target_sessions = close_children(refreshed_sessions.clone()).await?;
    let remaining_sessions = refreshed_sessions
        .iter()
        .filter(|session| !closed_target_sessions.contains(&session.session_id))
        .cloned()
        .collect::<Vec<_>>();
    close_worktree_sessions(
        &remaining_sessions,
        context.args.force,
        context.caller_pane_id,
        &mut close_session,
    )?;
    close_remaining_children(refreshed_sessions).await?;
    remove_worktree(plan).await
}

async fn close_worktree_child_sessions(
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
        let all_sessions = super::super::store::list_all_sessions()?;
        let planned_children = match plan_worktree_children_to_close(
            &target_sessions,
            &all_sessions,
            args.children,
            &mut io::sink(),
        ) {
            Ok(children) => children,
            Err(error)
                if error
                    .downcast_ref::<super::CloseChildrenChoiceRequired>()
                    .is_some() =>
            {
                plan_worktree_children_to_close(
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
                validate_worktree_session(session, force, pane_id, &LiveCloseRuntime)?;
                close_validated_worktree_session_with_runtime(
                    session,
                    force,
                    pane_id,
                    &LiveCloseRuntime,
                )
            },
            |session, child_args| async move {
                super::session_close::close_session_value_without_child_plan(&session, &child_args)
                    .await
            },
        )
        .await?;
        closed_target_sessions.extend(closed_in_batch);

        if args.children != Some(super::CloseChildrenChoice::Close) {
            return Ok(closed_target_sessions);
        }
    }
}

struct PlannedChildrenCloseContext<'a> {
    target_session_ids: &'a std::collections::HashSet<String>,
    worktree_root: &'a Path,
    current_pane_id: Option<&'a str>,
    args: &'a CloseArgs,
    closed_children: &'a mut Vec<String>,
}

async fn close_planned_children_with<W, E, Efut>(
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
            || path_is_within_worktree(&child_session.cwd, worktree_root);
        if is_worktree_session {
            let will_close = child_session.tmux_info.is_none()
                || should_gracefully_close_worktree_session(&child_session, current_pane_id);
            if will_close {
                if let Err(error) =
                    close_worktree_session(&child_session, args.force, current_pane_id)
                {
                    return super::children::include_closed_children_context(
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
            return super::children::include_closed_children_context(
                Err(error.context(format!("Failed to close child session `{session_id}`"))),
                closed_children,
            );
        }
        closed_children.push(session_id);
    }
    Ok(closed_target_sessions)
}

fn validate_worktree_sessions(
    sessions: &[&Session],
    context: &WorktreeCloseContext<'_>,
    refuse_current_session: bool,
    validate_session: &mut impl FnMut(&Session, bool, Option<&str>) -> Result<()>,
) -> Result<()> {
    child::ensure_target_sessions(sessions, context.child_parent_session_id)?;
    if refuse_current_session {
        ensure_not_closing_current_session(
            sessions,
            context.caller_session_id,
            context.caller_pane_id,
        )?;
    }
    for session in sessions {
        if should_validate_worktree_session(session, context.args.force, context.caller_pane_id) {
            validate_session(session, context.args.force, context.caller_pane_id)?;
        }
    }
    Ok(())
}

fn close_worktree_sessions(
    sessions: &[Session],
    force: bool,
    current_pane_id: Option<&str>,
    close_session: &mut impl FnMut(&Session, bool, Option<&str>) -> Result<()>,
) -> Result<()> {
    let mut closed_session_ids = Vec::new();
    for session in sessions {
        // Validation may confirm a pane-less Codex session as orphaned and safe to end.
        if !should_gracefully_close_worktree_session(session, current_pane_id)
            && !should_end_paneless_codex_session_after_validation(session, force)
        {
            continue;
        }
        if let Err(error) = close_session(session, force, current_pane_id) {
            if closed_session_ids.is_empty() {
                return Err(error);
            }
            return Err(error).with_context(|| {
                format!(
                    "Failed to close agent session `{}`; already closed sessions: {}",
                    session.session_id,
                    closed_session_ids.join(", ")
                )
            });
        }
        closed_session_ids.push(session.session_id.clone());
    }
    Ok(())
}

fn close_validated_worktree_session_with_runtime<R: CloseRuntime>(
    session: &Session,
    force: bool,
    current_pane_id: Option<&str>,
    runtime: &R,
) -> Result<()> {
    if should_end_paneless_codex_session_after_validation(session, force) {
        super::mark_validated_orphaned_codex_session_ended(session, runtime)
    } else {
        close_worktree_session_with_runtime(session, force, current_pane_id, false, runtime)
    }
}

fn should_end_paneless_codex_session_after_validation(session: &Session, force: bool) -> bool {
    !force
        && session.engine == Engine::Codex
        && session.status == SessionStatus::Running
        && session.tmux_info.is_none()
}

fn ensure_not_closing_current_session(
    sessions: &[&Session],
    caller_session_id: Option<&str>,
    current_pane_id: Option<&str>,
) -> Result<()> {
    if sessions.iter().any(|session| {
        caller_session_id == Some(session.session_id.as_str())
            || is_caller_pane_session(session, current_pane_id)
    }) {
        bail!("The target worktree contains the caller's current session; skipping close");
    }
    Ok(())
}

pub(super) async fn close_with_worktree_plan<P, F>(
    prepare: impl Future<Output = Result<P>>,
    close_session: impl FnOnce() -> Result<()>,
    remove_worktree: impl FnOnce(P) -> F,
) -> Result<()>
where
    F: Future<Output = Result<()>>,
{
    let plan = prepare.await?;
    close_session()?;
    remove_worktree(plan).await
}

pub(super) fn close_worktree_session_with_stop(
    session: &Session,
    force: bool,
    current_pane_id: Option<&str>,
    stop_and_close: bool,
) -> Result<()> {
    close_worktree_session_with_runtime(
        session,
        force,
        current_pane_id,
        stop_and_close,
        &LiveCloseRuntime,
    )
}

pub(super) fn close_worktree_session_with_stop_under_delivery_lock(
    session: &Session,
    force: bool,
    current_pane_id: Option<&str>,
    stop_and_close: bool,
) -> Result<()> {
    close_worktree_session_with_runtime_under_delivery_lock(
        session,
        force,
        current_pane_id,
        stop_and_close,
        &LiveCloseRuntime,
    )
}

fn close_worktree_session_with_runtime<R: CloseRuntime>(
    session: &Session,
    force: bool,
    current_pane_id: Option<&str>,
    stop_and_close: bool,
    runtime: &R,
) -> Result<()> {
    if session.tmux_info.is_some()
        && !should_gracefully_close_worktree_session(session, current_pane_id)
    {
        return Ok(());
    }
    if stop_and_close {
        super::close_tracked_session_with_runtime_and_stop(session, force, true, runtime)
    } else {
        super::close_tracked_session_with_runtime(session, force, runtime)
    }
}

pub(super) fn close_worktree_session_with_runtime_under_delivery_lock<R: CloseRuntime>(
    session: &Session,
    force: bool,
    current_pane_id: Option<&str>,
    stop_and_close: bool,
    runtime: &R,
) -> Result<()> {
    if session.tmux_info.is_some()
        && !should_gracefully_close_worktree_session(session, current_pane_id)
    {
        return Ok(());
    }
    super::close_tracked_session_with_runtime_and_stop_under_delivery_lock(
        session,
        force,
        stop_and_close,
        runtime,
    )
}

fn validate_worktree_session<R: CloseRuntime>(
    session: &Session,
    force: bool,
    current_pane_id: Option<&str>,
    runtime: &R,
) -> Result<()> {
    if needs_validation_without_tmux_info(session, force) {
        let mut session = session.clone();
        super::super::session_status::include_pending_status(&mut session);
        return prepare_close_session(&session, force, false, runtime).map(|_| ());
    }
    if !should_gracefully_close_worktree_session(session, current_pane_id) {
        return Ok(());
    }
    let mut session = session.clone();
    super::super::session_status::include_pending_status(&mut session);
    prepare_close_session(&session, force, false, runtime).map(|_| ())
}

fn should_validate_worktree_session(
    session: &Session,
    force: bool,
    current_pane_id: Option<&str>,
) -> bool {
    should_gracefully_close_worktree_session(session, current_pane_id)
        || needs_validation_without_tmux_info(session, force)
}

fn needs_validation_without_tmux_info(session: &Session, force: bool) -> bool {
    session.tmux_info.is_none() && !force && session.status != SessionStatus::Paused
}

fn should_gracefully_close_worktree_session(
    session: &Session,
    current_pane_id: Option<&str>,
) -> bool {
    session.tmux_info.is_some() && !is_caller_pane_session(session, current_pane_id)
}

fn is_caller_pane_session(session: &Session, current_pane_id: Option<&str>) -> bool {
    session
        .tmux_info
        .as_ref()
        .is_some_and(|info| current_pane_id == Some(info.pane_id.as_str()))
}

pub(super) fn linked_worktree_root(path: &Path) -> Option<PathBuf> {
    let repo = GitRepo::open_at(path).ok()?;
    repo.is_worktree().then(|| repo.workdir().to_path_buf())
}

pub(super) fn path_is_within_worktree(path: &Path, worktree_root: &Path) -> bool {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let worktree_root = worktree_root
        .canonicalize()
        .unwrap_or_else(|_| worktree_root.to_path_buf());
    path.starts_with(worktree_root)
}

fn select_worktree_sessions<'a>(sessions: &'a [Session], worktree_root: &Path) -> Vec<&'a Session> {
    sessions
        .iter()
        .filter(|session| path_is_within_worktree(&session.cwd, worktree_root))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::time::Duration;

    use indoc::indoc;
    use rstest::rstest;

    use super::super::safety::validate_session_without_tmux_info;
    use super::super::test_support::{
        FakeRuntime, draft_call, graceful_quit_call, kill_pane_call, orphaned_codex_session,
        pane_exists_call, pane_session_call, resolve_pid_call, session,
    };
    use super::*;

    fn load_candidate_session(sessions: &[&Session], session_id: &str) -> Result<Option<Session>> {
        Ok(sessions
            .iter()
            .find(|session| session.session_id == session_id)
            .map(|session| (**session).clone()))
    }

    #[rstest]
    #[case::root(vec!["/tmp/worktrees/feature"], vec!["session-0"])]
    #[case::nested(vec!["/tmp/worktrees/feature/src"], vec!["session-0"])]
    #[case::sibling(vec!["/tmp/worktrees/feature-extra"], vec![])]
    #[case::multiple(
        vec!["/tmp/worktrees/feature", "/tmp/worktrees/feature/src"],
        vec!["session-0", "session-1"]
    )]
    fn selects_all_sessions_for_the_target_worktree(
        #[case] session_cwds: Vec<&str>,
        #[case] expected: Vec<&str>,
    ) {
        let sessions = session_cwds
            .into_iter()
            .enumerate()
            .map(|(index, cwd)| {
                let mut session = session();
                session.session_id = format!("session-{index}");
                session.cwd = PathBuf::from(cwd);
                session
            })
            .collect::<Vec<_>>();
        let actual = select_worktree_sessions(&sessions, Path::new("/tmp/worktrees/feature"))
            .into_iter()
            .map(|session| session.session_id.as_str())
            .collect::<Vec<_>>();

        assert_eq!(actual, expected);
    }

    #[rstest]
    #[case::same_pane(Some("%42"), true, false)]
    #[case::other_pane(Some("%99"), true, true)]
    #[case::no_current_pane(None, true, true)]
    #[case::missing_tmux_info(Some("%42"), false, false)]
    fn skips_graceful_close_for_the_current_or_untracked_pane(
        mut session: Session,
        #[case] current_pane_id: Option<&str>,
        #[case] has_tmux_info: bool,
        #[case] expected: bool,
    ) {
        if !has_tmux_info {
            session.tmux_info = None;
        }
        assert_eq!(
            should_gracefully_close_worktree_session(&session, current_pane_id),
            expected
        );
    }

    #[test]
    fn confirmed_stop_and_close_shuts_down_an_active_worktree_session() {
        let mut session = session();
        session.status = SessionStatus::Running;
        let runtime = FakeRuntime::default();

        let result = close_worktree_session_with_runtime(&session, false, None, true, &runtime);

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.calls.into_inner(),
                runtime.ended_sessions.into_inner(),
            ),
            (
                Ok(()),
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(session.engine),
                    draft_call(session.engine),
                    graceful_quit_call(42),
                    pane_exists_call(),
                    pane_session_call(),
                    kill_pane_call(),
                ],
                vec![session.session_id],
            ),
        );
    }

    #[test]
    fn watch_web_worktree_close_reuses_the_delivery_lock() {
        let session = session();
        let runtime = FakeRuntime::default();

        let result = close_worktree_session_with_runtime_under_delivery_lock(
            &session, false, None, false, &runtime,
        );

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.delivery_lock_requests.into_inner(),
            ),
            (Ok(()), Vec::new()),
        );
    }

    #[test]
    fn session_id_close_ends_a_worktree_session_without_a_tmux_pane() {
        let mut session = session();
        session.tmux_info = None;
        session.status = SessionStatus::Paused;
        let runtime = FakeRuntime::default();

        let result = close_worktree_session_with_runtime(&session, false, None, false, &runtime);

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.ended_sessions.into_inner(),
                runtime.calls.into_inner(),
            ),
            (Ok(()), vec![session.session_id], vec![]),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn closes_an_orphaned_codex_worktree_session_without_force(
        orphaned_codex_session: Session,
    ) {
        let runtime = FakeRuntime {
            orphaned_codex_session: Ok(true),
            ..FakeRuntime::default()
        };
        let sessions = [&orphaned_codex_session];
        let args = CloseArgs::default();
        let context = WorktreeCloseContext {
            args: &args,
            sessions: &sessions,
            worktree_root: &orphaned_codex_session.cwd,
            child_parent_session_id: None,
            caller_session_id: None,
            caller_pane_id: None,
        };
        let result = close_worktree_with(
            context,
            false,
            async { Ok::<(), anyhow::Error>(()) },
            |session, force, current_pane_id| {
                validate_worktree_session(session, force, current_pane_id, &runtime)
            },
            |_| Ok(Some(orphaned_codex_session.clone())),
            |session, force, current_pane_id| {
                close_validated_worktree_session_with_runtime(
                    session,
                    force,
                    current_pane_id,
                    &runtime,
                )
            },
            |_| async { Ok(()) },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.ended_sessions.into_inner(),
                runtime.recheck_pending_work.into_inner(),
                runtime.calls.into_inner(),
            ),
            (
                Ok(()),
                vec!["session-1".to_string()],
                vec![true],
                vec![
                    super::super::test_support::Call::PendingBgRun("session-1".to_string()),
                    super::super::test_support::Call::OrphanedCodexSession("session-1".to_string()),
                    super::super::test_support::Call::PendingBgRun("session-1".to_string()),
                    super::super::test_support::Call::OrphanedCodexSession("session-1".to_string()),
                ],
            ),
        );
    }

    #[rstest]
    #[case::tracked_elsewhere(true, false, SessionStatus::Stopped, Some("%99"), true)]
    #[case::tracked_caller_pane(true, false, SessionStatus::Stopped, Some("%42"), false)]
    #[case::tracked_with_force(true, true, SessionStatus::Stopped, None, true)]
    #[case::no_tmux_info_active(false, false, SessionStatus::Stopped, None, true)]
    #[case::no_tmux_info_paused(false, false, SessionStatus::Paused, None, false)]
    #[case::no_tmux_info_with_force(false, true, SessionStatus::Running, None, false)]
    fn selects_worktree_sessions_for_safety_validation(
        mut session: Session,
        #[case] has_tmux_info: bool,
        #[case] force: bool,
        #[case] status: SessionStatus,
        #[case] current_pane_id: Option<&str>,
        #[case] expected: bool,
    ) {
        session.status = status;
        if !has_tmux_info {
            session.tmux_info = None;
        }

        assert_eq!(
            should_validate_worktree_session(&session, force, current_pane_id),
            expected,
        );
    }

    #[rstest]
    #[case::running(
        SessionStatus::Running,
        false,
        false,
        false,
        Some(
            "Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command"
        )
    )]
    #[case::waiting_for_input(
        SessionStatus::WaitingInput,
        false,
        false,
        false,
        Some(
            "Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command"
        )
    )]
    #[case::pending_background_task(
        SessionStatus::Stopped,
        true,
        false,
        false,
        Some(
            indoc! {"
                Agent session `session-1` has pending background or agent tasks:
                  Background task ID: `task-1`
                Finish the pending work, then retry this command.
            "}.trim_end()
        )
    )]
    #[case::pending_agent_task(
        SessionStatus::Stopped,
        false,
        true,
        false,
        Some(
            indoc! {"
                Agent session `session-1` has pending background or agent tasks:
                  Agent task ID: `agent-task-1`
                Finish the pending work, then retry this command.
            "}.trim_end()
        )
    )]
    #[case::recent_activity(
        SessionStatus::Ended,
        false,
        false,
        true,
        Some(
            "Could not check for an unsent draft in agent session `session-1`; recent activity prevents closing it, pass --force to close it"
        )
    )]
    #[case::stale_activity(SessionStatus::Stopped, false, false, false, None)]
    fn validates_worktree_session_without_tmux_info(
        mut session: Session,
        #[case] status: SessionStatus,
        #[case] pending_bg_task: bool,
        #[case] pending_agent_task: bool,
        #[case] recent_activity: bool,
        #[case] expected_error: Option<&str>,
    ) {
        session.status = status;
        session.tmux_info = None;
        session.updated_at = if recent_activity {
            chrono::Utc::now()
        } else {
            chrono::Utc::now() - chrono::TimeDelta::hours(1)
        };
        if pending_bg_task {
            session.pending_bg_task_ids.insert("task-1".to_string());
        }
        if pending_agent_task {
            session
                .pending_agent_task_ids
                .insert("agent-task-1".to_string());
        }

        let actual = validate_session_without_tmux_info(&session, Duration::from_secs(30 * 60))
            .map(|_| ())
            .map_err(|error| error.to_string());
        let expected = expected_error.map_or_else(|| Ok(()), |error| Err(error.to_string()));

        assert_eq!(actual, expected);
    }

    #[rstest]
    #[case::same_pane(None, Some("%42"), false, Err("The target worktree contains the caller's current session; skipping close".to_string()))]
    #[case::same_session_id_without_pane(Some("session-1"), None, true, Err("The target worktree contains the caller's current session; skipping close".to_string()))]
    #[case::different_session_and_pane(Some("session-2"), Some("%99"), false, Ok(()))]
    #[case::no_caller_context(None, None, false, Ok(()))]
    #[case::untracked_session(None, None, true, Ok(()))]
    fn refuses_to_close_the_callers_current_session(
        mut session: Session,
        #[case] caller_session_id: Option<&str>,
        #[case] current_pane_id: Option<&str>,
        #[case] without_tmux_info: bool,
        #[case] expected: std::result::Result<(), String>,
    ) {
        if without_tmux_info {
            session.tmux_info = None;
        }
        assert_eq!(
            ensure_not_closing_current_session(&[&session], caller_session_id, current_pane_id,)
                .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    #[case::caller_outside(Some(vec![]), Ok(()))]
    #[case::caller_inside(
        Some(vec![30, 51]),
        Err("Processes of the caller run inside the target worktree (PIDs: 30, 51); skipping close".to_string())
    )]
    #[case::process_table_unavailable(
        None,
        Err("Could not check whether processes of the caller run inside the target worktree; skipping close".to_string())
    )]
    fn refuses_to_close_a_worktree_the_callers_processes_run_in(
        #[case] caller_pids: Option<Vec<u32>>,
        #[case] expected: std::result::Result<(), String>,
    ) {
        assert_eq!(
            check_caller_pids_in_worktree(caller_pids).map_err(|error| error.to_string()),
            expected,
        );
    }

    #[tokio::test]
    async fn pr_merge_path_refuses_the_callers_later_session_before_prepare() {
        let first_session = session();
        let mut caller_session = session();
        caller_session.session_id = "session-2".to_string();
        let sessions = [&first_session, &caller_session];
        let args = CloseArgs::default();
        let calls = RefCell::new(Vec::new());
        let context = WorktreeCloseContext {
            args: &args,
            sessions: &sessions,
            worktree_root: Path::new("/tmp/test-repo"),
            child_parent_session_id: None,
            caller_session_id: Some("session-2"),
            caller_pane_id: None,
        };
        let result = close_worktree_with(
            context,
            true,
            async {
                calls.borrow_mut().push("prepare");
                Ok::<(), anyhow::Error>(())
            },
            |_, _, _| {
                calls.borrow_mut().push("validate session");
                Ok(())
            },
            |_| Ok(None),
            |_, _, _| {
                calls.borrow_mut().push("close session");
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree");
                Ok(())
            },
        )
        .await;
        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner(),
            ),
            (
                Err(
                    "The target worktree contains the caller's current session; skipping close"
                        .to_string()
                ),
                vec![],
            ),
        );
    }

    #[tokio::test]
    async fn child_close_rejects_any_non_child_before_prepare_even_with_force() {
        let mut target_session = session();
        target_session.ancestor_session_ids = vec!["other-parent".to_string()];
        let mut child_session = session();
        child_session.session_id = "child-session".to_string();
        child_session.ancestor_session_ids = vec!["parent-session".to_string()];
        let sessions = [&child_session, &target_session];
        let args = CloseArgs {
            target: Some("session-1".to_string()),
            child: true,
            force: true,
            skip_hooks: false,
            keep_worktree: false,
            children: None,
        };
        let calls = RefCell::new(Vec::new());
        let context = WorktreeCloseContext {
            args: &args,
            sessions: &sessions,
            worktree_root: Path::new("/tmp/test-repo"),
            child_parent_session_id: Some("parent-session"),
            caller_session_id: None,
            caller_pane_id: None,
        };

        let result = close_worktree_with(
            context,
            false,
            async {
                calls.borrow_mut().push("prepare".to_string());
                Ok::<(), anyhow::Error>(())
            },
            |_, _, _| {
                calls.borrow_mut().push("validate session".to_string());
                Ok(())
            },
            |_| Ok(None),
            |_, _, _| {
                calls.borrow_mut().push("close session".to_string());
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree".to_string());
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner()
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

    #[tokio::test]
    async fn child_worktree_close_without_a_tracked_session_refuses_before_prepare() {
        let args = CloseArgs {
            target: Some("target-worktree".to_string()),
            child: true,
            force: false,
            skip_hooks: false,
            keep_worktree: false,
            children: None,
        };
        let calls = RefCell::new(Vec::new());
        let context = WorktreeCloseContext {
            args: &args,
            sessions: &[],
            worktree_root: Path::new("/tmp/test-repo"),
            child_parent_session_id: Some("parent-session"),
            caller_session_id: None,
            caller_pane_id: None,
        };

        let result = close_worktree_with(
            context,
            false,
            async {
                calls.borrow_mut().push("prepare");
                Ok::<(), anyhow::Error>(())
            },
            |_, _, _| {
                calls.borrow_mut().push("validate session");
                Ok(())
            },
            |_| Ok(None),
            |_, _, _| {
                calls.borrow_mut().push("close session");
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree");
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner()
            ),
            (
                Err(
                    "The target worktree has no tracked agent session; cannot verify --child"
                        .to_string()
                ),
                vec![],
            ),
        );
    }

    #[tokio::test]
    async fn does_not_close_a_target_session_twice_after_child_selection() {
        let first_session = session();
        let mut second_session = session();
        second_session.session_id = "session-2".to_string();
        let sessions = [first_session, second_session];
        let session_refs = sessions.iter().collect::<Vec<_>>();
        let args = CloseArgs::default();
        let calls = RefCell::new(Vec::new());
        let context = WorktreeCloseContext {
            args: &args,
            sessions: &session_refs,
            worktree_root: Path::new("/tmp/test-repo"),
            child_parent_session_id: None,
            caller_session_id: None,
            caller_pane_id: None,
        };

        let result = close_worktree_with_children(
            context,
            false,
            |latest_sessions| {
                let calls = &calls;
                async move {
                    calls.borrow_mut().push(format!(
                        "close selected descendants: {}",
                        latest_sessions
                            .iter()
                            .map(|session| session.session_id.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                    ));
                    Ok(std::collections::HashSet::from(["session-2".to_string()]))
                }
            },
            |_| {
                let calls = &calls;
                async move {
                    calls
                        .borrow_mut()
                        .push("close remaining descendants".to_string());
                    Ok(())
                }
            },
            async {
                calls.borrow_mut().push("prepare".to_string());
                Ok::<(), anyhow::Error>(())
            },
            |session, _, _| {
                calls
                    .borrow_mut()
                    .push(format!("validate {}", session.session_id));
                Ok(())
            },
            |session_id| {
                calls.borrow_mut().push(format!("load {session_id}"));
                load_candidate_session(&session_refs, session_id)
            },
            |session, _, _| {
                calls
                    .borrow_mut()
                    .push(format!("close {}", session.session_id));
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree".to_string());
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner(),
            ),
            (
                Ok(()),
                vec![
                    "validate session-1".to_string(),
                    "validate session-2".to_string(),
                    "prepare".to_string(),
                    "load session-1".to_string(),
                    "load session-2".to_string(),
                    "validate session-1".to_string(),
                    "validate session-2".to_string(),
                    "close selected descendants: session-1, session-2".to_string(),
                    "close session-1".to_string(),
                    "close remaining descendants".to_string(),
                    "remove worktree".to_string(),
                ],
            ),
        );
    }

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
            children: Some(super::super::CloseChildrenChoice::Close),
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

    #[tokio::test]
    async fn child_close_allows_a_direct_child_with_force() {
        let mut target_session = session();
        target_session.ancestor_session_ids = vec!["parent-session".to_string()];
        let sessions = [&target_session];
        let args = CloseArgs {
            target: Some("session-1".to_string()),
            child: true,
            force: true,
            skip_hooks: false,
            keep_worktree: false,
            children: None,
        };
        let calls = RefCell::new(Vec::new());
        let context = WorktreeCloseContext {
            args: &args,
            sessions: &sessions,
            worktree_root: Path::new("/tmp/test-repo"),
            child_parent_session_id: Some("parent-session"),
            caller_session_id: None,
            caller_pane_id: None,
        };

        let result = close_worktree_with(
            context,
            false,
            async {
                calls.borrow_mut().push("prepare");
                Ok::<(), anyhow::Error>(())
            },
            |_, _, _| {
                calls.borrow_mut().push("validate session");
                Ok(())
            },
            |session_id| {
                calls.borrow_mut().push("load session-1");
                load_candidate_session(&sessions, session_id)
            },
            |_, force, _| {
                calls.borrow_mut().push(if force {
                    "close session with force"
                } else {
                    "close session safely"
                });
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree");
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (result.is_ok(), calls.into_inner()),
            (
                true,
                vec![
                    "validate session",
                    "prepare",
                    "load session-1",
                    "validate session",
                    "close session with force",
                    "remove worktree",
                ],
            ),
        );
    }

    #[tokio::test]
    async fn worktree_close_reloads_activity_after_confirmation() {
        let mut listed_session = session();
        listed_session.tmux_info = None;
        listed_session.updated_at = chrono::Utc::now() - chrono::TimeDelta::hours(1);
        let latest_session = RefCell::new(listed_session.clone());
        let sessions = [&listed_session];
        let args = CloseArgs::default();
        let calls = RefCell::new(Vec::<String>::new());
        let context = WorktreeCloseContext {
            args: &args,
            sessions: &sessions,
            worktree_root: Path::new("/tmp/test-repo"),
            child_parent_session_id: None,
            caller_session_id: None,
            caller_pane_id: None,
        };

        let result = close_worktree_with(
            context,
            false,
            async {
                calls.borrow_mut().push("prepare".to_string());
                latest_session.borrow_mut().updated_at = chrono::Utc::now();
                Ok::<(), anyhow::Error>(())
            },
            |session, _, _| {
                calls
                    .borrow_mut()
                    .push(format!("validate {}", session.session_id));
                validate_session_without_tmux_info(session, Duration::from_secs(30 * 60))
                    .map(|_| ())
            },
            |session_id| {
                calls.borrow_mut().push(format!("load {session_id}"));
                Ok(Some(latest_session.borrow().clone()))
            },
            |session, _, _| {
                calls
                    .borrow_mut()
                    .push(format!("close {}", session.session_id));
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree".to_string());
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner(),
            ),
            (
                Err("Could not check for an unsent draft in agent session `session-1`; recent activity prevents closing it, pass --force to close it".to_string()),
                vec![
                    "validate session-1".to_string(),
                    "prepare".to_string(),
                    "load session-1".to_string(),
                    "validate session-1".to_string(),
                ],
            ),
        );
    }

    #[tokio::test]
    async fn worktree_close_rejects_a_running_session_without_tmux_info_before_preparing() {
        let mut target_session = session();
        target_session.tmux_info = None;
        target_session.status = SessionStatus::Running;
        let sessions = [&target_session];
        let args = CloseArgs::default();
        let calls = RefCell::new(Vec::<String>::new());
        let context = WorktreeCloseContext {
            args: &args,
            sessions: &sessions,
            worktree_root: Path::new("/tmp/test-repo"),
            child_parent_session_id: None,
            caller_session_id: None,
            caller_pane_id: None,
        };

        let result = close_worktree_with(
            context,
            false,
            async {
                calls.borrow_mut().push("prepare".to_string());
                Ok::<(), anyhow::Error>(())
            },
            |session, _, _| {
                validate_session_without_tmux_info(session, Duration::from_secs(30 * 60))
                    .map(|_| ())
            },
            |_| Ok(None),
            |_, _, _| {
                calls.borrow_mut().push("close session".to_string());
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree".to_string());
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner(),
            ),
            (
                Err("Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command".to_string()),
                vec![],
            ),
        );
    }

    #[tokio::test]
    async fn worktree_close_skips_a_session_that_moved_outside_the_worktree() {
        let listed_session = session();
        let mut latest_session = listed_session.clone();
        latest_session.cwd = PathBuf::from("/tmp/other-repo");
        let sessions = [&listed_session];
        let args = CloseArgs::default();
        let calls = RefCell::new(Vec::<String>::new());
        let context = WorktreeCloseContext {
            args: &args,
            sessions: &sessions,
            worktree_root: Path::new("/tmp/test-repo"),
            child_parent_session_id: None,
            caller_session_id: None,
            caller_pane_id: None,
        };

        let result = close_worktree_with(
            context,
            false,
            async {
                calls.borrow_mut().push("prepare".to_string());
                Ok::<(), anyhow::Error>(())
            },
            |session, _, _| {
                calls
                    .borrow_mut()
                    .push(format!("validate {}", session.session_id));
                Ok(())
            },
            |session_id| {
                calls.borrow_mut().push(format!("load {session_id}"));
                Ok(Some(latest_session.clone()))
            },
            |session, _, _| {
                calls
                    .borrow_mut()
                    .push(format!("close {}", session.session_id));
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree".to_string());
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (result.is_ok(), calls.into_inner()),
            (
                true,
                vec![
                    "validate session-1".to_string(),
                    "prepare".to_string(),
                    "load session-1".to_string(),
                    "remove worktree".to_string(),
                ],
            ),
        );
    }

    #[tokio::test]
    async fn worktree_close_aborts_when_a_session_disappears_after_confirmation() {
        let target_session = session();
        let sessions = [&target_session];
        let args = CloseArgs::default();
        let calls = RefCell::new(Vec::<String>::new());
        let context = WorktreeCloseContext {
            args: &args,
            sessions: &sessions,
            worktree_root: Path::new("/tmp/test-repo"),
            child_parent_session_id: None,
            caller_session_id: None,
            caller_pane_id: None,
        };

        let result = close_worktree_with(
            context,
            false,
            async {
                calls.borrow_mut().push("prepare".to_string());
                Ok::<(), anyhow::Error>(())
            },
            |_, _, _| {
                calls.borrow_mut().push("validate session".to_string());
                Ok(())
            },
            |session_id| {
                calls.borrow_mut().push(format!("load {session_id}"));
                Ok(None)
            },
            |_, _, _| {
                calls.borrow_mut().push("close session".to_string());
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree".to_string());
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner(),
            ),
            (
                Err(
                    "Could not reload agent session `session-1` after worktree confirmation"
                        .to_string(),
                ),
                vec![
                    "validate session".to_string(),
                    "prepare".to_string(),
                    "load session-1".to_string(),
                ],
            ),
        );
    }

    #[tokio::test]
    async fn worktree_close_closes_all_matching_sessions_before_removing_worktree() {
        let mut first_session = session();
        first_session.cwd = PathBuf::from("/tmp/worktrees/feature");
        let mut second_session = session();
        second_session.session_id = "session-2".to_string();
        second_session.cwd = PathBuf::from("/tmp/worktrees/feature/src");
        let sessions = [&first_session, &second_session];
        let args = CloseArgs::default();
        let calls = RefCell::new(Vec::<String>::new());
        let context = WorktreeCloseContext {
            args: &args,
            sessions: &sessions,
            worktree_root: Path::new("/tmp/worktrees/feature"),
            child_parent_session_id: None,
            caller_session_id: None,
            caller_pane_id: None,
        };

        let result = close_worktree_with(
            context,
            false,
            async {
                calls.borrow_mut().push("prepare".to_string());
                Ok::<(), anyhow::Error>(())
            },
            |session, _, _| {
                calls
                    .borrow_mut()
                    .push(format!("validate {}", session.session_id));
                Ok(())
            },
            |session_id| {
                calls.borrow_mut().push(format!("load {}", session_id));
                load_candidate_session(&sessions, session_id)
            },
            |session, _, _| {
                calls.borrow_mut().push(session.session_id.clone());
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree".to_string());
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner()
            ),
            (
                Ok(()),
                vec![
                    "validate session-1".to_string(),
                    "validate session-2".to_string(),
                    "prepare".to_string(),
                    "load session-1".to_string(),
                    "load session-2".to_string(),
                    "validate session-1".to_string(),
                    "validate session-2".to_string(),
                    "session-1".to_string(),
                    "session-2".to_string(),
                    "remove worktree".to_string(),
                ],
            ),
        );
    }

    #[tokio::test]
    async fn worktree_close_preflights_every_session_before_closing_any() {
        let first_session = session();
        let mut second_session = session();
        second_session.session_id = "session-2".to_string();
        let sessions = [&first_session, &second_session];
        let args = CloseArgs::default();
        let calls = RefCell::new(Vec::<String>::new());
        let context = WorktreeCloseContext {
            args: &args,
            sessions: &sessions,
            worktree_root: Path::new("/tmp/test-repo"),
            child_parent_session_id: None,
            caller_session_id: None,
            caller_pane_id: None,
        };
        let result = close_worktree_with(
            context,
            false,
            async {
                calls.borrow_mut().push("prepare".to_string());
                Ok::<(), anyhow::Error>(())
            },
            |session, _, _| {
                calls
                    .borrow_mut()
                    .push(format!("validate {}", session.session_id));
                if session.session_id == "session-2" {
                    anyhow::bail!("running session refused to close");
                }
                Ok(())
            },
            |_| Ok(None),
            |session, _, _| {
                calls
                    .borrow_mut()
                    .push(format!("close {}", session.session_id));
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree".to_string());
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner(),
            ),
            (
                Err("running session refused to close".to_string()),
                vec![
                    "validate session-1".to_string(),
                    "validate session-2".to_string(),
                ],
            ),
        );
    }

    #[tokio::test]
    async fn worktree_close_reports_sessions_closed_before_a_shutdown_failure() {
        let first_session = session();
        let mut second_session = session();
        second_session.session_id = "session-2".to_string();
        let sessions = [&first_session, &second_session];
        let args = CloseArgs::default();
        let calls = RefCell::new(Vec::<String>::new());
        let context = WorktreeCloseContext {
            args: &args,
            sessions: &sessions,
            worktree_root: Path::new("/tmp/test-repo"),
            child_parent_session_id: None,
            caller_session_id: None,
            caller_pane_id: None,
        };

        let result = close_worktree_with(
            context,
            false,
            async {
                calls.borrow_mut().push("prepare".to_string());
                Ok::<(), anyhow::Error>(())
            },
            |session, _, _| {
                calls
                    .borrow_mut()
                    .push(format!("validate {}", session.session_id));
                Ok(())
            },
            |session_id| {
                calls.borrow_mut().push(format!("load {}", session_id));
                load_candidate_session(&sessions, session_id)
            },
            |session, _, _| {
                calls
                    .borrow_mut()
                    .push(format!("close {}", session.session_id));
                if session.session_id == "session-2" {
                    anyhow::bail!("shutdown failed");
                }
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree".to_string());
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                calls.into_inner()
            ),
            (
                Err(
                    "Failed to close agent session `session-2`; already closed sessions: session-1"
                        .to_string()
                ),
                vec![
                    "validate session-1".to_string(),
                    "validate session-2".to_string(),
                    "prepare".to_string(),
                    "load session-1".to_string(),
                    "load session-2".to_string(),
                    "validate session-1".to_string(),
                    "validate session-2".to_string(),
                    "close session-1".to_string(),
                    "close session-2".to_string(),
                ],
            ),
        );
    }

    #[tokio::test]
    async fn cancelled_worktree_confirmation_leaves_the_session_open() {
        let calls = RefCell::new(Vec::new());

        let result = close_with_worktree_plan(
            async {
                calls.borrow_mut().push("prepare");
                Err::<(), _>(anyhow::anyhow!("Cancelled."))
            },
            || {
                calls.borrow_mut().push("close session");
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree");
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (result.unwrap_err().to_string(), calls.into_inner()),
            ("Cancelled.".to_string(), vec!["prepare"]),
        );
    }

    #[tokio::test]
    async fn worktree_close_removes_after_closing_the_selected_session() {
        let calls = RefCell::new(Vec::new());

        let result = close_with_worktree_plan(
            async {
                calls.borrow_mut().push("prepare");
                Ok(())
            },
            || {
                calls.borrow_mut().push("close session");
                Ok(())
            },
            |_| async {
                calls.borrow_mut().push("remove worktree");
                Ok(())
            },
        )
        .await;

        assert_eq!(
            (result.is_ok(), calls.into_inner()),
            (true, vec!["prepare", "close session", "remove worktree"]),
        );
    }
}
