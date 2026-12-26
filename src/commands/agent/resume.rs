use std::path::{Path, PathBuf};
use std::process::ExitStatus;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use clap::{Args, ValueEnum};
use thiserror::Error;

use super::store;
use super::types::{
    Engine, ReasoningEffort, Session, SessionStatus, TMUX_SESSION_OPTION, TmuxInfo,
    resolve_session_option,
};
use crate::infra::process::{self, SHELL_COMMANDS};
use crate::infra::tmux;
use crate::shared::command::{self, find_command_path};
use crate::shared::env_var::EnvVars;

mod latest_model;
mod restarted_session;
mod resume_command;
mod session_metadata;

pub(crate) use restarted_session::respawn_restarted_session;
use resume_command::{build_resume_command, build_resume_command_for_session};

#[derive(Args, Clone, PartialEq, Eq)]
pub struct ResumeArgs {
    /// Agent session ID to resume. When omitted, the session ID is read from the
    /// current tmux pane's `@armyknife-last-agent-session-id` user option.
    pub session_id: Option<String>,

    /// Comma-separated ancestor session IDs (root to immediate parent) to restore
    /// when the caller has them but the session row does not. Codex records them
    /// before resuming because a shared daemon cannot inherit this process's
    /// environment; Claude and an embedded Codex process also receive them via
    /// `ARMYKNIFE_ANCESTOR_SESSION_IDS`.
    #[arg(long)]
    pub ancestor_session_ids: Option<String>,

    /// Coding agent CLI to resume. Falls back to the stored session engine,
    /// then to Claude when no session record exists.
    #[arg(long, value_enum)]
    pub engine: Option<Engine>,

    /// Restore the session's ancestor-based vibe inheritance marker.
    #[arg(long, hide = true)]
    pub launched_with_vibe: bool,
}

/// Runs the resume command.
/// If a session ID argument is provided, resumes that session directly.
/// Otherwise, reads the session ID from the current tmux pane's user option.
pub fn run(args: &ResumeArgs) -> Result<()> {
    let requested_session_id = match args.session_id.as_deref() {
        Some(id) if !id.is_empty() => id.to_string(),
        _ => resolve_session_id_from_pane()?,
    };

    let sessions_dir = store::sessions_dir()?;
    let session_id = resolve_resume_session_id(&sessions_dir, &requested_session_id)?;
    let stored_session = store::load_session_from(&sessions_dir, &session_id)?;
    if let Some(session) = &stored_session {
        validate_session_working_directory(&session.cwd)?;
    }
    let stored_engine = stored_session.as_ref().map(|session| session.engine);
    let engine = resolve_resume_engine(args.engine, stored_engine);

    let effort = stored_session
        .as_ref()
        .and_then(|session| session.effort.as_deref());
    let (binary_name, mut resume_args) = resume_binary_and_args(engine, &session_id, effort);

    let binary_path = find_command_path(binary_name)
        .ok_or_else(|| anyhow::anyhow!("Could not find '{binary_name}' command in PATH"))?;
    let binary_path = if binary_path.is_absolute() {
        binary_path
    } else {
        absolute_resume_binary_path(binary_path, &std::env::current_dir()?)
    };
    if let Some(session) = &stored_session {
        set_session_working_directory(&session.cwd, |cwd| std::env::set_current_dir(cwd))?;
    }

    let ancestor_session_ids = args
        .ancestor_session_ids
        .as_deref()
        .filter(|s| !s.is_empty());

    if engine == Engine::Codex {
        if args.launched_with_vibe || ancestor_session_ids.is_some() {
            let cwd = std::env::current_dir()?;
            session_metadata::record_codex_resume_metadata_if_needed(
                &store::sessions_dir()?,
                &session_id,
                &cwd,
                ancestor_session_ids,
                args.launched_with_vibe,
                Some(super::session_pr_context::capture),
            )?;
        }
        return run_codex_resume_with_status(&session_id, || {
            launch_after_unarchive(&session_id, super::codex_steer::unarchive_thread, || {
                run_codex_resume(&binary_path, &session_id, resume_args, ancestor_session_ids)
            })
        });
    }

    if args.launched_with_vibe {
        // SessionStart restores the ancestor chain when it creates a missing Claude record.
        session_metadata::mark_vibe_launch_if_session_exists(&store::sessions_dir()?, &session_id)?;
    }
    if let Some(session) = &stored_session {
        latest_model::add_latest_model_arg(&sessions_dir, session, &mut resume_args)?;
    }
    let env_vars = resume_environment_variables(ancestor_session_ids, args.launched_with_vibe);
    crate::shared::run_journal::record_exec_handoff();
    let err = process::exec_replace_with_env(&binary_path, resume_args, &env_vars);

    bail!("Failed to exec {}: {}", binary_name, err)
}

/// Resolves the resume engine without allowing a stale store record to
/// override an explicit engine supplied by a restore state file or the user.
fn resolve_resume_engine(explicit: Option<Engine>, stored: Option<Engine>) -> Engine {
    explicit.or(stored).unwrap_or_default()
}

fn resolve_resume_session_id(sessions_dir: &Path, session_id: &str) -> Result<String> {
    store::resolve_current_session_id_from(sessions_dir, session_id)
}

fn validate_session_working_directory(cwd: &Path) -> Result<()> {
    if !cwd.is_dir() {
        bail!(
            "Session working directory does not exist: {}",
            cwd.display()
        );
    }
    Ok(())
}

