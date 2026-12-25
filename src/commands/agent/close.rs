//! `a agent close` shuts down a tracked agent session and removes its tmux pane.

use std::io;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Args, ValueEnum};
use process_helpers::resolve_agent_pid_for_pane;

mod child;
mod children;
mod confirmed_discard;
mod orphan;
mod process_helpers;
mod safety;
mod session_close;
mod session_worktree;
mod target;
pub(crate) mod watch_web_children;
mod worktree;
pub(crate) use process_helpers::resolve_agent_pid_for_session;
use target::{close_default_target, close_target, resolve_default_target};
pub(crate) use worktree::close_worktree_path;
use worktree::linked_worktree_root;
#[cfg(test)]
mod test_support;

use safety::{check_draft_state, ensure_session_is_idle, write_draft_unavailable_warning};

use super::graceful_quit::GracefulQuitRequester;
use super::resume;
use super::signal::{LibcSignalSender, SignalSender};
use super::types::{Engine, Session, SessionStatus, TmuxInfo};
use crate::infra::process;
use crate::infra::tmux;
use crate::shared::env_var::EnvVars;
use crate::shared::file_lock::LockedFile;
use crate::shared::worktree_delete;

pub(super) const SIGTERM_GRACE_PERIOD: Duration = Duration::from_secs(5);
const DEFAULT_AUTO_PAUSE_TIMEOUT: Duration = Duration::from_secs(30 * 60);

pub(crate) async fn close_from_watch_web(
    session: &Session,
    keep_worktree: bool,
    stop_and_close: bool,
    close_children: Option<bool>,
    discard: Option<worktree_delete::discard::ConfirmedDiscards>,
) -> Result<()> {
    session_close::close_session_value_from_watch_web(
        session,
        keep_worktree,
        stop_and_close,
        close_children,
        discard,
    )
    .await
}

#[derive(Debug, thiserror::Error)]
#[error(
    "Choose whether to close these sessions with `--children close` or leave them running with `--children keep`"
)]
pub(crate) struct CloseChildrenChoiceRequired;

#[derive(Args, Clone, Default, PartialEq, Eq)]
pub struct CloseArgs {
    /// Session ID, worktree name, or worktree path to close.
    /// Defaults to the session in the current pane or the current worktree.
    pub target: Option<String>,

    /// Refuse to close the target unless it is a direct child session.
    #[arg(long, requires = "target")]
    pub child: bool,

    /// Override session safety checks and unmerged-worktree confirmation; delete worktrees with non-shell processes or uncommitted changes.
    #[arg(long)]
    pub force: bool,

    /// Skip worktree deletion hooks.
    #[arg(long, conflicts_with = "keep_worktree")]
    pub skip_hooks: bool,

    /// Keep the linked worktree and branch when closing a session.
    #[arg(long, conflicts_with = "skip_hooks")]
    pub keep_worktree: bool,