fn absolute_resume_binary_path(path: PathBuf, invoking_cwd: &Path) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        invoking_cwd.join(path)
    }
}

fn set_session_working_directory(
    cwd: &Path,
    set_current_dir: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<()> {
    validate_session_working_directory(cwd)?;
    set_current_dir(cwd).with_context(|| {
        format!(
            "Failed to change to session working directory {}",
            cwd.display()
        )
    })
}

fn resume_environment_variables(
    ancestor_session_ids: Option<&str>,
    launched_with_vibe: bool,
) -> Vec<(&'static str, &str)> {
    let mut env_vars = Vec::with_capacity(2);
    if let Some(ancestor_session_ids) = ancestor_session_ids {
        env_vars.push((EnvVars::ancestor_session_ids_name(), ancestor_session_ids));
    }
    if launched_with_vibe {
        env_vars.push((EnvVars::session_vibe_launch_name(), "1"));
    }
    env_vars
}

/// `codex resume` refuses an archived thread. A failed unarchive still launches it so that
/// Codex reports its own error.
fn launch_after_unarchive(
    session_id: &str,
    unarchive: impl FnOnce(&str) -> Result<()>,
    launch: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if let Err(error) = unarchive(session_id) {
        tracing::warn!(
            event = "agent.resume.codex_unarchive_failed",
            session = %session_id,
            error = %format!("{error:#}"),
        );
    }
    launch()
}

/// Runs Codex as a child so an unsuccessful resume can restore the original
/// status. The child keeps the invoking terminal attached for the interactive
/// TUI, while Claude keeps the existing `exec_replace` path in [`run`].
fn run_codex_resume(
    binary_path: &Path,
    session_id: &str,
    resume_args: Vec<String>,
    ancestor_session_ids: Option<&str>,
) -> Result<()> {
    let mut command = command::new(binary_path);
    command.args(resume_args);
    if let Some(ancestor_session_ids) = ancestor_session_ids {
        command.env(EnvVars::ancestor_session_ids_name(), ancestor_session_ids);
    }
    let status = command
        .status()
        .map_err(|error| anyhow::anyhow!("Failed to start codex: {error}"))?;
    let pane_id = current_tmux_info().ok().flatten().map(|info| info.pane_id);
    finish_codex_resume(
        status,
        session_id,
        pane_id.as_deref(),
        super::codex::record_codex_cli_exit,
    )
}

fn finish_codex_resume(
    status: ExitStatus,
    session_id: &str,
    pane_id: Option<&str>,
    record_exit: impl FnOnce(ExitStatus, Option<&str>, Option<&str>),
) -> Result<()> {
    record_exit(status, pane_id, Some(session_id));
    if status.success() {
        Ok(())
    } else {
        bail!("codex resume exited with status {status}")
    }
}

/// Captures the fields needed to undo the resume transition if Codex exits
/// unsuccessfully.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ResumeStatusChange {
    original_status: SessionStatus,
    original_read_at: Option<DateTime<Utc>>,
    original_updated_at: DateTime<Utc>,
    original_tmux_info: Option<TmuxInfo>,
    marked_at: DateTime<Utc>,
}

/// Runs a Codex resume while making its delayed first-turn hook transition
/// visible in the session store.
fn run_codex_resume_with_status(
    session_id: &str,
    launch: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let sessions_dir = store::sessions_dir()?;
    run_codex_resume_with_status_in(&sessions_dir, session_id, current_tmux_info()?, launch)
}

fn run_codex_resume_with_status_in(
    sessions_dir: &Path,
    session_id: &str,
    current_tmux_info: Option<TmuxInfo>,
    launch: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let status_change = mark_codex_session_resumed_in(sessions_dir, session_id, current_tmux_info)?;
    let result = launch();
    if let Err(error) = result {
        if let Some(change) = status_change
            && let Err(restore_error) =
                restore_failed_codex_resume_in(sessions_dir, session_id, &change)
        {
            eprintln!(
                "[armyknife] warning: failed to restore session status after Codex resume failure: {restore_error}"
            );
        }
        return Err(error);
    }
    store::clear_session_closed_from(sessions_dir, session_id)?;
    Ok(())
}

/// Finds the pane that invoked `a agent resume`, if the command runs in tmux.
/// The stored pane must follow the resumed process so stale-pane cleanup does
/// not remove a session merely because its old pane was replaced.
fn current_tmux_info() -> Result<Option<TmuxInfo>> {
    let Some(pane) = tmux::get_pane_info_by_pid(std::process::id()) else {
        return Ok(None);
    };
    Ok(Some(TmuxInfo {
        session_name: pane.session_name,
        window_name: pane.window_name,
        window_index: pane.window_index,
        pane_id: pane.pane_id,
        socket_path: tmux::current_socket_path()?,
    }))
}

/// Marks an ended or paused Codex session as stopped before launching
/// `codex resume`.
/// The lock keeps this transition from racing with a hook that updates the
/// same session record.
fn mark_codex_session_resumed_in(
    sessions_dir: &Path,
    session_id: &str,
    current_tmux_info: Option<TmuxInfo>,
) -> Result<Option<ResumeStatusChange>> {
    let mut change = None;
    store::update_session_in(sessions_dir, session_id, |session| {
        if session.engine != Engine::Codex
            || !matches!(session.status, SessionStatus::Ended | SessionStatus::Paused)
        {
            return false;
        }

        let marked_at = Utc::now();
        change = Some(ResumeStatusChange {
            original_status: session.status,
            original_read_at: session.read_at,
            original_updated_at: session.updated_at,
            original_tmux_info: session.tmux_info.clone(),
            marked_at,
        });
        session.status = SessionStatus::Stopped;
        session.read_at = None;
        session.updated_at = marked_at;
        session.tmux_info = current_tmux_info;
        true
    })?;
    Ok(change)
}

/// Restores the pre-resume fields only when no hook has updated the session
/// since the transition. Other fields are kept so a concurrent metadata update
/// cannot be overwritten by a failed resume rollback.
fn restore_failed_codex_resume_in(
    sessions_dir: &Path,
    session_id: &str,
    change: &ResumeStatusChange,
) -> Result<()> {
    store::update_session_in(sessions_dir, session_id, |session| {
        if session.status != SessionStatus::Stopped || session.updated_at != change.marked_at {
            return false;
        }

        session.status = change.original_status;
        session.read_at = change.original_read_at;
        session.updated_at = change.original_updated_at;
        session.tmux_info = change.original_tmux_info.clone();
        true
    })
}

/// Binary name and CLI args needed to resume `session_id` for `engine`.
/// Codex's resume is a subcommand (`codex resume <id>`), not a flag like
/// Claude Code's `--resume`.
fn resume_binary_and_args(
    engine: Engine,
    session_id: &str,
    effort: Option<&str>,
) -> (&'static str, Vec<String>) {
    match engine {
        Engine::Claude => {
            let mut args = vec!["--resume".to_string(), session_id.to_string()];
            if let Some(effort) =
                effort.and_then(|value| ReasoningEffort::from_str(value, false).ok())
            {
                args.extend(["--effort".to_string(), effort.as_str().to_string()]);
            }
            ("claude", args)
        }
        Engine::Codex => ("codex", vec!["resume".to_string(), session_id.to_string()]),
    }
}

/// Also used by `peer::me` to resolve the session running in the caller's
/// own pane, mirroring what `resume` does to find the session to relaunch.
pub(crate) fn resolve_session_id_from_pane() -> Result<String> {
    let pane_id = current_pane_id()?;
    let pane_option = resolve_session_option(|option| tmux::get_pane_option(&pane_id, option));
    session_id_from_pane_option(&pane_id, pane_option.as_deref())
}

/// Pure decision half of [`resolve_session_id_from_pane`], split out so the
/// "pane option not set or empty" failure is testable without a live tmux
/// server (unlike `tmux::get_pane_option`, which shells out).
fn session_id_from_pane_option(pane_id: &str, pane_option: Option<&str>) -> Result<String> {
    pane_option
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "No agent session ID found for pane {} (option '{}' not set or empty)",
                pane_id,
                TMUX_SESSION_OPTION
            )
        })
}

/// Returns the tmux pane ID of the caller, read from `$TMUX_PANE`.
///
/// Resolving by `$TMUX_PANE` (set by tmux when it spawns the pane's process)
/// rather than by tmux's notion of the focused pane is required so that resume
/// targets the pane that invoked the command even if the user switches focus
/// before tmux can answer.
fn current_pane_id() -> Result<String> {
    tmux::current_pane_id_from_env()
        .ok_or_else(|| anyhow::anyhow!("Not running inside a tmux pane: $TMUX_PANE is not set"))
}

/// Programs a `Paused` session's pane may be sitting at for its respawn to
/// be safe. Anything else means a foreground program is running that a
/// blind `respawn-pane -k` would kill.
/// Failure modes of [`respawn_paused_session`]. Both the TUI's resume key
/// and `a agent peer wake` render these as user-facing messages.
#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum RespawnError {
    #[error("No tmux pane for this session")]
    NoTmuxPane,
    #[error("Session is not paused")]
    NotPaused,
    #[error("Pane is running `{0}`, cannot resume")]
    PaneBusy(String),
    #[error("Pane is no longer bound to this session")]
    PaneSessionMismatch,
    #[error("Cannot read pane state")]
    PaneStateUnreadable,
    #[error("Failed to build resume command")]
    CommandBuildFailed,
    #[error("Session working directory does not exist: {0}")]
    WorkingDirectoryUnavailable(PathBuf),
    #[error("Failed to respawn pane: {0}")]
    RespawnFailed(String),
}

/// Replaces a paused session's pane's root process with `a agent resume`
/// wrapped in the user's login shell, so the selected agent CLI restarts in it.
/// Does not focus the pane -- callers that want that (the TUI) do it
/// themselves afterward, since a resume triggered from another session must
/// not steal the user's tmux focus.
///
/// The session actually resumed is whichever one is recorded on the pane's
/// `TMUX_SESSION_OPTION`, not necessarily `session.session_id` -- callers
/// that can't guarantee the two are in sync must verify this themselves
/// (see `peer::wake::pane_is_bound_to`).
///
/// Returns the pane ID that was respawned on success.
pub(crate) fn respawn_paused_session(session: &Session) -> Result<String, RespawnError> {
    respawn_paused_session_with(
        session,
        tmux::get_pane_current_command_for_socket,
        |socket_path, pane_id, cwd, command| {
            tmux::respawn_pane_for_socket(socket_path, pane_id, cwd, command)
                .map_err(|error| error.to_string())
        },
    )
}