    /// Close living direct children together, or leave them running.
    #[arg(long, value_enum)]
    pub children: Option<CloseChildrenChoice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum CloseChildrenChoice {
    Close,
    Keep,
}

pub async fn run(args: &CloseArgs) -> Result<()> {
    let child_parent_session_id = child::parent_session_id(args)?;

    if let Some(target) = args.target.as_deref() {
        return close_target(target, args, child_parent_session_id.as_deref()).await;
    }

    let current_worktree_root = || {
        let cwd = std::env::current_dir().context("Failed to get current directory")?;
        Ok(linked_worktree_root(&cwd))
    };
    let target = resolve_default_target(
        resume::resolve_session_id_from_pane(),
        super::store::load_session,
        current_worktree_root,
    )?;
    close_default_target(target, args).await
}

fn close_tracked_session_with_runtime<R: CloseRuntime>(
    session: &Session,
    force: bool,
    runtime: &R,
) -> Result<()> {
    close_tracked_session_with_runtime_and_stop(session, force, false, runtime)
}

pub(super) fn validate_close_session(
    session: &Session,
    force: bool,
    stop_and_close: bool,
) -> Result<()> {
    validate_close_session_with_runtime(session, force, stop_and_close, &LiveCloseRuntime)
}

fn validate_close_session_with_runtime<R: CloseRuntime>(
    session: &Session,
    force: bool,
    stop_and_close: bool,
    runtime: &R,
) -> Result<()> {
    let mut session = session.clone();
    runtime.include_pending_status(&mut session);
    prepare_close_session(&session, force, stop_and_close, runtime).map(|_| ())
}

fn close_tracked_session_with_runtime_and_stop<R: CloseRuntime>(
    session: &Session,
    force: bool,
    stop_and_close: bool,
    runtime: &R,
) -> Result<()> {
    let delivery_lock = runtime.lock_watch_web_until_done_delivery(&session.session_id)?;
    close_tracked_session_with_runtime_and_stop_locked(
        session,
        force,
        stop_and_close,
        runtime,
        delivery_lock,
    )
}

fn close_tracked_session_with_runtime_and_stop_under_delivery_lock<R: CloseRuntime>(
    session: &Session,
    force: bool,
    stop_and_close: bool,
    runtime: &R,
) -> Result<()> {
    close_tracked_session_with_runtime_and_stop_locked(
        session,
        force,
        stop_and_close,
        runtime,
        None,
    )
}

fn close_tracked_session_with_runtime_and_stop_locked<R: CloseRuntime>(
    session: &Session,
    force: bool,
    stop_and_close: bool,
    runtime: &R,
    _delivery_lock: Option<LockedFile>,
) -> Result<()> {
    let mut session = session.clone();
    runtime.include_pending_status(&mut session);
    if stop_and_close {
        close_session_with_stop_and_close(&session, force, true, runtime)?;
    } else {
        close_session(&session, force, runtime)?;
    }
    if session.tmux_info.is_none() {
        let recheck_pending_work = !force
            && !stop_and_close
            && session.engine == Engine::Codex
            && session.status == SessionStatus::Running;
        mark_paneless_session_ended_if_unchanged(&session, recheck_pending_work, runtime)?;
    } else {
        runtime
            .mark_session_ended(&session.session_id)
            .map_err(SessionLifecyclePersistenceError::new)?;
    }
    Ok(())
}

fn mark_validated_orphaned_codex_session_ended<R: CloseRuntime>(
    session: &Session,
    runtime: &R,
) -> Result<()> {
    mark_paneless_session_ended_if_unchanged(session, true, runtime)
}

fn mark_paneless_session_ended_if_unchanged<R: CloseRuntime>(
    session: &Session,
    recheck_pending_work: bool,
    runtime: &R,
) -> Result<()> {
    let ended = runtime
        .mark_session_ended_if_unchanged(session, recheck_pending_work)
        .map_err(SessionLifecyclePersistenceError::new)?;
    if !ended {
        bail!(
            "Agent session `{}` changed while it was being closed; retry this command",
            session.session_id
        );
    }
    Ok(())
}

#[derive(Debug, thiserror::Error)]
#[error(
    "the session closed, but its lifecycle storage cleanup failed; retry Close when storage is available: {0}"
)]
pub(crate) struct SessionLifecyclePersistenceError(#[source] anyhow::Error);

impl SessionLifecyclePersistenceError {
    pub(crate) fn new(source: anyhow::Error) -> Self {
        Self(source)
    }
}

trait CloseRuntime {
    fn lock_watch_web_until_done_delivery(&self, _session_id: &str) -> Result<Option<LockedFile>> {
        Ok(None)
    }
    fn pane_exists(&self, tmux_info: &TmuxInfo) -> Result<bool>;
    fn pane_session_id(&self, tmux_info: &TmuxInfo) -> Option<String>;
    fn has_draft(&self, tmux_info: &TmuxInfo, engine: Engine) -> Option<bool>;
    fn latest_codex_turn_status(&self, thread_id: &str) -> Result<Option<String>>;
    fn has_pending_bg_run(&self, session_id: &str) -> Result<bool>;
    /// `a agent bg run` tasks are not stored in the session record, so a loaded session
    /// needs this before a safety check.
    fn include_pending_status(&self, session: &mut Session);
    fn is_orphaned_codex_session(&self, thread_id: &str) -> Result<bool>;
    fn resolve_agent_pid(&self, tmux_info: &TmuxInfo, engine: Engine) -> Result<Option<u32>>;
    fn stop_background_tasks(&self, session_id: &str) -> Result<()>;
    fn request_graceful_quit(&self, tmux_info: &TmuxInfo, pid: u32) -> io::Result<bool>;
    fn send_sigterm(&self, pid: u32) -> io::Result<()>;
    fn wait_for_exit(&self, pid: u32) -> bool;
    fn end_codex_session(&self, session_id: &str) -> Result<()>;
    fn mark_session_ended(&self, session_id: &str) -> Result<()>;
    fn mark_session_ended_if_unchanged(
        &self,
        expected_session: &Session,
        recheck_pending_work: bool,
    ) -> Result<bool>;
    fn kill_pane(&self, tmux_info: &TmuxInfo) -> Result<()>;

    fn unknown_draft_timeout(&self) -> Duration {
        DEFAULT_AUTO_PAUSE_TIMEOUT
    }
}

struct LiveCloseRuntime;

impl CloseRuntime for LiveCloseRuntime {
    fn lock_watch_web_until_done_delivery(&self, session_id: &str) -> Result<Option<LockedFile>> {
        let sessions_dir = super::store::sessions_dir()?;
        Ok(Some(super::store::lock_watch_web_until_done_delivery_from(
            &sessions_dir,
            session_id,
        )?))
    }

    fn pane_exists(&self, tmux_info: &TmuxInfo) -> Result<bool> {
        Ok(
            tmux::list_all_pane_ids_for_socket(tmux_info.socket_path.as_deref())?
                .contains(&tmux_info.pane_id),
        )
    }

    fn pane_session_id(&self, tmux_info: &TmuxInfo) -> Option<String> {
        super::types::resolve_session_option(|option| {
            tmux::get_pane_option_for_socket(
                tmux_info.socket_path.as_deref(),
                &tmux_info.pane_id,
                option,
            )
        })
    }

    fn has_draft(&self, tmux_info: &TmuxInfo, engine: Engine) -> Option<bool> {
        super::pane::input::pane_has_draft_for_socket(
            tmux_info.socket_path.as_deref(),
            &tmux_info.pane_id,
            engine,
        )
    }

    fn latest_codex_turn_status(&self, thread_id: &str) -> Result<Option<String>> {
        let mut client = super::codex_steer::Client::connect()?;
        client.latest_turn_status(thread_id)
    }

    fn has_pending_bg_run(&self, session_id: &str) -> Result<bool> {
        orphan::has_pending_bg_run(session_id)
    }

    fn include_pending_status(&self, session: &mut Session) {
        super::session_status::include_pending_status(session);
    }

    fn is_orphaned_codex_session(&self, thread_id: &str) -> Result<bool> {
        orphan::probe_codex_thread(thread_id)
    }

    fn resolve_agent_pid(&self, tmux_info: &TmuxInfo, engine: Engine) -> Result<Option<u32>> {
        resolve_agent_pid_for_pane(tmux_info, engine)
    }

    fn stop_background_tasks(&self, session_id: &str) -> Result<()> {
        super::bg::stop_session_tasks(session_id)
    }

    fn request_graceful_quit(&self, tmux_info: &TmuxInfo, pid: u32) -> io::Result<bool> {
        LibcSignalSender.request_and_wait(tmux_info.socket_path.as_deref(), &tmux_info.pane_id, pid)
    }

    fn send_sigterm(&self, pid: u32) -> io::Result<()> {
        LibcSignalSender.send(pid, libc::SIGTERM)
    }

    fn wait_for_exit(&self, pid: u32) -> bool {
        process::wait_for_process_exit(pid, SIGTERM_GRACE_PERIOD)
    }

    fn end_codex_session(&self, session_id: &str) -> Result<()> {
        super::hook::end_codex_session(session_id)
    }

    fn mark_session_ended(&self, session_id: &str) -> Result<()> {
        super::hook::mark_session_ended_after_close(session_id)
    }

    fn mark_session_ended_if_unchanged(
        &self,
        expected_session: &Session,
        recheck_pending_work: bool,
    ) -> Result<bool> {
        super::hook::mark_session_ended_after_close_if_unchanged(
            expected_session,
            recheck_pending_work,
        )
    }

    fn kill_pane(&self, tmux_info: &TmuxInfo) -> Result<()> {
        Ok(tmux::kill_pane_for_socket(
            tmux_info.socket_path.as_deref(),
            &tmux_info.pane_id,
        )?)
    }

    fn unknown_draft_timeout(&self) -> Duration {
        safety::configured_unknown_draft_timeout()
    }
}

struct SessionClosePlan<'a> {
    tmux_info: Option<&'a TmuxInfo>,
    agent_pid: Option<u32>,
    should_end_codex_session: bool,
    draft_inspection: DraftInspection,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DraftInspection {
    NotChecked,
    NoDraft,
    Unavailable,
}

fn prepare_close_session<'a, R: CloseRuntime>(
    session: &'a Session,
    force: bool,
    stop_and_close: bool,
    runtime: &R,
) -> Result<Option<SessionClosePlan<'a>>> {
    let Some(tmux_info) = session.tmux_info.as_ref() else {
        return orphan::prepare_session_without_tmux_info(session, force, runtime);
    };
    if !runtime.pane_exists(tmux_info)? {
        return Ok(None);
    }
    ensure_pane_session(runtime, tmux_info, &session.session_id)?;

    if !force && !stop_and_close {
        let turn_outcome =
            if session.engine == Engine::Codex && session.status == SessionStatus::Running {
                match runtime.latest_codex_turn_status(&session.session_id) {
                    Ok(turn) => turn.and_then(|turn| session.status_after_codex_turn(&turn)),
                    Err(error) => {
                        tracing::warn!(
                            event = "agent.close.codex_turn_read_failed",
                            session = %session.session_id,
                            error = %error,
                        );
                        None
                    }
                }
            } else {
                None
            };
        ensure_session_is_idle(session, turn_outcome.unwrap_or(session.status))?;
    }

    let (agent_pid, should_end_codex_session, draft_inspection) = match runtime
        .resolve_agent_pid(tmux_info, session.engine)?
    {
        Some(pid) => {
            let draft_inspection = if force {
                DraftInspection::NotChecked
            } else {
                check_draft_state(runtime, tmux_info, session)?
            };
            (Some(pid), true, draft_inspection)
        }
        None if force => (None, true, DraftInspection::NotChecked),
        None if !matches!(
            session.status,
            SessionStatus::Ended | SessionStatus::Paused | SessionStatus::Stopped
        ) =>
        {
            bail!(
                "Could not find a running agent process for session `{}`; its pane was left open",
                session.session_id
            );
        }
        None => (None, true, DraftInspection::NotChecked),
    };

    Ok(Some(SessionClosePlan {
        tmux_info: Some(tmux_info),
        agent_pid,
        should_end_codex_session,
        draft_inspection,
    }))
}