fn respawn_paused_session_with(
    session: &Session,
    get_pane_current_command: impl FnOnce(Option<&str>, &str) -> Option<String>,
    respawn_pane: impl FnOnce(Option<&str>, &str, &Path, &str) -> std::result::Result<(), String>,
) -> Result<String, RespawnError> {
    let tmux_info = session.tmux_info.as_ref().ok_or(RespawnError::NoTmuxPane)?;
    if session.status != SessionStatus::Paused {
        return Err(RespawnError::NotPaused);
    }
    if !session.cwd.is_dir() {
        return Err(RespawnError::WorkingDirectoryUnavailable(
            session.cwd.clone(),
        ));
    }
    let socket_path = tmux_info.socket_path.as_deref();
    let pane_current_command = get_pane_current_command(socket_path, &tmux_info.pane_id);
    check_idle_at_shell_prompt(pane_current_command.as_deref())?;

    let command = build_resume_command().ok_or(RespawnError::CommandBuildFailed)?;
    respawn_session_pane(session, tmux_info, &command, respawn_pane)
}

/// Replaces a stuck session's pane with a resume command for its recorded ID.
/// Unlike paused-session recovery, a stuck pane is expected to still run the agent.
pub(crate) fn respawn_stuck_session(session: &Session) -> Result<String, RespawnError> {
    respawn_stuck_session_with(session, |socket_path, pane_id, cwd, command| {
        tmux::respawn_pane_for_socket(socket_path, pane_id, cwd, command)
            .map_err(|error| error.to_string())
    })
}

fn respawn_stuck_session_with(
    session: &Session,
    respawn_pane: impl FnOnce(Option<&str>, &str, &Path, &str) -> std::result::Result<(), String>,
) -> Result<String, RespawnError> {
    let tmux_info = session.tmux_info.as_ref().ok_or(RespawnError::NoTmuxPane)?;
    if !session.cwd.is_dir() {
        return Err(RespawnError::WorkingDirectoryUnavailable(
            session.cwd.clone(),
        ));
    }

    let command =
        build_resume_command_for_session(session).ok_or(RespawnError::CommandBuildFailed)?;
    respawn_session_pane(session, tmux_info, &command, respawn_pane)
}

fn respawn_session_pane(
    session: &Session,
    tmux_info: &TmuxInfo,
    command: &str,
    respawn_pane: impl FnOnce(Option<&str>, &str, &Path, &str) -> std::result::Result<(), String>,
) -> Result<String, RespawnError> {
    let socket_path = tmux_info.socket_path.as_deref();
    respawn_pane(socket_path, &tmux_info.pane_id, &session.cwd, command)
        .map_err(RespawnError::RespawnFailed)?;

    Ok(tmux_info.pane_id.clone())
}