fn close_session<R: CloseRuntime>(session: &Session, force: bool, runtime: &R) -> Result<()> {
    let stderr = io::stderr();
    close_session_with_warning_writer(session, force, runtime, &mut stderr.lock())
}

fn close_session_with_stop_and_close<R: CloseRuntime>(
    session: &Session,
    force: bool,
    stop_and_close: bool,
    runtime: &R,
) -> Result<()> {
    let stderr = io::stderr();
    close_session_with_stop_and_close_warning_writer(
        session,
        force,
        stop_and_close,
        runtime,
        &mut stderr.lock(),
    )
}

fn close_session_with_warning_writer<R: CloseRuntime>(
    session: &Session,
    force: bool,
    runtime: &R,
    warning_writer: &mut impl io::Write,
) -> Result<()> {
    close_session_with_stop_and_close_warning_writer(session, force, false, runtime, warning_writer)
}

fn close_session_with_stop_and_close_warning_writer<R: CloseRuntime>(
    session: &Session,
    force: bool,
    stop_and_close: bool,
    runtime: &R,
    warning_writer: &mut impl io::Write,
) -> Result<()> {
    let plan = prepare_close_session(session, force, stop_and_close, runtime)?;
    // After the checks so that a refused close stops nothing, and before quitting the agent so
    // that a task that cannot be stopped leaves the session open for a retry.
    if stop_and_close {
        runtime.stop_background_tasks(&session.session_id)?;
    }
    let Some(plan) = plan else {
        return Ok(());
    };
    if plan.draft_inspection == DraftInspection::Unavailable
        && let Err(error) = write_draft_unavailable_warning(warning_writer, &session.session_id)
    {
        tracing::warn!(
            event = "agent.close.draft_state_warning_failed",
            session = %session.session_id,
            error = %error,
        );
    }

    let Some(tmux_info) = plan.tmux_info else {
        return Ok(());
    };
    let pane_id = tmux_info.pane_id.as_str();

    if let Some(pid) = plan.agent_pid {
        let exited = match runtime.request_graceful_quit(tmux_info, pid) {
            Ok(true) => true,
            Ok(false) => {
                tracing::warn!(
                    event = "agent.close.ctrl_d_timeout",
                    session = %session.session_id,
                    pane_id,
                    pid,
                );
                false
            }
            Err(error) => {
                tracing::warn!(
                    event = "agent.close.ctrl_d_failed",
                    session = %session.session_id,
                    pane_id,
                    error = %error,
                );
                false
            }
        };

        if !exited {
            match runtime.send_sigterm(pid) {
                Ok(()) => {}
                Err(error) if error.raw_os_error() == Some(libc::ESRCH) => {}
                Err(error) => {
                    return Err(error).with_context(|| {
                        format!(
                            "Could not send SIGTERM to agent session `{}`",
                            session.session_id
                        )
                    });
                }
            }
            if !runtime.wait_for_exit(pid) {
                bail!(
                    "Agent session `{}` did not exit after SIGTERM; its pane was left open",
                    session.session_id
                );
            }
        }
    }

    if runtime.pane_exists(tmux_info)? {
        ensure_pane_session(runtime, tmux_info, &session.session_id)?;
        if plan.should_end_codex_session
            && session.engine == Engine::Codex
            && session.status != SessionStatus::Ended
        {
            runtime.end_codex_session(&session.session_id)?;
        }
        runtime.kill_pane(tmux_info)?;
    }
    Ok(())
}