/// Only respawn if the pane is sitting at a shell prompt. If the user
/// started another program in the pane, a blind respawn must not kill it
/// silently.
fn check_idle_at_shell_prompt(pane_current_command: Option<&str>) -> Result<(), RespawnError> {
    match pane_current_command {
        Some(cmd) if SHELL_COMMANDS.contains(&cmd) => Ok(()),
        Some(cmd) => Err(RespawnError::PaneBusy(cmd.to_string())),
        None => Err(RespawnError::PaneStateUnreadable),
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[test]
    fn resume_resolves_replaced_session_ids_to_the_latest_successor() {
        let directory = tempfile::tempdir().unwrap();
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
        .unwrap();
        previous.ancestor_session_ids = vec!["fixture-root".to_string()];
        let mut middle = previous.clone();
        middle.session_id = "fixture-middle".to_string();
        middle.status = SessionStatus::Stopped;
        store::save_rewind_sessions(directory.path(), &previous, &middle).unwrap();

        previous = middle.clone();
        previous.status = SessionStatus::Ended;
        let mut latest = middle;
        latest.session_id = "fixture-latest".to_string();
        store::save_rewind_sessions(directory.path(), &previous, &latest).unwrap();

        let actual = resolve_resume_session_id(directory.path(), "fixture-previous").unwrap();

        assert_eq!(actual, "fixture-latest");
    }

    #[rstest]
    #[case::returns_value_when_set(Some("%12"), Ok("%12".to_string()))]
    #[case::errors_when_unset(
        None,
        Err("Not running inside a tmux pane: $TMUX_PANE is not set".to_string())
    )]
    #[case::errors_when_empty(
        Some(""),
        Err("Not running inside a tmux pane: $TMUX_PANE is not set".to_string())
    )]
    fn current_pane_id_cases(
        #[case] env_value: Option<&str>,
        #[case] expected: std::result::Result<String, String>,
    ) {
        temp_env::with_vars([("TMUX_PANE", env_value)], || {
            assert_eq!(current_pane_id().map_err(|e| e.to_string()), expected);
        });
    }

    #[rstest]
    #[case::ended(SessionStatus::Ended)]
    #[case::paused(SessionStatus::Paused)]
    fn respawn_stuck_session_uses_the_recorded_pane_without_checking_status(
        #[case] status: SessionStatus,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let mut session: Session = serde_json::from_value(serde_json::json!({
            "session_id": "fixture-session",
            "cwd": directory.path(),
            "transcript_path": null,
            "tmux_info": null,
            "status": status,
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        }))
        .unwrap();
        session.tmux_info = Some(TmuxInfo {
            session_name: "fixture-tmux-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%17".to_string(),
            socket_path: Some("/fixture/tmux.sock".to_string()),
        });
        session.engine = Engine::Codex;
        session.ancestor_session_ids = vec!["fixture-parent".to_string()];
        session.launched_with_vibe = true;
        let mut respawn_calls = Vec::new();

        let result = temp_env::with_vars([("SHELL", Some("/bin/sh"))], || {
            respawn_stuck_session_with(&session, |socket_path, pane_id, cwd, command| {
                respawn_calls.push((
                    socket_path.map(str::to_string),
                    pane_id.to_string(),
                    cwd.to_path_buf(),
                    command.to_string(),
                ));
                Ok(())
            })
        });

        assert_eq!(
            (result, respawn_calls),
            (
                Ok("%17".to_string()),
                vec![(
                    Some("/fixture/tmux.sock".to_string()),
                    "%17".to_string(),
                    directory.path().to_path_buf(),
                    "/bin/sh -i -c 'a agent resume fixture-session --engine codex --ancestor-session-ids fixture-parent --launched-with-vibe; exec /bin/sh -i'".to_string(),
                )],
            ),
        );
    }

    mod session_id_from_pane_option_tests {
        use super::*;

        #[rstest]
        #[case::returns_the_value_when_set(Some("abc123"), Ok("abc123".to_string()))]
        #[case::errors_when_unset(
            None,
            Err(
                "No agent session ID found for pane %5 (option '@armyknife-last-agent-session-id' not set or empty)"
                    .to_string()
            )
        )]
        #[case::errors_when_empty(
            Some(""),
            Err(
                "No agent session ID found for pane %5 (option '@armyknife-last-agent-session-id' not set or empty)"
                    .to_string()
            )
        )]
        fn cases(
            #[case] pane_option: Option<&str>,
            #[case] expected: std::result::Result<String, String>,
        ) {
            assert_eq!(
                session_id_from_pane_option("%5", pane_option).map_err(|e| e.to_string()),
                expected
            );
        }
    }

    mod check_idle_at_shell_prompt_tests {
        use super::*;

        #[rstest]
        #[case::zsh(Some("zsh"), Ok(()))]
        #[case::bash(Some("bash"), Ok(()))]
        #[case::other_program(Some("nvim"), Err(RespawnError::PaneBusy("nvim".to_string())))]
        #[case::unreadable(None, Err(RespawnError::PaneStateUnreadable))]
        fn cases(
            #[case] pane_current_command: Option<&str>,
            #[case] expected: std::result::Result<(), RespawnError>,
        ) {
            assert_eq!(check_idle_at_shell_prompt(pane_current_command), expected);
        }
    }

    mod resolve_resume_engine_tests {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::explicit_engine_wins(Some(Engine::Codex), Some(Engine::Claude), Engine::Codex)]
        #[case::stored_engine_is_used(None, Some(Engine::Codex), Engine::Codex)]
        #[case::claude_is_default(None, None, Engine::Claude)]
        fn resolves_in_priority_order(
            #[case] explicit: Option<Engine>,
            #[case] stored: Option<Engine>,
            #[case] expected: Engine,
        ) {
            assert_eq!(resolve_resume_engine(explicit, stored), expected);
        }
    }

    mod resume_environment_variables_tests {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::ancestor_ids_only(
            Some("root, parent"),
            false,
            vec![(EnvVars::ancestor_session_ids_name(), "root, parent")]
        )]
        #[case::vibe_marker_only(
            None,
            true,
            vec![(EnvVars::session_vibe_launch_name(), "1")]
        )]
        #[case::vibe_marker_and_ancestors(
            Some("root, parent"),
            true,
            vec![
                (EnvVars::ancestor_session_ids_name(), "root, parent"),
                (EnvVars::session_vibe_launch_name(), "1"),
            ]
        )]
        fn creates_environment_for_resumed_session(
            #[case] ancestor_session_ids: Option<&str>,
            #[case] launched_with_vibe: bool,
            #[case] expected: Vec<(&'static str, &'static str)>,
        ) {
            assert_eq!(
                resume_environment_variables(ancestor_session_ids, launched_with_vibe),
                expected
            );
        }
    }

    mod resume_binary_and_args_tests {
        use super::*;

        #[rstest]
        #[case::claude(
            Engine::Claude,
            "session-1",
            Some("xhigh"),
            ("claude", vec!["--resume".to_string(), "session-1".to_string(), "--effort".to_string(), "xhigh".to_string()])
        )]
        #[case::claude_without_effort(
            Engine::Claude,
            "session-1",
            None,
            ("claude", vec!["--resume".to_string(), "session-1".to_string()])
        )]
        #[case::claude_with_unrecognized_effort(
            Engine::Claude,
            "session-1",
            Some("unexpected"),
            ("claude", vec!["--resume".to_string(), "session-1".to_string()])
        )]
        #[case::codex(
            Engine::Codex,
            "session-1",
            Some("xhigh"),
            ("codex", vec!["resume".to_string(), "session-1".to_string()])
        )]
        fn cases(
            #[case] engine: Engine,
            #[case] session_id: &str,
            #[case] effort: Option<&str>,
            #[case] expected: (&str, Vec<String>),
        ) {
            assert_eq!(resume_binary_and_args(engine, session_id, effort), expected);
        }
    }

    mod codex_resume_status_tests {
        use std::path::Path;

        use rstest::{fixture, rstest};
        use tempfile::TempDir;

        use super::*;

        #[fixture]
        fn temp_dir() -> TempDir {
            TempDir::new().expect("temp dir creation should succeed")
        }

        fn session(engine: Engine, status: SessionStatus) -> Session {
            let now = Utc::now();
            Session {
                launch_id: None,
                archived_at: None,
                pr_context: None,
                created_pr_urls: Vec::new(),
                session_id: "resume-target".to_string(),
                work_type: None,
                work_type_pinned: false,
                vibe_enabled: false,
                launched_with_vibe: true,
                child_launch: Default::default(),
                crit_urls: Vec::new(),
                crit_not_waiting_urls: Default::default(),
                web_uis: Vec::new(),
                pending_human_review_ids: Default::default(),
                cwd: std::env::temp_dir(),
                transcript_path: None,
                tty: None,
                tmux_info: None,
                status,
                created_at: now,
                updated_at: now,
                last_prompted_at: None,
                last_message: None,
                current_tool: None,
                current_tool_name: None,
                label: None,
                ancestor_session_ids: Vec::new(),
                pending_bg_task_ids: Default::default(),
                pending_agent_task_ids: Default::default(),
                pending_permission_agent_ids: Default::default(),
                status_after_permission: None,
                pending_permission_request_ids: Default::default(),
                read_at: Some(now),
                sweep_signaled: false,
                stop_blocked_by_armyknife: false,
                prompt_id: None,
                agent_status: None,
                agent_status_clear_pending: false,
                engine,
                model: None,
                effort: None,
                persistent_skill: None,
            }
        }

        #[rstest]
        #[case::codex_ended(Engine::Codex, SessionStatus::Ended, true, SessionStatus::Stopped)]
        #[case::codex_stopped(Engine::Codex, SessionStatus::Stopped, false, SessionStatus::Stopped)]
        #[case::codex_paused(Engine::Codex, SessionStatus::Paused, true, SessionStatus::Stopped)]
        #[case::claude_ended(Engine::Claude, SessionStatus::Ended, false, SessionStatus::Ended)]
        fn marks_resumable_codex_sessions_as_stopped(
            temp_dir: TempDir,
            #[case] engine: Engine,
            #[case] status: SessionStatus,
            #[case] expected_change: bool,
            #[case] expected_status: SessionStatus,
        ) {
            let original = session(engine, status);
            let expected_read_at = original.read_at;
            store::save_session_to(temp_dir.path(), &original).expect("save should succeed");

            let change = mark_codex_session_resumed_in(temp_dir.path(), "resume-target", None)
                .expect("mark should succeed");
            let reloaded = store::load_session_from(temp_dir.path(), "resume-target")
                .expect("load should succeed")
                .expect("session should exist");

            assert_eq!(
                (
                    change.is_some(),
                    reloaded.status,
                    reloaded.read_at,
                    reloaded.launched_with_vibe,
                ),
                (
                    expected_change,
                    expected_status,
                    if expected_change {
                        None
                    } else {
                        expected_read_at
                    },
                    true,
                )
            );
        }

        #[rstest]
        #[case::ended(SessionStatus::Ended)]
        #[case::paused(SessionStatus::Paused)]
        fn failed_resume_restores_codex_session(
            temp_dir: TempDir,
            #[case] original_status: SessionStatus,
        ) {
            let original = session(Engine::Codex, original_status);
            let expected = (
                original.status,
                original.read_at,
                original.updated_at,
                original.tmux_info.clone(),
                original.launched_with_vibe,
            );
            store::save_session_to(temp_dir.path(), &original).expect("save should succeed");

            let result =
                run_codex_resume_with_status_in(temp_dir.path(), "resume-target", None, || {
                    Err(anyhow::anyhow!("resume failed"))
                });

            let reloaded = store::load_session_from(temp_dir.path(), "resume-target")
                .expect("load should succeed")
                .expect("session should exist");
            assert_eq!(
                (
                    result.err().map(|error| error.to_string()),
                    (
                        reloaded.status,
                        reloaded.read_at,
                        reloaded.updated_at,
                        reloaded.tmux_info,
                        reloaded.launched_with_vibe,
                    ),
                ),
                (Some("resume failed".to_string()), expected)
            );
        }

        #[rstest]
        #[case::unarchived(None)]
        #[case::unarchive_failed(Some("app-server is unavailable"))]
        fn launches_codex_after_trying_to_unarchive(#[case] failure: Option<&str>) {
            let calls = std::cell::RefCell::new(Vec::new());

            let result = launch_after_unarchive(
                "resume-target",
                |session_id| {
                    calls.borrow_mut().push(format!("unarchive {session_id}"));
                    failure.map_or(Ok(()), |message| Err(anyhow::anyhow!("{message}")))
                },
                || {
                    calls.borrow_mut().push("launch".to_string());
                    Ok(())
                },
            );

            assert_eq!(
                (result.is_ok(), calls.into_inner()),
                (
                    true,
                    vec!["unarchive resume-target".to_string(), "launch".to_string()],
                ),
            );
        }

        #[rstest]
        fn failed_resume_does_not_restore_after_a_hook_update(temp_dir: TempDir) {
            let original = session(Engine::Codex, SessionStatus::Ended);
            store::save_session_to(temp_dir.path(), &original).expect("save should succeed");

            let hook_updated_at = Utc::now();
            let result =
                run_codex_resume_with_status_in(temp_dir.path(), "resume-target", None, || {
                    let mut updated = store::load_session_from(temp_dir.path(), "resume-target")
                        .expect("load should succeed")
                        .expect("session should exist");
                    updated.status = SessionStatus::Running;
                    updated.updated_at = hook_updated_at;
                    store::save_session_to(temp_dir.path(), &updated).expect("save should succeed");
                    Err(anyhow::anyhow!("resume failed"))
                });

            let reloaded = store::load_session_from(temp_dir.path(), "resume-target")
                .expect("load should succeed")
                .expect("session should exist");
            assert_eq!(
                (
                    result.err().map(|error| error.to_string()),
                    reloaded.status,
                    reloaded.updated_at,
                    reloaded.launched_with_vibe,
                ),
                (
                    Some("resume failed".to_string()),
                    SessionStatus::Running,
                    hook_updated_at,
                    true,
                )
            );
        }

        #[rstest]
        fn successful_resume_stores_current_tmux_info(temp_dir: TempDir) {
            let original = session(Engine::Codex, SessionStatus::Ended);
            store::save_session_to(temp_dir.path(), &original).expect("save should succeed");
            store::mark_session_closed_from(temp_dir.path(), "resume-target")
                .expect("close marker should be saved");
            let current_tmux_info = Some(TmuxInfo {
                session_name: "resumed-session".to_string(),
                window_name: "resumed-window".to_string(),
                window_index: 2,
                pane_id: "%9".to_string(),
                socket_path: None,
            });

            let result = run_codex_resume_with_status_in(
                temp_dir.path(),
                "resume-target",
                current_tmux_info.clone(),
                || Ok(()),
            );
            let reloaded = store::load_session_from(temp_dir.path(), "resume-target")
                .expect("load should succeed")
                .expect("session should exist");

            assert_eq!(
                (
                    result.is_ok(),
                    reloaded.status,
                    reloaded.read_at,
                    reloaded.tmux_info,
                    reloaded.launched_with_vibe,
                    store::WatchWebReadStore::open(temp_dir.path())
                        .closed_session_ids()
                        .expect("close markers should load"),
                ),
                (
                    true,
                    SessionStatus::Stopped,
                    None,
                    current_tmux_info,
                    true,
                    std::collections::HashSet::new(),
                )
            );
        }

        #[rstest]
        fn missing_record_is_marked_as_resumed(temp_dir: TempDir) {
            session_metadata::record_codex_resume_metadata_if_needed(
                temp_dir.path(),
                "resume-target",
                Path::new("/tmp/test"),
                Some("root"),
                false,
                None,
            )
            .expect("metadata should be recorded");
            let current_tmux_info = Some(TmuxInfo {
                session_name: "resumed-session".to_string(),
                window_name: "resumed-window".to_string(),
                window_index: 2,
                pane_id: "%9".to_string(),
                socket_path: None,
            });

            let change = mark_codex_session_resumed_in(
                temp_dir.path(),
                "resume-target",
                current_tmux_info.clone(),
            )
            .expect("mark should succeed");
            let reloaded = store::load_session_from(temp_dir.path(), "resume-target")
                .expect("load should succeed")
                .expect("session should exist");

            assert_eq!(
                (
                    change.is_some(),
                    reloaded.status,
                    reloaded.tmux_info,
                    reloaded.ancestor_session_ids,
                ),
                (
                    true,
                    SessionStatus::Stopped,
                    current_tmux_info,
                    vec!["root".to_string()],
                )
            );
        }
    }

    mod codex_resume_exit_tests {
        use std::os::unix::process::ExitStatusExt;

        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::successful_exit(0, Ok(()))]
        #[case::unsuccessful_exit(0x100, Err("codex resume exited with status exit status: 1".to_string()))]
        #[case::killed_by_signal(9, Err("codex resume exited with status signal: 9 (SIGKILL)".to_string()))]
        fn child_exit_records_the_current_pane_binding(
            #[case] raw_status: i32,
            #[case] expected_result: std::result::Result<(), String>,
        ) {
            let mut recorded = Vec::new();
            let result = finish_codex_resume(
                ExitStatus::from_raw(raw_status),
                "thread-original",
                Some("%pane-a"),
                |status, pane_id, fallback_session_id| {
                    recorded.push((
                        status,
                        pane_id.map(str::to_owned),
                        fallback_session_id.map(str::to_owned),
                    ));
                },
            );

            assert_eq!(
                (result.map_err(|error| error.to_string()), recorded,),
                (
                    expected_result,
                    vec![(
                        ExitStatus::from_raw(raw_status),
                        Some("%pane-a".to_string()),
                        Some("thread-original".to_string())
                    )],
                ),
            );
        }
    }

    mod respawn_paused_session_guard_tests {
        use super::*;
        use crate::commands::agent::types::TmuxInfo;
        use chrono::Utc;

        fn session(status: SessionStatus, tmux_info: Option<TmuxInfo>) -> Session {
            Session {
                launch_id: None,
                archived_at: None,
                pr_context: None,
                created_pr_urls: Vec::new(),
                session_id: "guard-test".to_string(),
                work_type: None,
                work_type_pinned: false,
                vibe_enabled: false,
                launched_with_vibe: false,
                child_launch: Default::default(),
                crit_urls: Vec::new(),
                crit_not_waiting_urls: Default::default(),
                web_uis: Vec::new(),
                pending_human_review_ids: Default::default(),
                cwd: std::env::temp_dir(),
                transcript_path: None,
                tty: None,
                tmux_info,
                status,
                created_at: Utc::now(),
                updated_at: Utc::now(),
                last_prompted_at: None,
                last_message: None,
                current_tool: None,
                current_tool_name: None,
                label: None,
                ancestor_session_ids: Vec::new(),
                pending_bg_task_ids: Default::default(),
                pending_agent_task_ids: Default::default(),
                pending_permission_agent_ids: Default::default(),
                status_after_permission: None,
                pending_permission_request_ids: Default::default(),
                read_at: None,
                sweep_signaled: false,
                stop_blocked_by_armyknife: false,
                prompt_id: None,
                agent_status: None,
                agent_status_clear_pending: false,
                engine: Engine::Claude,
                model: None,
                effort: None,
                persistent_skill: None,
            }
        }

        fn some_tmux_info() -> TmuxInfo {
            TmuxInfo {
                session_name: "main".to_string(),
                window_name: "editor".to_string(),
                window_index: 0,
                pane_id: "%0".to_string(),
                socket_path: None,
            }
        }

        // Both cases return before shelling out to tmux, so they are safe to
        // run without a real tmux server.
        #[rstest]
        #[case::no_tmux_info(session(SessionStatus::Paused, None), RespawnError::NoTmuxPane)]
        #[case::not_paused(
            session(SessionStatus::Running, Some(some_tmux_info())),
            RespawnError::NotPaused
        )]
        fn guards(#[case] session: Session, #[case] expected: RespawnError) {
            assert_eq!(respawn_paused_session(&session), Err(expected));
        }

        #[test]
        fn respawn_queries_and_restarts_the_recorded_socket() {
            let socket_path = "/tmp/armyknife-test/private.sock";
            let tmux_info = TmuxInfo {
                session_name: "main".to_string(),
                window_name: "editor".to_string(),
                window_index: 0,
                pane_id: "%0".to_string(),
                socket_path: Some(socket_path.to_string()),
            };
            let session = session(SessionStatus::Paused, Some(tmux_info));
            let pane_command_queries = std::cell::RefCell::new(Vec::new());
            let respawn_calls = std::cell::RefCell::new(Vec::new());

            let result = respawn_paused_session_with(
                &session,
                |socket_path, pane_id| {
                    pane_command_queries
                        .borrow_mut()
                        .push((socket_path.map(str::to_string), pane_id.to_string()));
                    Some("zsh".to_string())
                },
                |socket_path, pane_id, cwd, _command| {
                    respawn_calls.borrow_mut().push((
                        socket_path.map(str::to_string),
                        pane_id.to_string(),
                        cwd.to_path_buf(),
                    ));
                    Ok(())
                },
            );

            assert_eq!(
                (
                    result,
                    pane_command_queries.into_inner(),
                    respawn_calls.into_inner(),
                ),
                (
                    Ok("%0".to_string()),
                    vec![(Some(socket_path.to_string()), "%0".to_string())],
                    vec![(
                        Some(socket_path.to_string()),
                        "%0".to_string(),
                        std::env::temp_dir(),
                    )],
                ),
            );
        }

        #[test]
        fn missing_working_directory_prevents_respawn() {
            let directory = tempfile::tempdir().unwrap();
            let missing_cwd = directory.path().join("missing");
            let mut session = session(SessionStatus::Paused, Some(some_tmux_info()));
            session.cwd = missing_cwd.clone();
            let pane_command_queried = std::cell::Cell::new(false);
            let respawn_called = std::cell::Cell::new(false);

            let result = respawn_paused_session_with(
                &session,
                |_, _| {
                    pane_command_queried.set(true);
                    Some("zsh".to_string())
                },
                |_, _, _, _| {
                    respawn_called.set(true);
                    Ok(())
                },
            );

            assert_eq!(
                (result, pane_command_queried.get(), respawn_called.get(),),
                (
                    Err(RespawnError::WorkingDirectoryUnavailable(missing_cwd)),
                    false,
                    false,
                ),
            );
        }
    }

    #[test]
    fn resume_uses_the_recorded_working_directory() {
        let directory = tempfile::tempdir().unwrap();
        let actual_cwd = std::cell::RefCell::new(None);

        let result = set_session_working_directory(directory.path(), |cwd| {
            *actual_cwd.borrow_mut() = Some(cwd.to_path_buf());
            Ok(())
        });

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                actual_cwd.into_inner()
            ),
            (Ok(()), Some(directory.path().to_path_buf()))
        );
    }

    #[test]
    fn resume_does_not_start_when_the_recorded_working_directory_is_missing() {
        let directory = tempfile::tempdir().unwrap();
        let missing_cwd = directory.path().join("missing");
        let set_current_dir_called = std::cell::Cell::new(false);

        let result = set_session_working_directory(&missing_cwd, |_| {
            set_current_dir_called.set(true);
            Ok(())
        });

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                set_current_dir_called.get(),
            ),
            (
                Err(format!(
                    "Session working directory does not exist: {}",
                    missing_cwd.display()
                )),
                false,
            ),
        );
    }

    #[cfg(unix)]
    #[test]
    fn resume_preserves_the_agent_symlink_path() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("agent-target");
        let link = directory.path().join("claude");
        std::fs::write(&target, "fixture executable").unwrap();
        symlink(&target, &link).unwrap();

        let result = absolute_resume_binary_path(link.clone(), Path::new("/"));

        assert_eq!(result, link);
    }

    #[test]
    fn resume_resolves_relative_agent_paths_from_the_invoking_directory() {
        let relative_path = PathBuf::from("relative/bin/claude");
        let invoking_cwd = Path::new("/invoking/directory");
        let expected_path = invoking_cwd.join(&relative_path);

        let result = absolute_resume_binary_path(relative_path, invoking_cwd);

        assert_eq!(result, expected_path);
    }
}