fn ensure_pane_session<R: CloseRuntime>(
    runtime: &R,
    tmux_info: &TmuxInfo,
    session_id: &str,
) -> Result<()> {
    if runtime.pane_session_id(tmux_info).as_deref() != Some(session_id) {
        bail!(
            "Pane `{}` is no longer bound to agent session `{session_id}`",
            tmux_info.pane_id
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::io;

    use chrono::Utc;
    use indoc::indoc;
    use rstest::rstest;

    use super::test_support::{
        Call, FakeRuntime, draft_call, graceful_quit_call, kill_pane_call, orphaned_codex_session,
        pane_exists_call, pane_session_call, resolve_pid_call, session, stop_tasks_call, tmux_info,
    };
    use super::*;

    struct PanelessCloseCase {
        status: SessionStatus,
        force: bool,
        pending_task: bool,
        recent_activity: bool,
        stop_and_close: bool,
        expected_error: Option<&'static str>,
        expected_ended_sessions: Vec<&'static str>,
        expected_calls: Vec<Call>,
    }

    #[rstest]
    #[case::stopped(
        SessionStatus::Stopped,
        Ok(()),
        vec!["session-1"],
    )]
    #[case::running(
        SessionStatus::Running,
        Err("Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command"),
        vec![],
    )]
    fn close_marks_session_ended_only_after_shutdown_succeeds(
        mut session: Session,
        #[case] status: SessionStatus,
        #[case] expected_result: std::result::Result<(), &str>,
        #[case] expected_ended_sessions: Vec<&str>,
    ) {
        session.status = status;
        let runtime = FakeRuntime::default();

        let result = close_tracked_session_with_runtime(&session, false, &runtime);

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.ended_sessions.into_inner(),
            ),
            (
                expected_result.map_err(str::to_string),
                expected_ended_sessions
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
            ),
        );
    }

    #[rstest]
    #[case::idle_session_is_ended(
        PanelessCloseCase {
            status: SessionStatus::Stopped,
            force: false,
            pending_task: false,
            recent_activity: false,
            stop_and_close: false,
            expected_error: None,
            expected_ended_sessions: vec!["session-1"],
            expected_calls: vec![],
        },
    )]
    #[case::active_session_is_rejected(
        PanelessCloseCase {
            status: SessionStatus::Running,
            force: false,
            pending_task: false,
            recent_activity: false,
            stop_and_close: false,
            expected_error: Some("Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command"),
            expected_ended_sessions: vec![],
            expected_calls: vec![],
        },
    )]
    #[case::pending_tasks_are_rejected(
        PanelessCloseCase {
            status: SessionStatus::Stopped,
            force: false,
            pending_task: true,
            recent_activity: false,
            stop_and_close: false,
            expected_error: Some(indoc! {"
                Agent session `session-1` has pending background or agent tasks:
                  Background task ID: `task-1`
                Finish the pending work, then retry this command.
            "}.trim_end()),
            expected_ended_sessions: vec![],
            expected_calls: vec![],
        },
    )]
    #[case::recent_activity_is_rejected(
        PanelessCloseCase {
            status: SessionStatus::Stopped,
            force: false,
            pending_task: false,
            recent_activity: true,
            stop_and_close: false,
            expected_error: Some("Could not check for an unsent draft in agent session `session-1`; recent activity prevents closing it, pass --force to close it"),
            expected_ended_sessions: vec![],
            expected_calls: vec![],
        },
    )]
    #[case::forced_close_skips_safety_checks(
        PanelessCloseCase {
            status: SessionStatus::Running,
            force: true,
            pending_task: true,
            recent_activity: true,
            stop_and_close: false,
            expected_error: None,
            expected_ended_sessions: vec!["session-1"],
            expected_calls: vec![],
        },
    )]
    #[case::paused_close_skips_safety_checks(
        PanelessCloseCase {
            status: SessionStatus::Paused,
            force: false,
            pending_task: false,
            recent_activity: true,
            stop_and_close: false,
            expected_error: None,
            expected_ended_sessions: vec!["session-1"],
            expected_calls: vec![],
        },
    )]
    #[case::stop_and_close_stops_tasks_of_a_paneless_session(
        PanelessCloseCase {
            status: SessionStatus::Stopped,
            force: false,
            pending_task: false,
            recent_activity: false,
            stop_and_close: true,
            expected_error: None,
            expected_ended_sessions: vec!["session-1"],
            expected_calls: vec![stop_tasks_call()],
        }
    )]
    #[case::stop_and_close_rejects_an_active_paneless_session(
        PanelessCloseCase {
            status: SessionStatus::Running,
            force: false,
            pending_task: true,
            recent_activity: true,
            stop_and_close: true,
            expected_error: Some("Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command"),
            expected_ended_sessions: vec![],
            expected_calls: vec![],
        },
    )]
    #[case::stop_and_close_rejects_pending_paneless_work(
        PanelessCloseCase {
            status: SessionStatus::Stopped,
            force: false,
            pending_task: true,
            recent_activity: false,
            stop_and_close: true,
            expected_error: Some(indoc! {"
                Agent session `session-1` has pending background or agent tasks:
                  Background task ID: `task-1`
                Finish the pending work, then retry this command.
            "}.trim_end()),
            expected_ended_sessions: vec![],
            expected_calls: vec![],
        },
    )]
    fn close_handles_sessions_without_tmux_panes(
        mut session: Session,
        #[case] case: PanelessCloseCase,
    ) {
        session.tmux_info = None;
        session.status = case.status;
        session.updated_at = if case.recent_activity {
            Utc::now()
        } else {
            Utc::now() - chrono::Duration::hours(1)
        };
        if case.pending_task {
            session.pending_bg_task_ids.insert("task-1".to_string());
        }
        let runtime = FakeRuntime::default();

        let result = close_tracked_session_with_runtime_and_stop(
            &session,
            case.force,
            case.stop_and_close,
            &runtime,
        );

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.ended_sessions.into_inner(),
                runtime.calls.into_inner(),
            ),
            (
                case.expected_error
                    .map_or(Ok(()), |error| Err(error.to_string())),
                case.expected_ended_sessions
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
                case.expected_calls,
            ),
        );
    }

    #[rstest]
    fn close_accepts_a_confirmed_orphaned_codex_session_without_force(
        orphaned_codex_session: Session,
    ) {
        let runtime = FakeRuntime {
            orphaned_codex_session: Ok(true),
            ..FakeRuntime::default()
        };

        let result = close_tracked_session_with_runtime(&orphaned_codex_session, false, &runtime);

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
                    Call::PendingBgRun("session-1".to_string()),
                    Call::OrphanedCodexSession("session-1".to_string()),
                ],
            ),
        );
    }

    #[rstest]
    #[case::force(true, false, Ok(()), vec!["session-1"], vec![false], vec![])]
    #[case::stop_and_close_rejects_active_session(
        false,
        true,
        Err("Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command".to_string()),
        vec![],
        vec![],
        vec![Call::PendingBgRun("session-1".to_string()), Call::OrphanedCodexSession("session-1".to_string())],
    )]
    fn paneless_running_codex_close_respects_stop_and_close_safety(
        orphaned_codex_session: Session,
        #[case] force: bool,
        #[case] stop_and_close: bool,
        #[case] expected_result: std::result::Result<(), String>,
        #[case] expected_ended_sessions: Vec<&str>,
        #[case] expected_pending_work_rechecks: Vec<bool>,
        #[case] expected_calls: Vec<Call>,
    ) {
        let runtime = FakeRuntime::default();

        let result = close_tracked_session_with_runtime_and_stop(
            &orphaned_codex_session,
            force,
            stop_and_close,
            &runtime,
        );

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.ended_sessions.into_inner(),
                runtime.recheck_pending_work.into_inner(),
                runtime.calls.into_inner(),
            ),
            (
                expected_result,
                expected_ended_sessions
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
                expected_pending_work_rechecks,
                expected_calls,
            ),
        );
    }

    #[rstest]
    #[case::thread_still_exists(Ok(false))]
    #[case::app_server_error(Err("fixture app-server unavailable".to_string()))]
    fn close_refuses_unconfirmed_orphaned_codex_sessions(
        orphaned_codex_session: Session,
        #[case] orphan_check: std::result::Result<bool, String>,
    ) {
        let runtime = FakeRuntime {
            orphaned_codex_session: orphan_check,
            ..FakeRuntime::default()
        };

        let result = close_tracked_session_with_runtime(&orphaned_codex_session, false, &runtime);

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.ended_sessions.into_inner(),
                runtime.calls.into_inner(),
            ),
            (
                Err("Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command".to_string()),
                Vec::<String>::new(),
                vec![
                    Call::PendingBgRun("session-1".to_string()),
                    Call::OrphanedCodexSession("session-1".to_string()),
                ],
            ),
        );
    }

    #[rstest]
    #[case::recent_session(
        Utc::now(),
        None,
        "Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command",
        Vec::<String>::new(),
        Vec::<Call>::new(),
    )]
    #[case::live_pane(
        Utc::now() - chrono::Duration::hours(1),
        Some(tmux_info()),
        "Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command",
        Vec::<String>::new(),
        vec![pane_exists_call(), pane_session_call(), Call::LatestTurnStatus("session-1".to_string())],
    )]
    fn close_keeps_running_codex_sessions_when_orphan_conditions_are_missing(
        orphaned_codex_session: Session,
        #[case] updated_at: chrono::DateTime<Utc>,
        #[case] tmux_info: Option<TmuxInfo>,
        #[case] expected_error: &str,
        #[case] expected_ended_sessions: Vec<String>,
        #[case] expected_calls: Vec<Call>,
    ) {
        let mut session = orphaned_codex_session;
        session.updated_at = updated_at;
        session.tmux_info = tmux_info;
        let runtime = FakeRuntime {
            orphaned_codex_session: Ok(true),
            ..FakeRuntime::default()
        };

        let result = close_tracked_session_with_runtime(&session, false, &runtime);

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.ended_sessions.into_inner(),
                runtime.calls.into_inner(),
            ),
            (
                Err(expected_error.to_string()),
                expected_ended_sessions,
                expected_calls,
            ),
        );
    }

    #[rstest]
    #[case::pending_background_run(
        true,
        BTreeSet::new(),
        "Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command",
        vec![Call::PendingBgRun("session-1".to_string())],
    )]
    #[case::pending_permission_request(
        false,
        BTreeSet::from(["fixture-agent".to_string()]),
        "Agent session `session-1` has pending permission requests; resolve them and retry this command",
        vec![
            Call::PendingBgRun("session-1".to_string()),
            Call::OrphanedCodexSession("session-1".to_string()),
        ],
    )]
    fn close_preserves_safety_for_an_orphaned_codex_session_with_pending_work(
        mut orphaned_codex_session: Session,
        #[case] pending_background_run: bool,
        #[case] pending_permission_agent_ids: BTreeSet<String>,
        #[case] expected_error: &str,
        #[case] expected_calls: Vec<Call>,
    ) {
        orphaned_codex_session.pending_permission_agent_ids = pending_permission_agent_ids;
        let runtime = FakeRuntime {
            pending_bg_run: Ok(pending_background_run),
            orphaned_codex_session: Ok(true),
            ..FakeRuntime::default()
        };

        let result = close_tracked_session_with_runtime(&orphaned_codex_session, false, &runtime);

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.ended_sessions.into_inner(),
                runtime.calls.into_inner(),
            ),
            (
                Err(expected_error.to_string()),
                Vec::<String>::new(),
                expected_calls,
            ),
        );
    }

    #[rstest]
    #[case::refused(
        false,
        false,
        Err(indoc! {"
            Agent session `session-1` has pending background or agent tasks:
              Background task details are unavailable.
            Finish the pending work, then retry this command."}
        .to_string()),
    )]
    #[case::forced(true, false, Ok(()))]
    #[case::stop_and_close(false, true, Ok(()))]
    fn validation_sees_pending_background_runs(
        session: Session,
        #[case] force: bool,
        #[case] stop_and_close: bool,
        #[case] expected: std::result::Result<(), String>,
    ) {
        let runtime = FakeRuntime {
            pending_bg_run: Ok(true),
            ..FakeRuntime::default()
        };

        let result = validate_close_session_with_runtime(&session, force, stop_and_close, &runtime);

        assert_eq!(result.map_err(|error| error.to_string()), expected);
    }

    #[rstest]
    #[case::running(SessionStatus::Running, false, false)]
    #[case::waiting_for_input(SessionStatus::WaitingInput, false, false)]
    #[case::pending_background_task(SessionStatus::Stopped, true, false)]
    #[case::pending_agent_task(SessionStatus::Stopped, false, true)]
    fn close_rejects_active_or_pending_sessions(
        mut session: Session,
        #[case] status: SessionStatus,
        #[case] pending_bg: bool,
        #[case] pending_agent: bool,
    ) {
        session.status = status;
        if pending_bg {
            session.pending_bg_task_ids.insert("task-1".to_string());
        }
        if pending_agent {
            session
                .pending_agent_task_ids
                .insert("agent-task-1".to_string());
        }
        let runtime = FakeRuntime::default();

        let result = close_session(&session, false, &runtime);

        assert_eq!(
            (result.unwrap_err().to_string(), runtime.calls.into_inner()),
            (
                if status == SessionStatus::Running || status == SessionStatus::WaitingInput {
                    "Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command"
                } else if pending_bg {
                    indoc! {"
                        Agent session `session-1` has pending background or agent tasks:
                          Background task ID: `task-1`
                        Finish the pending work, then retry this command.
                    "}.trim_end()
                } else {
                    indoc! {"
                        Agent session `session-1` has pending background or agent tasks:
                          Agent task ID: `agent-task-1`
                        Finish the pending work, then retry this command.
                    "}.trim_end()
                }
                .to_string(),
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                ],
            ),
        );
    }

    #[test]
    fn confirmed_stop_and_close_shuts_down_active_session() {
        let mut session = session();
        session.status = SessionStatus::Running;
        session.pending_bg_task_ids.insert("task-1".to_string());
        session
            .pending_permission_agent_ids
            .insert("fixture-agent-id".to_string());
        let runtime = FakeRuntime::default();

        let result = close_tracked_session_with_runtime_and_stop(&session, false, true, &runtime);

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
                    resolve_pid_call(Engine::Claude),
                    draft_call(Engine::Claude),
                    stop_tasks_call(),
                    graceful_quit_call(42),
                    pane_exists_call(),
                    pane_session_call(),
                    kill_pane_call(),
                ],
                vec!["session-1".to_string()],
            ),
        );
    }

    #[test]
    fn stop_and_close_keeps_the_session_when_a_task_cannot_be_stopped() {
        let session = session();
        let runtime = FakeRuntime {
            stop_tasks_error: Some("fixture task is still running".to_string()),
            ..FakeRuntime::default()
        };

        let result = close_tracked_session_with_runtime_and_stop(&session, false, true, &runtime);

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.calls.into_inner(),
                runtime.ended_sessions.into_inner(),
            ),
            (
                Err("fixture task is still running".to_string()),
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(Engine::Claude),
                    draft_call(Engine::Claude),
                    stop_tasks_call(),
                ],
                vec![],
            ),
        );
    }

    #[test]
    fn confirmed_stop_and_close_still_protects_an_unsent_draft() {
        let mut session = session();
        session.status = SessionStatus::Running;
        let runtime = FakeRuntime {
            draft: Some(true),
            ..FakeRuntime::default()
        };

        let result = close_tracked_session_with_runtime_and_stop(&session, false, true, &runtime);

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.calls.into_inner(),
                runtime.ended_sessions.into_inner(),
            ),
            (
                Err(
                    "Agent session `session-1` has an unsent draft; pass --force to close it"
                        .to_string()
                ),
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(Engine::Claude),
                    draft_call(Engine::Claude),
                ],
                vec![],
            ),
        );
    }

    #[test]
    fn close_allows_a_codex_turn_interrupted_by_the_user() {
        let mut session = session();
        session.engine = Engine::Codex;
        session.status = SessionStatus::Running;
        let runtime = FakeRuntime {
            turn_status: Ok(Some("interrupted".to_string())),
            ..FakeRuntime::default()
        };

        let result = close_session(&session, false, &runtime);

        assert_eq!(
            (result.is_ok(), runtime.calls.into_inner()),
            (
                true,
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    Call::LatestTurnStatus("session-1".to_string()),
                    resolve_pid_call(Engine::Codex),
                    draft_call(Engine::Codex),
                    graceful_quit_call(42),
                    pane_exists_call(),
                    pane_session_call(),
                    Call::EndCodexSession("session-1".to_string()),
                    kill_pane_call(),
                ],
            ),
        );
    }

    #[rstest]
    #[case::no_latest_turn(Ok(None))]
    #[case::turn_in_progress(Ok(Some("inProgress".to_string())))]
    #[case::app_server_unavailable(Err("fixture app-server unavailable".to_string()))]
    fn close_keeps_running_codex_sessions_active_without_a_failed_or_interrupted_turn(
        mut session: Session,
        #[case] turn_status: std::result::Result<Option<String>, String>,
    ) {
        session.engine = Engine::Codex;
        session.status = SessionStatus::Running;
        let runtime = FakeRuntime {
            turn_status,
            ..FakeRuntime::default()
        };

        let result = close_session(&session, false, &runtime);

        assert_eq!(
            (result.unwrap_err().to_string(), runtime.calls.into_inner()),
            (
                "Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command"
                    .to_string(),
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    Call::LatestTurnStatus("session-1".to_string()),
                ],
            ),
        );
    }

    #[rstest]
    #[case::interrupted_with_pending_task(
        "interrupted",
        BTreeSet::from(["task-1".to_string()]),
        BTreeSet::new(),
        indoc! {"
            Agent session `session-1` has pending background or agent tasks:
              Background task ID: `task-1`
            Finish the pending work, then retry this command.
        "}.trim_end(),
    )]
    #[case::failed_with_pending_task(
        "failed",
        BTreeSet::from(["task-1".to_string()]),
        BTreeSet::new(),
        indoc! {"
            Agent session `session-1` has pending background or agent tasks:
              Background task ID: `task-1`
            Finish the pending work, then retry this command.
        "}.trim_end(),
    )]
    #[case::interrupted_with_pending_permission(
        "interrupted",
        BTreeSet::new(),
        BTreeSet::from(["fixture-agent-id".to_string()]),
        "Agent session `session-1` is running or waiting for input; complete any requested input and wait for the current turn to finish, then retry this command",
    )]
    #[case::failed_with_pending_permission(
        "failed",
        BTreeSet::new(),
        BTreeSet::from(["fixture-agent-id".to_string()]),
        "Agent session `session-1` has pending permission requests; resolve them and retry this command",
    )]
    fn close_keeps_rejecting_pending_work_after_a_failed_or_interrupted_codex_turn(
        mut session: Session,
        #[case] turn_status: &str,
        #[case] pending_bg_task_ids: BTreeSet<String>,
        #[case] pending_permission_agent_ids: BTreeSet<String>,
        #[case] expected_error: &str,
    ) {
        session.engine = Engine::Codex;
        session.status = SessionStatus::Running;
        session.pending_bg_task_ids = pending_bg_task_ids;
        session.pending_permission_agent_ids = pending_permission_agent_ids;
        let runtime = FakeRuntime {
            turn_status: Ok(Some(turn_status.to_string())),
            ..FakeRuntime::default()
        };

        let result = close_session(&session, false, &runtime);

        assert_eq!(
            (result.unwrap_err().to_string(), runtime.calls.into_inner()),
            (
                expected_error.to_string(),
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    Call::LatestTurnStatus("session-1".to_string()),
                ],
            ),
        );
    }

    #[test]
    fn close_rejects_pending_permissions_when_the_session_is_stopped() {
        let mut session = session();
        session.status = SessionStatus::Stopped;
        session
            .pending_permission_agent_ids
            .insert("fixture-agent-id".to_string());
        let runtime = FakeRuntime::default();

        let result = close_session(&session, false, &runtime);

        assert_eq!(
            (result.unwrap_err().to_string(), runtime.calls.into_inner()),
            (
                "Agent session `session-1` has pending permission requests; resolve them and retry this command"
                    .to_string(),
                vec![pane_exists_call(), pane_session_call()],
            ),
        );
    }

    #[rstest]
    #[case::claude_draft_present(
        Engine::Claude,
        Some(true),
        "Agent session `session-1` has an unsent draft; pass --force to close it"
    )]
    #[case::codex_draft_present(
        Engine::Codex,
        Some(true),
        "Agent session `session-1` has an unsent draft; pass --force to close it"
    )]
    #[case::claude_draft_unknown(
        Engine::Claude,
        None,
        "Could not check for an unsent draft in agent session `session-1`; recent activity prevents closing it, pass --force to close it"
    )]
    #[case::codex_draft_unknown(
        Engine::Codex,
        None,
        "Could not check for an unsent draft in agent session `session-1`; recent activity prevents closing it, pass --force to close it"
    )]
    fn close_rejects_unsent_or_uninspectable_drafts(
        mut session: Session,
        #[case] engine: Engine,
        #[case] draft: Option<bool>,
        #[case] expected_error: &str,
    ) {
        session.engine = engine;
        let runtime = FakeRuntime {
            draft,
            ..FakeRuntime::default()
        };

        let result = close_session(&session, false, &runtime);

        assert_eq!(
            (result.unwrap_err().to_string(), runtime.calls.into_inner()),
            (
                expected_error.to_string(),
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(engine),
                    draft_call(engine),
                ],
            ),
        );
    }

    #[rstest]
    #[case::claude_stopped(Engine::Claude, SessionStatus::Stopped)]
    #[case::claude_paused(Engine::Claude, SessionStatus::Paused)]
    #[case::claude_ended(Engine::Claude, SessionStatus::Ended)]
    #[case::codex_stopped(Engine::Codex, SessionStatus::Stopped)]
    fn close_allows_unknown_draft_when_session_update_is_stale(
        mut session: Session,
        #[case] engine: Engine,
        #[case] status: SessionStatus,
    ) {
        session.engine = engine;
        session.status = status;
        session.updated_at = Utc::now() - chrono::TimeDelta::hours(1);
        let runtime = FakeRuntime {
            draft: None,
            ..FakeRuntime::default()
        };

        let result = close_session(&session, false, &runtime);
        let mut expected_calls = vec![
            pane_exists_call(),
            pane_session_call(),
            resolve_pid_call(engine),
            draft_call(engine),
            graceful_quit_call(42),
            pane_exists_call(),
            pane_session_call(),
        ];
        if engine == Engine::Codex {
            expected_calls.push(Call::EndCodexSession("session-1".to_string()));
        }
        expected_calls.push(kill_pane_call());

        assert_eq!(
            (result.is_ok(), runtime.calls.into_inner()),
            (true, expected_calls),
        );
    }

    #[rstest]
    #[case::paused(SessionStatus::Paused)]
    #[case::ended(SessionStatus::Ended)]
    fn close_blocks_unknown_draft_for_recent_terminal_sessions(
        mut session: Session,
        #[case] status: SessionStatus,
    ) {
        session.status = status;
        session.updated_at = Utc::now();
        let runtime = FakeRuntime {
            draft: None,
            ..FakeRuntime::default()
        };

        let result = close_session(&session, false, &runtime);

        assert_eq!(
            (result.unwrap_err().to_string(), runtime.calls.into_inner()),
            (
                "Could not check for an unsent draft in agent session `session-1`; recent activity prevents closing it, pass --force to close it"
                    .to_string(),
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(Engine::Claude),
                    draft_call(Engine::Claude),
                ],
            ),
        );
    }

    #[test]
    fn close_warns_when_draft_state_is_unavailable() {
        let mut session = session();
        session.updated_at = Utc::now() - chrono::TimeDelta::hours(1);
        let runtime = FakeRuntime {
            draft: None,
            ..FakeRuntime::default()
        };
        let mut stderr = Vec::new();

        let result = close_session_with_warning_writer(&session, false, &runtime, &mut stderr);

        assert_eq!(
            (result.is_ok(), stderr, runtime.calls.into_inner()),
            (
                true,
                b"Warning: could not inspect the unsent draft for session `session-1`; using its last update time for the close safety check\n"
                    .to_vec(),
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(Engine::Claude),
                    draft_call(Engine::Claude),
                    graceful_quit_call(42),
                    pane_exists_call(),
                    pane_session_call(),
                    kill_pane_call(),
                ],
            ),
        );
    }

    #[test]
    fn paneless_close_warns_when_draft_state_is_unavailable() {
        let mut session = session();
        session.tmux_info = None;
        session.updated_at = Utc::now() - chrono::TimeDelta::hours(1);
        let runtime = FakeRuntime::default();
        let mut stderr = Vec::new();

        let result = close_session_with_warning_writer(&session, false, &runtime, &mut stderr);

        assert_eq!(
            (result.map_err(|error| error.to_string()), stderr, runtime.calls.into_inner()),
            (
                Ok(()),
                b"Warning: could not inspect the unsent draft for session `session-1`; using its last update time for the close safety check\n"
                    .to_vec(),
                vec![],
            ),
        );
    }

    #[test]
    fn close_sends_ctrl_d_then_kills_only_the_target_pane() {
        let runtime = FakeRuntime::default();

        let result = close_session(&session(), false, &runtime);

        assert_eq!(
            (result.is_ok(), runtime.calls.into_inner()),
            (
                true,
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(Engine::Claude),
                    draft_call(Engine::Claude),
                    graceful_quit_call(42),
                    pane_exists_call(),
                    pane_session_call(),
                    kill_pane_call(),
                ],
            ),
        );
    }

    #[test]
    fn close_ends_codex_after_exit_and_before_killing_the_pane() {
        let mut session = session();
        session.engine = Engine::Codex;
        let runtime = FakeRuntime::default();

        let result = close_session(&session, true, &runtime);

        assert_eq!(
            (result.is_ok(), runtime.calls.into_inner()),
            (
                true,
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(Engine::Codex),
                    graceful_quit_call(42),
                    pane_exists_call(),
                    pane_session_call(),
                    Call::EndCodexSession("session-1".to_string()),
                    kill_pane_call(),
                ],
            ),
        );
    }

    #[test]
    fn close_fails_when_tmux_cannot_confirm_whether_the_pane_exists() {
        let runtime = FakeRuntime {
            pane_exists: Err(anyhow::anyhow!("tmux is unavailable")),
            ..FakeRuntime::default()
        };

        let result = close_session(&session(), false, &runtime);

        assert_eq!(
            (result.unwrap_err().to_string(), runtime.calls.into_inner()),
            ("tmux is unavailable".to_string(), vec![pane_exists_call()],),
        );
    }

    #[test]
    fn close_stops_when_tmux_cannot_resolve_the_pane_pid() {
        let runtime = FakeRuntime {
            pid_error: Some("tmux is unavailable".to_string()),
            ..FakeRuntime::default()
        };

        let result = close_session(&session(), false, &runtime);

        assert_eq!(
            (result.unwrap_err().to_string(), runtime.calls.into_inner()),
            (
                "tmux is unavailable".to_string(),
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(Engine::Claude),
                ],
            ),
        );
    }

    #[test]
    fn close_uses_the_default_socket_for_legacy_session_info() {
        let mut session = session();
        if let Some(tmux_info) = session.tmux_info.as_mut() {
            tmux_info.socket_path = None;
        }
        let runtime = FakeRuntime {
            pane_exists: Ok(false),
            ..FakeRuntime::default()
        };

        let result = close_session(&session, false, &runtime);

        assert_eq!(
            (result.is_ok(), runtime.calls.into_inner()),
            (true, vec![Call::PaneExists(None, "%42".to_string())]),
        );
    }

    #[test]
    fn close_succeeds_without_action_when_the_pane_is_gone() {
        let runtime = FakeRuntime {
            pane_exists: Ok(false),
            ..FakeRuntime::default()
        };

        let result = close_session(&session(), false, &runtime);

        assert_eq!(
            (result.is_ok(), runtime.calls.into_inner()),
            (true, vec![pane_exists_call()]),
        );
    }

    #[test]
    fn close_falls_back_to_sigterm_when_ctrl_d_times_out() {
        let runtime = FakeRuntime {
            graceful_result: Ok(false),
            ..FakeRuntime::default()
        };

        let result = close_session(&session(), false, &runtime);

        assert_eq!(
            (result.is_ok(), runtime.calls.into_inner()),
            (
                true,
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(Engine::Claude),
                    draft_call(Engine::Claude),
                    graceful_quit_call(42),
                    Call::Sigterm(42),
                    Call::WaitForExit(42),
                    pane_exists_call(),
                    pane_session_call(),
                    kill_pane_call(),
                ],
            ),
        );
    }

    #[test]
    fn close_falls_back_to_sigterm_when_ctrl_d_fails() {
        let runtime = FakeRuntime {
            graceful_result: Err(io::Error::other("tmux send-keys failed")),
            ..FakeRuntime::default()
        };

        let result = close_session(&session(), false, &runtime);

        assert_eq!(
            (result.is_ok(), runtime.calls.into_inner()),
            (
                true,
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(Engine::Claude),
                    draft_call(Engine::Claude),
                    graceful_quit_call(42),
                    Call::Sigterm(42),
                    Call::WaitForExit(42),
                    pane_exists_call(),
                    pane_session_call(),
                    kill_pane_call(),
                ],
            ),
        );
    }

    #[test]
    fn close_force_bypasses_safety_checks() {
        let mut session = session();
        session.status = SessionStatus::Running;
        session.pending_bg_task_ids.insert("task-1".to_string());
        let runtime = FakeRuntime {
            draft: Some(true),
            ..FakeRuntime::default()
        };

        let result = close_session(&session, true, &runtime);

        assert_eq!(
            (result.is_ok(), runtime.calls.into_inner()),
            (
                true,
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(Engine::Claude),
                    graceful_quit_call(42),
                    pane_exists_call(),
                    pane_session_call(),
                    kill_pane_call(),
                ],
            ),
        );
    }

    #[rstest]
    #[case::normal(false)]
    #[case::forced(true)]
    fn close_refuses_to_kill_a_reused_pane(#[case] force: bool) {
        let runtime = FakeRuntime {
            pane_session_id: Some("different-session".to_string()),
            ..FakeRuntime::default()
        };

        let result = close_session(&session(), force, &runtime);

        assert_eq!(
            (result.unwrap_err().to_string(), runtime.calls.into_inner()),
            (
                "Pane `%42` is no longer bound to agent session `session-1`".to_string(),
                vec![pane_exists_call(), pane_session_call(),],
            ),
        );
    }

    #[test]
    fn close_does_not_kill_the_pane_when_sigterm_does_not_exit() {
        let runtime = FakeRuntime {
            graceful_result: Ok(false),
            wait_for_exit: false,
            ..FakeRuntime::default()
        };

        let result = close_session(&session(), false, &runtime);

        assert_eq!(
            (result.unwrap_err().to_string(), runtime.calls.into_inner()),
            (
                "Agent session `session-1` did not exit after SIGTERM; its pane was left open"
                    .to_string(),
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(Engine::Claude),
                    draft_call(Engine::Claude),
                    graceful_quit_call(42),
                    Call::Sigterm(42),
                    Call::WaitForExit(42),
                ],
            ),
        );
    }

    #[test]
    fn close_removes_a_stopped_session_without_a_resolved_agent() {
        let runtime = FakeRuntime {
            draft: None,
            pid: None,
            ..FakeRuntime::default()
        };

        let result = close_session(&session(), false, &runtime);

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                runtime.calls.into_inner()
            ),
            (
                Ok(()),
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(Engine::Claude),
                    pane_exists_call(),
                    pane_session_call(),
                    kill_pane_call(),
                ],
            ),
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running)]
    #[case::waiting_for_input(SessionStatus::WaitingInput)]
    #[case::failed(SessionStatus::Failed)]
    fn close_refuses_to_remove_a_disallowed_session_without_a_resolved_agent(
        mut session: Session,
        #[case] status: SessionStatus,
    ) {
        session.status = status;
        let runtime = FakeRuntime {
            draft: None,
            pid: None,
            ..FakeRuntime::default()
        };

        let result = close_session_with_stop_and_close(&session, false, true, &runtime);

        assert_eq!(
            (result.unwrap_err().to_string(), runtime.calls.into_inner()),
            (
                "Could not find a running agent process for session `session-1`; its pane was left open"
                    .to_string(),
                vec![
                    pane_exists_call(),
                    pane_session_call(),
                    resolve_pid_call(Engine::Claude),
                ],
            ),
        );
    }

    #[rstest]
    #[case::claude(Engine::Claude)]
    #[case::codex(Engine::Codex)]
    fn close_force_closes_a_matching_pane_when_agent_process_is_missing(
        mut session: Session,
        #[case] engine: Engine,
    ) {
        session.engine = engine;
        session.status = SessionStatus::Running;
        let runtime = FakeRuntime {
            pid: None,
            ..FakeRuntime::default()
        };

        let result = close_session(&session, true, &runtime);

        let mut expected_calls = vec![
            pane_exists_call(),
            pane_session_call(),
            resolve_pid_call(engine),
            pane_exists_call(),
            pane_session_call(),
        ];
        if engine == Engine::Codex {
            expected_calls.push(Call::EndCodexSession("session-1".to_string()));
        }
        expected_calls.push(kill_pane_call());

        assert_eq!(
            (result.is_ok(), runtime.calls.into_inner()),
            (true, expected_calls),
        );
    }

    #[rstest]
    #[case::claude_paused(Engine::Claude, SessionStatus::Paused)]
    #[case::codex_paused(Engine::Codex, SessionStatus::Paused)]
    #[case::claude_ended(Engine::Claude, SessionStatus::Ended)]
    #[case::codex_ended(Engine::Codex, SessionStatus::Ended)]
    fn close_removes_a_paused_or_ended_session_without_checking_for_a_draft(
        mut session: Session,
        #[case] engine: Engine,
        #[case] status: SessionStatus,
    ) {
        session.engine = engine;
        session.status = status;
        let runtime = FakeRuntime {
            draft: None,
            pid: None,
            ..FakeRuntime::default()
        };

        let result = close_session(&session, false, &runtime);
        let mut expected_calls = vec![
            pane_exists_call(),
            pane_session_call(),
            resolve_pid_call(engine),
            pane_exists_call(),
            pane_session_call(),
        ];
        if engine == Engine::Codex && status != SessionStatus::Ended {
            expected_calls.push(Call::EndCodexSession("session-1".to_string()));
        }
        expected_calls.push(kill_pane_call());

        assert_eq!(
            (result.is_ok(), runtime.calls.into_inner()),
            (true, expected_calls),
        );
    }

    #[test]
    fn close_command_has_the_ag_c_alias() {
        use clap::Parser;

        let parsed = crate::cli::Cli::try_parse_from([
            "a",
            "ag",
            "c",
            "feature/worktree",
            "--child",
            "--force",
            "--keep-worktree",
            "--children",
            "close",
        ])
        .expect("the close command should parse");

        let close_args = match parsed.command {
            crate::cli::Commands::Agent(super::super::AgentCommands::Close(args)) => Some((
                args.target,
                args.child,
                args.force,
                args.skip_hooks,
                args.keep_worktree,
                args.children,
            )),
            _ => None,
        };

        assert_eq!(
            close_args,
            Some((
                Some("feature/worktree".to_string()),
                true,
                true,
                false,
                true,
                Some(super::CloseChildrenChoice::Close)
            ))
        );
    }

    #[test]
    fn keep_worktree_conflicts_with_skip_hooks() {
        use clap::Parser;

        let parsed = crate::cli::Cli::try_parse_from([
            "a",
            "ag",
            "c",
            "session-1",
            "--keep-worktree",
            "--skip-hooks",
        ]);

        assert_eq!(
            parsed.err().map(|error| error.kind()),
            Some(clap::error::ErrorKind::ArgumentConflict)
        );
    }

    #[test]
    fn child_flag_requires_a_target() {
        use clap::Parser;

        let parsed = crate::cli::Cli::try_parse_from(["a", "ag", "c", "--child"]);

        assert_eq!(
            parsed.err().map(|error| error.kind()),
            Some(clap::error::ErrorKind::MissingRequiredArgument)
        );
    }

    #[rstest]
    #[case::delete(vec!["a", "wm", "delete"])]
    #[case::d_alias(vec!["a", "wm", "d"])]
    #[case::rm_alias(vec!["a", "wm", "rm"])]
    #[case::clean(vec!["a", "wm", "clean"])]
    #[case::list(vec!["a", "wm", "list"])]
    fn wm_commands_are_removed(#[case] argv: Vec<&str>) {
        use clap::Parser;

        let parsed = crate::cli::Cli::try_parse_from(argv);

        assert_eq!(
            parsed.err().map(|error| error.kind()),
            Some(clap::error::ErrorKind::InvalidSubcommand)
        );
    }
}
