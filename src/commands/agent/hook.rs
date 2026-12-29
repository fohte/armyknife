use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use chrono::Utc;
use clap::Args;
use indoc::formatdoc;
use lazy_regex::regex_replace_all;

use self::side_effects::SideEffects;
use super::claude_sessions;
use super::compact_transcript_slim::{
    maybe_schedule_transcript_slim, process_skipped_hook_compact_slim,
};
use super::error::CcError;
use super::failed_stop_notification;
#[cfg(not(test))]
use super::parent_notification;
use super::session_init;
use super::session_status;
use super::store;
use super::types::{
    ChildLaunchPermission, Engine, HookEvent, HookInput, MAIN_THREAD_AGENT_KEY, Session,
    SessionPrContext, SessionStatus, TmuxInfo,
};
use crate::infra::notification::{Notification, NotificationAction};
use crate::infra::process::has_codex_exec_ancestor;
use crate::infra::tmux;
use crate::shared::cache;
use crate::shared::config::Config;
use crate::shared::env_var::{EnvVars, parse_ancestor_session_ids};
use crate::shared::log::short_run_id;

mod agent_status;
mod background_tasks;
mod config_cache;
mod delegated_question;
#[cfg(test)]
mod latest_model_update_tests;
mod pane_binding;
mod pane_takeover;
pub(super) mod permission_notification;
mod permission_request;
mod permission_retry;
mod persistent_skill;
mod process;
mod prompt_id;
mod prompt_skill;
mod self_check;
pub(crate) use self_check::process as process_self_check;
mod session_env;
mod session_lifecycle;
mod session_metadata;
mod session_start;
mod side_effects;
mod stop;
mod title_generation;
mod tmux_cleanup_hooks;
mod transcript_path;
mod unreported_stop;
mod vibe;
mod watch_web;
mod work_type;

pub(crate) use self::persistent_skill::resolve_skill_for_status;

use self::config_cache::{
    HookConfigCache, PersistentSkillSessionHint, cached_hook_config, new_hook_config_cache,
    persistent_skill_session, remember_persistent_skill_session,
};
use self::pane_takeover::bind_session_to_pane;
#[cfg(test)]
use self::process::{
    process_hook_event_impl_with_config_cache,
    process_hook_event_impl_with_instruction_and_config_cache,
};
use self::process::{
    process_hook_event_impl_with_env_and_config_cache, process_hook_event_with_config_cache,
    should_skip_time_only_tool_use_save,
};

/// Delay between retries when waiting for transcript to be updated.
const TRANSCRIPT_RETRY_DELAY: Duration = Duration::from_millis(100);

/// Maximum number of retries when transcript hasn't been updated yet.
const TRANSCRIPT_MAX_RETRIES: u32 = 5;

#[derive(Args, Clone, Debug, PartialEq, Eq)]
pub struct HookArgs {
    /// Hook event name (e.g., user-prompt-submit, stop, stop-failure)
    pub event: String,

    /// Which coding agent CLI fired this hook. Defaults to `claude` so
    /// existing Claude Code hook registrations (which never pass this flag)
    /// keep working unchanged.
    #[arg(long, value_enum, default_value_t = Engine::Claude)]
    pub engine: Engine,
}

/// `CLAUDE_CODE_ENTRYPOINT` value prefix identifying headless invocations
/// (e.g. `claude -p`), as opposed to `cli` for interactive tmux sessions.
const HEADLESS_ENTRYPOINT_PREFIX: &str = "sdk-";

/// Runs the hook command.
/// Reads JSON input from stdin and updates the session state.
pub fn run(args: &HookArgs) -> Result<()> {
    let event = HookEvent::from_str(&args.event)?;

    // Skip hooks when called from armyknife's own claude -p invocations
    // to prevent infinite recursion (hook → claude -p → hook → ...).
    let env_vars = EnvVars::load();
    if env_vars.skip_hooks {
        if env_vars.slim_transcript_on_compact
            && event == HookEvent::SessionStart
            && args.engine == Engine::Claude
        {
            let side_effects = SideEffects::all();
            if let Err(error) = process_skipped_hook_compact_slim(
                event,
                args.engine,
                &env_vars,
                || parse_stdin_json(&read_raw_stdin()?),
                |session_id, path| side_effects.schedule_transcript_slim(session_id, path),
            ) {
                tracing::warn!(
                    event = "agent.transcript.slim.compact_hook_input_failed",
                    error = %error,
                );
            }
        }
        return write_stop_response(args.engine, event, None, &mut io::stdout().lock());
    }

    // Headless runs inherit TMUX_PANE from their parent interactive session;
    // skip them to avoid overwriting the parent's registered session state.
    if is_headless_entrypoint(env::var("CLAUDE_CODE_ENTRYPOINT").ok().as_deref()) {
        return write_stop_response(args.engine, event, None, &mut io::stdout().lock());
    }

    if args.engine == Engine::Codex && has_codex_exec_ancestor(std::process::id()) {
        return write_stop_response(args.engine, event, None, &mut io::stdout().lock());
    }

    let run_id = short_run_id();
    let span = tracing::info_span!("agent.hook", run_id = %run_id, event = %args.event);
    let _entered = span.enter();

    // Read raw stdin first for debug logging
    let raw_stdin = read_raw_stdin()?;

    // Parse JSON from raw stdin
    let log_level = get_log_level();
    let mut input = match parse_stdin_json(&raw_stdin) {
        Ok(input) => {
            // Log successful parse only at debug level
            if log_level == LogLevel::Debug {
                write_hook_log(&raw_stdin, &args.event, true, None);
            }
            input
        }
        Err(e) => {
            // Log parse error at error level or higher
            if log_level.should_log_errors() {
                write_hook_log(&raw_stdin, &args.event, false, Some(&e.to_string()));
            }
            return Err(e);
        }
    };

    input.engine = args.engine;
    let session_id = input.session_id.clone();
    let agent_id = input.agent_id.clone();
    let tool_use_id = input.tool_use_id.clone();
    let transcript_path = input.transcript_path.clone();
    let turn_id = input.turn_id.clone();
    let tool_name = input.tool_name.clone();
    let tool_input = input
        .tool_input
        .as_ref()
        .map(|tool_input| tool_input.raw.clone());
    if let Some((session_id, tool_use_id, transcript_path, receipt_turn_id)) = codex_receipt_context(
        event,
        args.engine,
        &session_id,
        tool_use_id.as_deref(),
        transcript_path.as_deref(),
        turn_id.as_deref(),
    ) && let Err(error) = crate::commands::agent::bg::receipt::acknowledge(
        session_id,
        tool_use_id,
        transcript_path,
        receipt_turn_id,
    ) {
        tracing::warn!(
            event = "agent.bg_auto.receipt_acknowledgement_failed",
            session = %session_id,
            error = %error,
        );
    }
    let config_cache = new_hook_config_cache();
    let result = process_hook_event_with_config_cache(event, input.clone(), config_cache.clone())?;
    let refusal = match result {
        ProcessResult::PromptCancelled => Some("This message was cancelled in watch-web."),
        ProcessResult::PromptResent => Some(super::watch_web::RESEND_NOTICE),
        ProcessResult::SessionSaved
        | ProcessResult::SessionEnded
        | ProcessResult::Skipped
        | ProcessResult::StopBlocked(_) => None,
    };
    if let Some(refusal) = refusal {
        // Exit status 2 makes Claude Code drop this prompt.
        eprintln!("{refusal}");
        crate::shared::run_journal::finish_exit_code(2);
        std::process::exit(2);
    }
    if delegated_question::handle_pre_tool_use(
        event,
        args.engine,
        &session_id,
        tool_name.as_deref(),
        tool_input.as_ref(),
        io::stdout().lock(),
    ) {
        return Ok(());
    }
    if event == HookEvent::SessionStart {
        tmux_cleanup_hooks::configure_for_session_start(&session_id);
    }
    if event == HookEvent::PermissionRequest {
        let sessions_dir = store::sessions_dir()?;
        permission_request::wait_for_request(
            args.engine,
            agent_id.as_deref(),
            &sessions_dir,
            &session_id,
            io::stdout().lock(),
        )?;
        return Ok(());
    }
    if permission_retry::write_allow_if_approved(
        event,
        args.engine,
        &store::sessions_dir()?,
        &session_id,
        tool_name.as_deref(),
        tool_input.as_ref(),
        io::stdout().lock(),
    )? {
        return Ok(());
    }
    let block_reason = match result {
        ProcessResult::StopBlocked(reason) => Some(reason),
        ProcessResult::SessionSaved
        | ProcessResult::SessionEnded
        | ProcessResult::Skipped
        | ProcessResult::PromptCancelled
        | ProcessResult::PromptResent => None,
    };
    let marker = if event == HookEvent::SessionStart && args.engine == Engine::Claude {
        store::watch_web_user_marker(&session_id)?
    } else {
        None
    };
    let base_context = if event == HookEvent::SessionStart {
        session_start::session_start_context(marker.as_deref())
    } else {
        String::new()
    };
    let persistent_context = match persistent_skill_session(&config_cache) {
        Some(session_hint)
            if should_prepare_persistent_skill_context(
                event,
                &input,
                &session_hint,
                |work_type, cwd| {
                    super::work_types::resolve_for_session(cached_hook_config(&config_cache), cwd)
                        .get(work_type)
                        .is_some_and(|config| config.persistent)
                },
            ) =>
        {
            persistent_skill::prepare_hook_context(event, &input, &base_context, &config_cache)?
        }
        _ => None,
    };
    let hook_context = if event == HookEvent::SessionStart {
        Some(persistent_context.as_deref().unwrap_or(&base_context))
    } else {
        persistent_context.as_deref()
    };
    session_start::write_hook_response(
        event,
        args.engine,
        block_reason.as_deref(),
        marker.as_deref(),
        hook_context,
        &mut io::stdout().lock(),
    )
}

fn codex_receipt_context<'a>(
    event: HookEvent,
    engine: Engine,
    session_id: &'a str,
    tool_use_id: Option<&'a str>,
    transcript_path: Option<&'a Path>,
    turn_id: Option<&'a str>,
) -> Option<(&'a str, &'a str, Option<&'a Path>, &'a str)> {
    if event != HookEvent::PostToolUse || engine != Engine::Codex {
        return None;
    }
    Some((session_id, tool_use_id?, transcript_path, turn_id?))
}

fn should_prepare_persistent_skill_context(
    event: HookEvent,
    input: &HookInput,
    session_hint: &PersistentSkillSessionHint,
    is_persistent_work_type: impl FnOnce(&str, &Path) -> bool,
) -> bool {
    if input.engine != Engine::Claude
        || input.agent_id.is_some()
        || !matches!(
            event,
            HookEvent::SessionStart | HookEvent::UserPromptSubmit | HookEvent::PostToolUse
        )
    {
        return false;
    }
    if session_hint.has_persistent_skill_state {
        return true;
    }
    let Some(work_type) = session_hint.work_type.as_deref() else {
        return false;
    };

    is_persistent_work_type(work_type, &session_hint.cwd)
}

fn write_stop_response(
    engine: Engine,
    event: HookEvent,
    block_reason: Option<&str>,
    output: impl Write,
) -> Result<()> {
    if event == HookEvent::SessionStart && engine == Engine::Claude {
        return session_start::write_without_instruction(output);
    }
    stop::write_response(engine, event, block_reason, output)
}

/// Result of processing a hook event.
#[derive(Debug, PartialEq, Eq)]
enum ProcessResult {
    /// Session was created or updated
    SessionSaved,
    /// A session-end event was processed.
    SessionEnded,
    /// Event was skipped (e.g., resume session-start)
    Skipped,
    /// The prompt was cancelled in watch-web before the agent read it.
    PromptCancelled,
    /// The prompt was refused after being sent again, so that Claude Code starts a turn for it.
    PromptResent,
    /// Stop was blocked because the agent must report its reason for stopping.
    StopBlocked(String),
}

/// Records the exit of a Codex session's CLI process.
pub fn codex_process_exited(session_id: &str, status: ExitStatus) -> Result<()> {
    session_lifecycle::codex_process_exited(session_id, status)
}

/// Marks a Codex session ended after an explicit close or thread takeover.
pub fn end_codex_session(session_id: &str) -> Result<()> {
    session_lifecycle::end_codex_session(session_id)
}

/// Marks a session ended after an explicit `a agent close` operation.
pub(super) fn mark_session_ended_after_close(session_id: &str) -> Result<()> {
    session_lifecycle::mark_session_ended_after_close(session_id)
}

pub(super) fn mark_session_ended_after_close_if_unchanged(
    expected_session: &Session,
    recheck_pending_work: bool,
) -> Result<bool> {
    session_lifecycle::mark_session_ended_after_close_if_unchanged(
        expected_session,
        recheck_pending_work,
    )
}

/// Binds the pane of a manually launched Codex, ahead of its hooks.
pub(super) fn bind_codex_thread_to_pane(pane_id: &str, thread_id: &str) -> Result<()> {
    bind_session_to_pane(
        &store::sessions_dir()?,
        pane_id,
        thread_id,
        &SideEffects::all(),
    );
    Ok(())
}

fn session_needs_pane_binding(sessions_dir: &Path, session_id: &str) -> Result<bool> {
    Ok(store::load_session_from(sessions_dir, session_id)?
        .is_none_or(|session| session.tmux_info.is_none()))
}

fn new_session_record(
    input: &HookInput,
    env: &EnvVars,
    now: chrono::DateTime<Utc>,
    pr_context: Option<SessionPrContext>,
    work_type_pinned: bool,
    tmux_info: Option<TmuxInfo>,
    status: SessionStatus,
) -> Session {
    let ancestor_session_ids = env
        .ancestor_session_ids
        .as_ref()
        .map(|s| parse_ancestor_session_ids(s))
        .unwrap_or_default();

    Session {
        launch_id: env.session_launch_id.clone(),
        archived_at: None,
        pr_context,
        created_pr_urls: Vec::new(),
        session_id: input.session_id.clone(),
        work_type: env.session_work_type.clone(),
        // A new ID in a pane that already tracked a session is a restart or
        // `/clear`; it must not inherit that launch's kind pin.
        work_type_pinned,
        vibe_enabled: false,
        launched_with_vibe: env.session_vibe_launch,
        crit_urls: Vec::new(),
        crit_not_waiting_urls: Default::default(),
        web_uis: Vec::new(),
        pending_human_review_ids: Default::default(),
        cwd: input.cwd.clone(),
        transcript_path: transcript_path::for_hook(
            input.engine,
            input.agent_id.as_deref(),
            input.transcript_path.as_deref(),
            None,
        ),
        tty: None,
        tmux_info,
        status,
        created_at: now,
        updated_at: now,
        last_prompted_at: None,
        last_message: None,
        current_tool: None,
        current_tool_name: None,
        label: env.session_label.clone(),
        child_launch: ChildLaunchPermission::from_env(env.session_child_launch.as_deref()),
        ancestor_session_ids,
        pending_bg_task_ids: BTreeSet::new(),
        pending_agent_task_ids: BTreeSet::new(),
        pending_permission_agent_ids: BTreeSet::new(),
        status_after_permission: None,
        pending_permission_request_ids: Default::default(),
        read_at: (status == SessionStatus::Stopped).then_some(now),
        sweep_signaled: false,
        stop_blocked_by_armyknife: false,
        prompt_id: None,
        agent_status: None,
        agent_status_clear_pending: false,
        engine: input.engine,
        model: None,
        effort: None,
        persistent_skill: None,
    }
}

fn tmux_info_from_pane(
    pane_info: Option<&tmux::PaneInfo>,
    side_effects: &SideEffects,
) -> Result<Option<TmuxInfo>> {
    pane_info
        .map(|info| {
            Ok(TmuxInfo {
                session_name: info.session_name.clone(),
                window_name: info.window_name.clone(),
                window_index: info.window_index,
                pane_id: info.pane_id.clone(),
                socket_path: side_effects.current_tmux_socket_path()?,
            })
        })
        .transpose()
}

fn ensure_watch_web_user_marker(
    session_lock: &store::SessionLock,
    event: HookEvent,
    engine: Engine,
) -> Result<()> {
    if event == HookEvent::SessionStart && engine == Engine::Claude {
        session_lock.ensure_watch_web_user_marker()?;
    }
    Ok(())
}

fn startup_metadata_for_resume(sessions_dir: &Path, input: &HookInput) -> Result<Option<Session>> {
    if input.engine != Engine::Claude || input.source.as_deref() != Some("resume") {
        return Ok(None);
    }
    let Some(transcript_path) = input.transcript_path.as_deref() else {
        return Ok(None);
    };

    Ok(store::list_all_sessions_from(sessions_dir)?
        .into_iter()
        .find(|session| {
            session.session_id != input.session_id
                && session.engine == Engine::Claude
                && session.status == SessionStatus::Ended
                && session.tmux_info.is_none()
                && session.cwd.as_path() == input.cwd.as_path()
                && session.transcript_path.as_deref() == Some(transcript_path)
                && (session.model.is_some()
                    || session.effort.is_some()
                    || session.work_type.is_some()
                    || session.work_type_pinned)
        }))
}

/// Internal implementation that returns ProcessResult for testing.
/// Accepts sessions_dir as a parameter to allow testing with temporary directories.
#[cfg(test)]
fn process_hook_event_impl(
    event: HookEvent,
    input: HookInput,
    sessions_dir: &Path,
    side_effects: &SideEffects,
) -> Result<ProcessResult> {
    process_hook_event_impl_with_config_cache(
        event,
        input,
        sessions_dir,
        side_effects,
        new_hook_config_cache(),
    )
}

#[cfg(test)]
fn process_hook_event_impl_with_instruction(
    event: HookEvent,
    input: HookInput,
    sessions_dir: &Path,
    side_effects: &SideEffects,
    stop_hook_instruction: Option<&str>,
) -> Result<ProcessResult> {
    process_hook_event_impl_with_instruction_and_config_cache(
        event,
        input,
        sessions_dir,
        side_effects,
        stop_hook_instruction,
        new_hook_config_cache(),
    )
}

fn process_hook_event_impl_with_env(
    event: HookEvent,
    input: HookInput,
    sessions_dir: &Path,
    side_effects: &SideEffects,
    stop_hook_instruction: Option<&str>,
    env: EnvVars,
) -> Result<ProcessResult> {
    process_hook_event_impl_with_env_and_config_cache(
        event,
        input,
        sessions_dir,
        side_effects,
        stop_hook_instruction,
        env,
        new_hook_config_cache(),
    )
}

#[cfg(test)]
fn process_hook_event_impl_with_env_and_parent_notification(
    event: HookEvent,
    input: HookInput,
    sessions_dir: &Path,
    side_effects: &SideEffects,
    stop_hook_instruction: Option<&str>,
    env: EnvVars,
    notify_parent: impl FnMut(HookEvent, &Session, &HookInput, &Path) -> Result<()>,
) -> Result<ProcessResult> {
    process_hook_event_impl_with_env_and_parent_notification_with_config_cache(
        HookEventProcessingContext {
            event,
            input,
            sessions_dir,
            side_effects,
            stop_hook_instruction,
            env,
            config_cache: new_hook_config_cache(),
        },
        notify_parent,
    )
}

struct HookEventProcessingContext<'a> {
    event: HookEvent,
    input: HookInput,
    sessions_dir: &'a Path,
    side_effects: &'a SideEffects,
    stop_hook_instruction: Option<&'a str>,
    env: EnvVars,
    config_cache: HookConfigCache,
}

fn process_hook_event_impl_with_env_and_parent_notification_with_config_cache(
    context: HookEventProcessingContext<'_>,
    mut notify_parent: impl FnMut(HookEvent, &Session, &HookInput, &Path) -> Result<()>,
) -> Result<ProcessResult> {
    let HookEventProcessingContext {
        event,
        input,
        sessions_dir,
        side_effects,
        stop_hook_instruction,
        env,
        config_cache,
    } = context;
    // Before anything else: a refused prompt must leave the session and pane untouched.
    if event == HookEvent::UserPromptSubmit
        && let Some(refused) = watch_web::refuse_prompt(
            sessions_dir,
            &input,
            side_effects.prompt_resender.as_deref(),
        )
    {
        return Ok(refused);
    }
    session_env::refresh(input.engine, &input.session_id);

    // Claude's SessionEnd can confirm termination; Codex's hook does not
    // because the app-server also fires it during daemon shutdown.
    if event == HookEvent::SessionEnd {
        // When the session record is gone the pane_id is unrecoverable
        // (hook input only carries session_id), so we silently drop the
        // SessionEnd. The pane option is keyed off the pane's bound
        // session_id and will be reconciled the next time that pane fires
        // a hook for the new session.
        if let Some(session) = store::load_session_from(sessions_dir, &input.session_id)? {
            if session.engine == Engine::Codex {
                session_lifecycle::codex_session_end_hook_in(
                    &input.session_id,
                    sessions_dir,
                    side_effects,
                )?;
            } else {
                session_lifecycle::claude_session_end_hook_in(
                    &session,
                    input.reason.as_deref(),
                    sessions_dir,
                    side_effects,
                )?;
            }
        }
        return Ok(ProcessResult::SessionEnded);
    }

    let startup_metadata = startup_metadata_for_resume(sessions_dir, &input)?;

    // Pane lookup stays per event because `Session::tmux_info` follows pane changes.
    // Unavailable ancestry is not cached so a transient process lookup can recover.
    let is_session_start = event == HookEvent::SessionStart;
    let (mut stored_session, cached_has_parent_agent) = if is_session_start {
        (None, None)
    } else {
        store::load_hook_session_state_from(sessions_dir, &input.session_id)?
    };
    let pane_resolution =
        side_effects.resolve_pane(&input, is_session_start, cached_has_parent_agent);
    let pane_info = pane_resolution.pane_info;
    if is_session_start {
        store::set_has_parent_agent_process_from(
            sessions_dir,
            &input.session_id,
            pane_resolution.has_parent_agent,
        )?;
    } else if cached_has_parent_agent.is_none()
        && let Some(has_parent_agent) = pane_resolution.has_parent_agent
    {
        store::set_has_parent_agent_process_from(
            sessions_dir,
            &input.session_id,
            Some(has_parent_agent),
        )?;
    }

    // A `claude -c` resume can emit startup for a temporary ID; watch-web's
    // launch ID identifies a new session that can be bound before its first prompt.
    if event == HookEvent::SessionStart {
        // Export session ID to CLAUDE_ENV_FILE so that subsequent Bash commands
        // (e.g., `a agent new`) can automatically discover the parent session ID.
        // This must run for ALL SessionStart events (including "startup") because
        // CLAUDE_ENV_FILE is only writable during SessionStart hooks.
        export_session_id_to_env_file(&input.session_id);

        // Startup can carry the only model value before a session row exists.
        if input.source.as_deref() == Some("startup") {
            let is_watch_web_launch = env.session_launch_id.is_some();
            let initialized = session_init::load_or_capture(
                sessions_dir,
                &input.session_id,
                &input.cwd,
                |cwd| {
                    let mut model = None;
                    let mut effort = None;
                    let transcript_path = transcript_path::for_hook(
                        input.engine,
                        input.agent_id.as_deref(),
                        input.transcript_path.as_deref(),
                        None,
                    );
                    let metadata_update =
                        session_metadata::collect(event, &input, None, transcript_path.as_deref());
                    if !metadata_update.apply(&mut model, &mut effort) && !is_watch_web_launch {
                        return None;
                    }

                    let pr_context = side_effects
                        .capture_pr_context
                        .as_ref()
                        .and_then(|capture| capture(cwd));
                    let work_type_pinned = env.session_work_type.is_some()
                        && input.source.as_deref() != Some("clear")
                        && pane_info.as_ref().is_none_or(|info| {
                            !pane_binding::has_other_session_on_pane(
                                sessions_dir,
                                &input.session_id,
                                &info.pane_id,
                            )
                        });
                    Some((model, effort, pr_context, work_type_pinned))
                },
            )?;
            let session_lock = initialized.lock;
            if let Some(mut existing_session) = initialized.existing_session {
                let pending_tasks_cleared = session_start::clear_pending_tasks_for_new_process(
                    &mut existing_session,
                    input.engine,
                    input.source.as_deref(),
                );
                let transcript_path = transcript_path::for_hook(
                    input.engine,
                    input.agent_id.as_deref(),
                    input.transcript_path.as_deref(),
                    existing_session.transcript_path.as_deref(),
                );
                let metadata_update = session_metadata::collect(
                    event,
                    &input,
                    existing_session.model.as_deref(),
                    transcript_path.as_deref(),
                );
                let metadata_changed = metadata_update
                    .apply(&mut existing_session.model, &mut existing_session.effort);
                ensure_watch_web_user_marker(&session_lock, event, input.engine)?;
                if metadata_changed || pending_tasks_cleared {
                    existing_session.updated_at = Utc::now();
                    session_lock.save(&existing_session)?;
                }
                remember_persistent_skill_session(&config_cache, &existing_session);
                drop(session_lock);
                watch_web::claim_launch_prompt(sessions_dir, &existing_session);
                return Ok(ProcessResult::Skipped);
            }

            let Some((model, effort, pr_context, work_type_pinned)) =
                initialized.captured.flatten()
            else {
                ensure_watch_web_user_marker(&session_lock, event, input.engine)?;
                drop(session_lock);
                return Ok(ProcessResult::Skipped);
            };
            let tmux_info = if is_watch_web_launch {
                if let Some(pane_info) = pane_info.as_ref() {
                    bind_session_to_pane(
                        sessions_dir,
                        &pane_info.pane_id,
                        &input.session_id,
                        side_effects,
                    );
                }
                tmux_info_from_pane(pane_info.as_ref(), side_effects)?
            } else {
                None
            };
            let now = Utc::now();
            let mut session = new_session_record(
                &input,
                &env,
                now,
                pr_context,
                work_type_pinned,
                tmux_info,
                if is_watch_web_launch {
                    SessionStatus::initial_watch_web_launch(env.session_has_initial_prompt)
                } else {
                    SessionStatus::Ended
                },
            );
            if env.session_has_initial_prompt == Some(true) {
                session.last_prompted_at = Some(now);
            }
            session.model = model;
            session.effort = effort;
            ensure_watch_web_user_marker(&session_lock, event, input.engine)?;
            session_lock.save(&session)?;
            remember_persistent_skill_session(&config_cache, &session);
            drop(session_lock);
            watch_web::claim_launch_prompt(sessions_dir, &session);
            return Ok(ProcessResult::SessionSaved);
        }

        if let Some(pane_info) = pane_info.as_ref() {
            bind_session_to_pane(
                sessions_dir,
                &pane_info.pane_id,
                &input.session_id,
                side_effects,
            );
        }
    }

    // Set pane option on UserPromptSubmit for new sessions.
    // When `claude` is started without `-c`, only SessionStart(startup) fires,
    // which skips setting the pane option to avoid wrong session_id on resume.
    // UserPromptSubmit is the earliest subsequent event where we can set it.
    // Skip once the session is bound: pane option and eviction only need to run
    // at pane handover. The launcher may create the record before this hook to
    // preserve metadata that is unavailable inside the shared daemon.
    if event == HookEvent::UserPromptSubmit
        && session_needs_pane_binding(sessions_dir, &input.session_id)?
        && let Some(pane_info) = pane_info.as_ref()
    {
        bind_session_to_pane(
            sessions_dir,
            &pane_info.pane_id,
            &input.session_id,
            side_effects,
        );
    }

    let tmux_info = tmux_info_from_pane(pane_info.as_ref(), side_effects)?;

    let mut status = determine_status(event, &input);
    let may_contain_work_type = work_type::may_contain_work_type(event, &input);

    // Load existing session or create new one. The lock is held across the
    // load-mutate-save round trip below (see `store::SessionLock`) so a
    // concurrent hook process for the same session_id -- e.g. a sibling
    // subagent's own event firing at the same time -- cannot silently lose
    // this event's mutations, including a just-inserted
    // `pending_permission_agent_ids` entry. `last_message` is deliberately
    // saved separately, after this lock is released -- see the comment at
    // its update below.
    let now = Utc::now();
    if is_session_start {
        stored_session = store::load_session_from(sessions_dir, &input.session_id)?;
    }
    let current_model = stored_session
        .as_ref()
        .and_then(|session| session.model.as_deref());
    let transcript_path = transcript_path::for_hook(
        input.engine,
        input.agent_id.as_deref(),
        input.transcript_path.as_deref(),
        stored_session
            .as_ref()
            .and_then(|session| session.transcript_path.as_deref()),
    );
    let metadata_update =
        session_metadata::collect(event, &input, current_model, transcript_path.as_deref());
    let initialized =
        session_init::load_or_capture(sessions_dir, &input.session_id, &input.cwd, |cwd| {
            let pr_context = side_effects
                .capture_pr_context
                .as_ref()
                .and_then(|capture| capture(cwd));
            let work_type_pinned = env.session_work_type.is_some()
                && input.source.as_deref() != Some("clear")
                && tmux_info.as_ref().is_none_or(|info| {
                    !pane_binding::has_other_session_on_pane(
                        sessions_dir,
                        &input.session_id,
                        &info.pane_id,
                    )
                });
            (pr_context, work_type_pinned)
        })?;
    let session_lock = initialized.lock;
    let existing_session = initialized.existing_session;
    let saved_session = existing_session.clone();
    let (pr_context, work_type_pinned) = initialized.captured.unwrap_or_default();
    let mut session = existing_session.unwrap_or_else(|| {
        new_session_record(
            &input,
            &env,
            now,
            pr_context,
            work_type_pinned,
            tmux_info.clone(),
            status.unwrap_or(SessionStatus::Running),
        )
    });
    if !prompt_id::record(&mut session, event, &input) {
        return Ok(ProcessResult::Skipped);
    }
    session.restore_from_archive();
    let is_notification_turn = event == HookEvent::UserPromptSubmit
        && input.agent_id.is_none()
        && super::peer_message::is_notification_prompt(input.prompt.as_deref());
    if event == HookEvent::UserPromptSubmit
        && input.agent_id.is_none()
        && !is_notification_turn
        && !session_lock.consume_pending_initial_prompt()?
    {
        session.last_prompted_at = Some(now);
    }
    if let Some(startup_metadata) = &startup_metadata {
        if session.model.is_none() {
            session.model.clone_from(&startup_metadata.model);
        }
        if session.effort.is_none() {
            session.effort.clone_from(&startup_metadata.effort);
        }
        if session.work_type.is_none() {
            session.work_type.clone_from(&startup_metadata.work_type);
            session.work_type_pinned = startup_metadata.work_type_pinned;
        }
    }
    let was_waiting_for_input = session.status == SessionStatus::WaitingInput;
    let had_pending_permission_requests = session.has_pending_permission_requests();
    let was_asking_user = session.is_current_tool_named("AskUserQuestion")
        || (input.engine == Engine::Codex
            && session.is_current_tool_named("request_user_input_async"));

    let work_type_config = (may_contain_work_type || session.work_type.is_some())
        .then(|| cached_hook_config(&config_cache));
    let effective_work_types = work_type_config
        .as_ref()
        .map(|config| super::work_types::resolve_for_session(config, &session.cwd));

    // Update session fields
    session.updated_at = now;
    if event == HookEvent::SessionStart {
        session_start::clear_pending_tasks_for_new_process(
            &mut session,
            input.engine,
            input.source.as_deref(),
        );
    }

    // Any hook event other than SessionEnd means the process is still
    // responding, so a pending sweep signal (see `Session::sweep_signaled`)
    // is no longer relevant -- clear it so a later SessionEnd isn't
    // mistaken for the confirmation of that earlier signal.
    let was_sweep_signaled = std::mem::take(&mut session.sweep_signaled);

    if event == HookEvent::UserPromptSubmit {
        session.stop_blocked_by_armyknife = false;
    }

    agent_status::update(&mut session, event, &input, is_notification_turn);

    // Track per-agent permission-request waits. Each concurrently running
    // agent (main thread or subagent) gets its own key in
    // `pending_permission_agent_ids`, so one agent stuck on a permission
    // prompt isn't cleared by an unrelated event from a sibling agent.
    // `PermissionRequest` inserts the firing agent's key; every other event
    // except `Notification` removes it, since the engine resolves a prompt
    // -- approved or denied -- before that agent fires any further event.
    // `Notification` is skipped because
    // `Notification(permission_prompt)` is a status-only event for the same
    // prompt and would otherwise immediately remove the key it just inserted.
    let permission_agent_key = input
        .agent_id
        .clone()
        .unwrap_or_else(|| MAIN_THREAD_AGENT_KEY.to_string());
    let previous_permission_request_ids = session
        .pending_permission_request_ids
        .values()
        .cloned()
        .collect::<BTreeSet<_>>();
    match event {
        HookEvent::PermissionRequest => {
            session
                .pending_permission_agent_ids
                .insert(permission_agent_key.clone());
            session.pending_permission_request_ids.insert(
                permission_agent_key.clone(),
                uuid::Uuid::new_v4().to_string(),
            );
        }
        HookEvent::Notification => {}
        _ => {
            session
                .pending_permission_agent_ids
                .remove(&permission_agent_key);
            session
                .pending_permission_request_ids
                .remove(&permission_agent_key);
        }
    }

    // Refresh in-flight background tasks (Bash bg shells and Task-tool
    // subagents) from Claude Code's task events. Only Stop carries a registry
    // snapshot; other events patch the sets in between. The
    // immediately-following Stop after a launch fires
    // synthetically -- Claude moves on as soon as the task is spawned, not
    // when it finishes -- so a non-empty set here means "the user is still
    // mid-task even though Claude's main loop went idle":
    //
    // - With pending work, `display_status` reports `WaitingInput` when a
    //   crit URL is linked and `Background` otherwise, so
    //   `agent list` / `agent watch` / tmux don't show the session as idle.
    // - `auto_compact` skips the synthetic Stop while any id is pending.
    // - `sweep` does not SIGTERM the session while any id is pending
    //   (otherwise a long-running task gets killed mid-flight).
    if event == HookEvent::Stop {
        session.pending_bg_task_ids = input.pending_bg_task_ids();
        session.pending_agent_task_ids = input.pending_agent_task_ids();
        // `a agent bg run` tasks live in armyknife's registry and aren't
        // included in Claude Code's `background_tasks` input.
        if side_effects.track_bg_run_tasks {
            session_status::include_pending_status_for_stop(&mut session);
        }

        // Drop permission waits for subagents no longer in Claude Code's
        // task registry. A subagent whose permission request was denied
        // exits without firing any further hook event, so its key would
        // otherwise never be removed by the match above. This runs
        // unconditionally, even when no subagent is currently in flight --
        // gating it on a non-empty registry would leave a stale key stuck
        // forever once every subagent has finished.
        let live_agent_ids = session.pending_agent_task_ids.clone();
        session
            .pending_permission_agent_ids
            .retain(|key| key == MAIN_THREAD_AGENT_KEY || live_agent_ids.contains(key));
        session
            .pending_permission_request_ids
            .retain(|key, _| key == MAIN_THREAD_AGENT_KEY || live_agent_ids.contains(key));
    } else if event == HookEvent::PostToolUse {
        background_tasks::record_tool_result(&mut session, &input);
    } else if matches!(event, HookEvent::StopFailure | HookEvent::Interrupt) {
        background_tasks::drop_finished_tasks(&mut session, &input);
    }
    let active_permission_request_ids = session
        .pending_permission_request_ids
        .values()
        .cloned()
        .collect::<BTreeSet<_>>();
    let ran_tool = match (&input.tool_name, &input.tool_input) {
        (Some(tool_name), Some(tool_input)) if event == HookEvent::PostToolUse => {
            Some(store::RanTool {
                agent_key: &permission_agent_key,
                tool_name,
                tool_input: &tool_input.raw,
            })
        }
        _ => None,
    };
    for request_id in previous_permission_request_ids.difference(&active_permission_request_ids) {
        session_lock.close_permission_request(request_id, ran_tool.as_ref())?;
    }

    let has_pending_agent_requests =
        event == HookEvent::Stop && session_lock.has_pending_agent_requests()?;
    let stop_block_reason = (event == HookEvent::Stop)
        .then(|| {
            stop::block_reason_for_hook(
                &input,
                &session,
                was_waiting_for_input,
                was_asking_user,
                has_pending_agent_requests,
                stop_hook_instruction,
            )
        })
        .flatten();
    let preserve_last_message =
        stop::preserve_last_message_after_block(&mut session, event, stop_block_reason.is_some());
    if stop_block_reason.is_some() && status.is_some() {
        status = Some(SessionStatus::Running);
    }

    // Preserve Paused during SIGTERM shutdown: when sweep SIGTERMs a stopped
    // Claude, its shutdown may fire Stop hooks that would overwrite Paused →
    // Stopped, and then SessionEnd would see that status instead of Paused.
    // However, when the user resumes (SessionStart(resume) → Stopped, same
    // value a Stop hook would produce), the status must still transition out
    // of Paused so the TUI shows the session as active and `a agent sweep` can
    // re-arm its idle timeout. Excluding SessionStart here is what
    // distinguishes "sweep's own shutdown Stop" from "the user resumed".
    let previous_status = session.status_behind_permission_wait();
    let keep_paused = previous_status == SessionStatus::Paused
        && event != HookEvent::SessionStart
        && matches!(status, Some(SessionStatus::Stopped | SessionStatus::Ended));
    // Claude's idle_prompt notification can follow a failed API turn without
    // indicating that the user has resumed the session.
    let keep_failed_after_idle_prompt = previous_status == SessionStatus::Failed
        && event == HookEvent::Notification
        && input.notification_type.as_deref() == Some("idle_prompt");
    // `a agent close` can end a Codex session while its process keeps running,
    // so later passive hooks must not revive it.
    let explicitly_reactivated = event == HookEvent::UserPromptSubmit
        || (event == HookEvent::SessionStart
            && matches!(input.source.as_deref(), Some("resume" | "clear" | "fork")));
    let keep_ended = session.engine == Engine::Codex
        && previous_status == SessionStatus::Ended
        && !explicitly_reactivated;
    if !keep_paused && !keep_failed_after_idle_prompt && !keep_ended {
        match status {
            // A failed turn is reported even while a permission request is pending.
            Some(SessionStatus::Failed) => session.status = SessionStatus::Failed,
            Some(SessionStatus::WaitingInput) => {
                // The main thread asks for permission only while its turn is running.
                let main_thread_asks =
                    event == HookEvent::PermissionRequest && input.agent_id.is_none();
                session.wait_for_input(if main_thread_asks {
                    SessionStatus::Running
                } else {
                    previous_status
                });
            }
            // `Stop`, or a resume, which surfaces the session as unread again.
            Some(SessionStatus::Stopped)
                if !matches!(event, HookEvent::Notification | HookEvent::Interrupt) =>
            {
                session.complete_turn();
            }
            // `Interrupt`, or `idle_prompt` for a turn that never reached `Stop`.
            Some(SessionStatus::Stopped) if previous_status != SessionStatus::Stopped => {
                session.interrupt_turn();
            }
            Some(status) => session.set_turn_status(status),
            None if event != HookEvent::PermissionDenied && had_pending_permission_requests => {
                session.finish_permission_wait();
            }
            None => {}
        }
    }

    // Update tmux info if available
    if tmux_info.is_some() {
        session.tmux_info = tmux_info;
    }
    session.transcript_path = transcript_path::for_hook(
        input.engine,
        input.agent_id.as_deref(),
        input.transcript_path.as_deref(),
        session.transcript_path.as_deref(),
    );
    metadata_update.apply(&mut session.model, &mut session.effort);

    let preserve_main_permission_tool = input.agent_id.is_some()
        && session
            .pending_permission_agent_ids
            .contains(MAIN_THREAD_AGENT_KEY);
    if !preserve_main_permission_tool {
        session.current_tool = match event {
            HookEvent::PreToolUse => format_current_tool(&input),
            HookEvent::PermissionRequest if input.agent_id.is_none() => format_current_tool(&input),
            HookEvent::PostToolUse
            | HookEvent::Stop
            | HookEvent::StopFailure
            | HookEvent::Interrupt => None,
            _ => session.current_tool,
        };
        session.current_tool_name = match event {
            HookEvent::PreToolUse | HookEvent::PermissionRequest => {
                input.tool_name.clone().or(session.current_tool_name)
            }
            HookEvent::PostToolUse
            | HookEvent::Stop
            | HookEvent::StopFailure
            | HookEvent::Interrupt => None,
            _ => session.current_tool_name,
        };
    }

    if let Some(work_types) = &effective_work_types {
        work_type::update_session_work_type(&mut session, event, &input, work_types);
    }
    let vibe_setting_requested = vibe::enable_on_prompt_submit(event, &input, &mut session);

    // Commit before transcript and tmux work so they do not hold SQLite's
    // database-wide writer lock. `sync_tmux` also reloads this session.
    ensure_watch_web_user_marker(&session_lock, event, input.engine)?;
    if event == HookEvent::PermissionRequest
        && let Some(request_id) = session
            .pending_permission_request_ids
            .get(&permission_agent_key)
    {
        let tool_input = input
            .tool_input
            .as_ref()
            .map(|tool_input| &tool_input.raw)
            .cloned()
            .unwrap_or_else(|| serde_json::json!({}));
        if input.engine == Engine::Claude
            || (input.tool_name.is_some() && input.tool_input.is_some())
        {
            session_lock.register_permission_request(
                &permission_agent_key,
                request_id,
                input.tool_name.as_deref(),
                &tool_input,
            )?;
        }
    }
    if session.engine == Engine::Claude && input.agent_id.is_none() {
        let compacting = match event {
            HookEvent::PreCompact => Some(true),
            HookEvent::PreToolUse
            | HookEvent::PostToolUse
            | HookEvent::PermissionRequest
            | HookEvent::Stop
            | HookEvent::StopFailure
            | HookEvent::Interrupt => Some(false),
            HookEvent::SessionStart
                if matches!(input.source.as_deref(), Some("compact" | "resume")) =>
            {
                Some(false)
            }
            _ => None,
        };
        if let Some(compacting) = compacting {
            session_lock.queue_watch_web_compacting(compacting);
        }
    }

    if event == HookEvent::SessionStart && input.agent_id.is_none() {
        session_lock.record_watch_web_session_start(input.source.as_deref() != Some("compact"))?;
    }
    if event == HookEvent::UserPromptSubmit && input.agent_id.is_none() {
        session_lock.clear_watch_web_until_done_needs_action()?;
    }

    if vibe_setting_requested {
        session_lock.save_vibe_setting(&session)?;
    } else {
        if (matches!(event, HookEvent::Stop | HookEvent::StopFailure)
            || (event == HookEvent::PermissionRequest
                && input.tool_name.as_deref() == Some("AskUserQuestion")))
            && input.agent_id.is_none()
            && session.status != SessionStatus::Paused
        {
            session_lock.record_agent_response_at(now)?;
        }
        // A `Stop` from a process being shut down is not a response from the resumed model.
        if event == HookEvent::Stop
            && input.agent_id.is_none()
            && session.status != SessionStatus::Paused
            && !was_sweep_signaled
        {
            session_lock.complete_latest_model_update()?;
        }
        if should_skip_time_only_tool_use_save(event, saved_session.as_ref(), &session, now) {
            session_lock.save_without_session_write(&session)?;
        } else {
            session_lock.save(&session)?;
        }
    }
    remember_persistent_skill_session(&config_cache, &session);
    drop(session_lock);

    if event == HookEvent::UserPromptSubmit && input.agent_id.is_none() {
        watch_web::answer_waiting_messages(
            sessions_dir,
            &input,
            side_effects.prompt_resender.as_deref(),
        );
    }

    if event == HookEvent::SessionStart && input.source.as_deref() == Some("resume") {
        store::clear_session_closed_from(sessions_dir, &session.session_id)?;
    }

    if event == HookEvent::PermissionDenied && input.engine == Engine::Claude {
        let tool_input = input
            .tool_input
            .as_ref()
            .map(|tool_input| tool_input.raw.clone())
            .unwrap_or_else(|| serde_json::json!({}));
        store::add_permission_denied_from(
            sessions_dir,
            &session.session_id,
            input.tool_use_id.as_deref(),
            input.tool_name.as_deref().unwrap_or("Unknown tool"),
            &tool_input,
            input.reason.as_deref(),
        )?;
    }

    if event == HookEvent::PostToolUse
        && let (Some(tool_name), Some(tool_input)) = (
            input.tool_name.as_deref(),
            input.tool_input.as_ref().map(|tool_input| &tool_input.raw),
        )
    {
        store::resolve_matching_unclassified_permission_denials_from(
            sessions_dir,
            &session.session_id,
            tool_name,
            tool_input,
            store::PermissionDeniedResolution::Approved,
        )?;
    }

    if let Some(startup_metadata) = startup_metadata
        && let Err(error) = store::delete_session_from(sessions_dir, &startup_metadata.session_id)
    {
        tracing::warn!(
            event = "agent.hook.startup_metadata_cleanup_failed",
            session = %startup_metadata.session_id,
            error = %format!("{error:#}"),
        );
    }

    if event == HookEvent::SessionStart && input.source.as_deref() == Some("resume") {
        side_effects.redeliver_bg_notifications(&session.session_id);
    }

    if !preserve_last_message {
        // The Stop payload's final assistant message is preferred when
        // present: the transcript may not hold it yet when the hook fires.
        // Claude Code without it falls back to re-reading the transcript
        // (see get_last_message_with_retry's retry loop). Codex's other
        // events carry no such field and leave last_message untouched.
        let last_message = match session.engine {
            Engine::Claude
                if matches!(event, HookEvent::Stop | HookEvent::StopFailure)
                    && input
                        .last_assistant_message
                        .as_deref()
                        .is_some_and(|m| !m.is_empty()) =>
            {
                input.last_assistant_message.clone()
            }
            Engine::Claude if event == HookEvent::StopFailure => session.last_message.clone(),
            Engine::Claude => {
                let max_retries = if event == HookEvent::Stop {
                    TRANSCRIPT_MAX_RETRIES
                } else {
                    0
                };
                get_last_message_with_retry(
                    &session.cwd,
                    &session.session_id,
                    session.last_message.as_deref(),
                    TRANSCRIPT_RETRY_DELAY,
                    max_retries,
                )
            }
            Engine::Codex if matches!(event, HookEvent::Stop | HookEvent::StopFailure) => {
                input.last_assistant_message.clone()
            }
            Engine::Codex => session.last_message.clone(),
        };
        if last_message != session.last_message {
            // Compare-and-swap against the pre-read value: a slower sibling
            // event's own transcript read could otherwise finish and save first,
            // and this unconditional write would then clobber it with a stale
            // message.
            store::update_session_last_message_if_unchanged_in(
                sessions_dir,
                &session.session_id,
                session.last_message.as_deref(),
                last_message.clone(),
            )?;
            session.last_message = last_message;
        }
    }

    // Push the window's aggregated Claude Code status into its
    // `@armyknife-cc-window-status` tmux option. The write and the status-bar refresh
    // are skipped when the rendered value is unchanged, so an event that does
    // not alter the visible status (e.g. running → running) costs no redraw.
    let no_work_types = super::work_types::WorkTypes::default();
    // A session without a work type has nothing to resolve but still needs the fallback marker.
    let tmux_work_types = effective_work_types
        .as_ref()
        .or_else(|| session.work_type.is_none().then_some(&no_work_types))
        .map(|work_types| {
            let config = cached_hook_config(&config_cache);
            (work_types, config.agent.work_type_fallback.as_ref())
        });
    side_effects.sync_tmux(
        session.tmux_info.as_ref().map(|info| info.pane_id.as_str()),
        Some(session.status),
        Some(&session),
        tmux_work_types,
        sessions_dir,
    );

    // Remove stale notifications on every event that reaches here, except
    // Notification events.  Notification(permission_prompt) is a status-only
    // event for the same permission ask; clearing the group there would erase
    // the permission notification before the user sees it.
    // SessionEnd never reaches here (early return above). Also skipped
    // while any agent still has a pending permission wait, so a sibling
    // agent's event doesn't erase a still-relevant permission notification.
    if stop_block_reason.is_none()
        && !matches!(event, HookEvent::Notification)
        && !session.has_pending_permission_requests()
    {
        side_effects.remove_notification_group(&input.session_id);
    }

    // Send notification if applicable (errors are logged but don't fail the hook).
    if stop_block_reason.is_none() && side_effects.notifications {
        let config = cached_hook_config(&config_cache);
        if should_notify(event, session.has_pending_bg_tasks(), config) {
            #[cfg(test)]
            side_effects.send_notification(event);
            #[cfg(not(test))]
            if event == HookEvent::PermissionRequest {
                let message = permission_notification_message(&input);
                permission_notification::spawn(&session, &permission_agent_key, &message);
            } else {
                send_notification(event, &input, &session, config);
            }
        } else if event == HookEvent::Stop && session.has_pending_bg_tasks() {
            tracing::info!(
                event = "agent.notification.skipped",
                session = %session.session_id,
                reason = "bg_task_pending",
                pending_bg_tasks = session.pending_bg_task_ids.len(),
                pending_agent_tasks = session.pending_agent_task_ids.len(),
            );
        }
    }

    if unreported_stop::can_check_stop(event, stop_block_reason.is_some())
        || event == HookEvent::StopFailure
    {
        if let Err(error) = notify_parent(event, &session, &input, sessions_dir) {
            tracing::warn!(
                event = "agent.hook.parent_notification.failed",
                session = %session.session_id,
                error = %error,
            );
        }
        if event == HookEvent::Stop {
            title_generation::maybe_generate(&session, sessions_dir, side_effects);
        }
    }

    // On Stop events, spawn a detached schedule worker that will SIGTERM +
    // `claude -r -p "/compact"` after the configured idle timeout. The
    // worker re-checks user activity / branch state on wake-up so a quick
    // follow-up turn cancels the compaction transparently.
    //
    // Codex sessions are excluded: this workaround exists because Claude
    // Code has no built-in idle auto-compact, and the resume command it
    // spawns (`claude -r -p "/compact"`) is Claude-CLI-specific.
    //
    // Skip while background tasks or subagents are pending: the user is still
    // mid-task even though the main loop has stopped.
    if stop_block_reason.is_none() && side_effects.auto_compact && event == HookEvent::Stop {
        if session.engine != Engine::Claude {
            tracing::info!(
                event = "agent.auto_compact.skipped",
                session = %session.session_id,
                reason = "unsupported_engine",
            );
        } else if session.has_pending_bg_tasks() {
            tracing::info!(
                event = "agent.auto_compact.skipped",
                session = %session.session_id,
                reason = "bg_task_pending",
                pending_bg_tasks = session.pending_bg_task_ids.len(),
                pending_agent_tasks = session.pending_agent_task_ids.len(),
            );
        } else {
            let config = cached_hook_config(&config_cache);
            if config.agent.auto_compact.enabled {
                side_effects.schedule_auto_compact(&session.session_id);
            } else {
                tracing::info!(
                    event = "agent.auto_compact.skipped",
                    session = %session.session_id,
                    reason = "disabled",
                );
            }
        }
    }

    if side_effects.transcript_slim {
        maybe_schedule_transcript_slim(event, &input, |session_id, path| {
            side_effects.schedule_transcript_slim(session_id, path);
        });
    }

    if let Some(reason) = stop_block_reason {
        return Ok(ProcessResult::StopBlocked(reason.to_string()));
    }

    Ok(ProcessResult::SessionSaved)
}

fn is_headless_entrypoint(entrypoint: Option<&str>) -> bool {
    entrypoint.is_some_and(|v| v.starts_with(HEADLESS_ENTRYPOINT_PREFIX))
}

/// Reads raw content from stdin.
fn read_raw_stdin() -> Result<String> {
    let mut content = String::new();
    io::stdin().lock().read_to_string(&mut content)?;
    Ok(content)
}

/// Parses JSON from raw stdin content.
fn parse_stdin_json(raw_stdin: &str) -> Result<HookInput> {
    if raw_stdin.is_empty() {
        return Err(CcError::NoStdinInput.into());
    }

    Ok(serde_json::from_str(raw_stdin)?)
}

/// Writes content to a file with restrictive permissions (0600 on Unix).
fn write_file_with_permissions(path: &PathBuf, content: &str) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(content.as_bytes())?;
    }

    #[cfg(not(unix))]
    {
        let mut file = fs::File::create(path)?;
        file.write_all(content.as_bytes())?;
    }

    Ok(())
}

/// Returns the directory for storing error logs.
///
/// Path: ~/.cache/armyknife/cc/logs/
///
/// Note: Ideally logs should go to XDG_STATE_HOME (~/.local/state/), but the `dirs` crate
/// doesn't support state_dir() on macOS. Using cache dir for cross-platform consistency.
fn logs_dir() -> Option<PathBuf> {
    cache::base_dir().map(|d| d.join("cc").join("logs"))
}

/// Log level for hook logging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LogLevel {
    /// No logging
    Off,
    /// Log only errors (default)
    Error,
    /// Log everything including successful operations
    Debug,
}

impl LogLevel {
    /// Parse log level from string value.
    fn from_str(value: Option<&str>) -> Self {
        match value {
            Some("debug") => Self::Debug,
            Some("error") => Self::Error,
            Some("off") => Self::Off,
            // Default to error level for unset or unknown values
            _ => Self::Error,
        }
    }

    /// Returns true if errors should be logged at this level.
    fn should_log_errors(self) -> bool {
        matches!(self, Self::Error | Self::Debug)
    }
}

/// Gets the log level from environment variable.
fn get_log_level() -> LogLevel {
    LogLevel::from_str(EnvVars::load().cc_hook_log.as_deref())
}

/// Writes a hook log with stdin content, event type, and processing result.
fn write_hook_log(stdin_content: &str, event: &str, success: bool, error_message: Option<&str>) {
    if let Some(logs_dir) = logs_dir() {
        let _ = write_hook_log_to_dir(stdin_content, event, success, error_message, &logs_dir);
    }
}

/// Writes a hook log to the specified directory.
fn write_hook_log_to_dir(
    stdin_content: &str,
    event: &str,
    success: bool,
    error_message: Option<&str>,
    logs_dir: &PathBuf,
) -> Option<PathBuf> {
    let timestamp = Utc::now().format("%Y%m%d_%H%M%S_%3f");
    let filename = format!("hook_{timestamp}.log");
    let log_path = logs_dir.join(&filename);

    if let Err(e) = fs::create_dir_all(logs_dir) {
        eprintln!("Warning: Failed to create logs directory: {e}");
        return None;
    }

    let status = if success { "success" } else { "error" };
    let error_section = match error_message {
        Some(msg) => formatdoc! {"


            === Error Message ===
            {msg}"},
        None => String::new(),
    };

    let content = formatdoc! {"
        === Event ===
        {event}

        === Status ===
        {status}{error_section}

        === Raw Stdin ===
        {stdin_content}"};

    match write_file_with_permissions(&log_path, &content) {
        Ok(()) => {
            eprintln!("Hook log saved to: {}", log_path.display());
            Some(log_path)
        }
        Err(e) => {
            eprintln!("Warning: Failed to write hook log: {e}");
            None
        }
    }
}

/// Formats the current tool display string from hook input.
/// Returns format like "Bash(cargo test)" or "Read(src/main.rs)" or just "Task".
///
/// Strips ANSI escape sequences to prevent terminal injection.
fn format_current_tool(input: &HookInput) -> Option<String> {
    let tool_name = input.tool_name.as_deref()?;

    let detail = input.tool_input.as_ref().and_then(|ti| {
        // Try command (Bash), then file_path (Read/Write/Edit), then pattern (Grep/Glob)
        ti.command
            .as_deref()
            .or(ti.file_path.as_deref())
            .or(ti.pattern.as_deref())
    });

    let result = match detail {
        Some(d) => format!("{}({})", tool_name, d),
        None => tool_name.to_string(),
    };

    // Strip ANSI escape sequences
    Some(regex_replace_all!(r"\x1b\[[0-9;]*[A-Za-z]", &result, |_| "").to_string())
}

/// Formats a permission request message showing what tool and action is being requested.
/// Returns format like "Bash: cargo test" or "Edit: src/main.rs" or just "Bash".
fn format_permission_request_message(input: &HookInput) -> Option<String> {
    let tool_name = input.tool_name.as_deref()?;

    let detail = input.tool_input.as_ref().and_then(|ti| {
        // Try command (Bash), then file_path (Read/Write/Edit), then pattern (Grep/Glob)
        ti.command
            .as_deref()
            .or(ti.file_path.as_deref())
            .or(ti.pattern.as_deref())
    });

    let result = match detail {
        Some(d) => {
            let truncated = truncate_string(d, 80);
            format!("{}: {}", tool_name, truncated)
        }
        None => tool_name.to_string(),
    };

    // Strip ANSI escape sequences
    Some(regex_replace_all!(r"\x1b\[[0-9;]*[A-Za-z]", &result, |_| "").to_string())
}

fn permission_notification_message(input: &HookInput) -> String {
    format_permission_request_message(input).unwrap_or_else(|| "Permission required".to_string())
}

/// Reads the last assistant message from the transcript, retrying if it hasn't changed.
///
/// Claude Code may not have written the latest response to the transcript .jsonl file
/// by the time the stop hook fires. To mitigate this race condition, we compare the
/// newly read message against the previously saved one. If they match (suggesting the
/// transcript hasn't been updated yet), we wait briefly and retry.
///
/// Skips retries when there's no previous message (first hook invocation for this session).
fn get_last_message_with_retry(
    cwd: &Path,
    session_id: &str,
    previous_message: Option<&str>,
    retry_delay: Duration,
    max_retries: u32,
) -> Option<String> {
    get_last_message_with_retry_impl(previous_message, retry_delay, max_retries, || {
        claude_sessions::get_last_assistant_message(cwd, session_id)
    })
}

/// Internal implementation that accepts a closure for testability.
fn get_last_message_with_retry_impl<F>(
    previous_message: Option<&str>,
    retry_delay: Duration,
    max_retries: u32,
    read_message: F,
) -> Option<String>
where
    F: Fn() -> Option<String>,
{
    // No previous message means this is the first read for this session; no retry needed.
    let Some(prev) = previous_message else {
        return read_message();
    };

    for i in 0..=max_retries {
        let current = read_message();

        // If the message has changed, or this is the last attempt, return the result.
        if current.as_deref() != Some(prev) || i == max_retries {
            return current;
        }

        // This retries the response read after the stop hook; a transcript watcher can detect the final append.
        // ast-grep-ignore: no-polling-timer
        thread::sleep(retry_delay);
    }

    // Unreachable: the loop always returns.
    unreachable!()
}

/// Exports the session ID to Claude Code's env file so that subsequent Bash commands
/// can access it as `$ARMYKNIFE_SESSION_ID`.
///
/// Claude Code provides `CLAUDE_ENV_FILE` only during SessionStart hooks.
/// Writing `export ARMYKNIFE_SESSION_ID=...` to this file makes the variable
/// available in all subsequent Bash tool executions within the session.
fn export_session_id_to_env_file(session_id: &str) {
    if let Ok(env_file) = env::var("CLAUDE_ENV_FILE") {
        let export_line = format!("export {}=\"{}\"\n", EnvVars::session_id_name(), session_id);
        // Append to preserve variables set by other hooks
        let _ = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(env_file)
            .and_then(|mut f| f.write_all(export_line.as_bytes()));
    }
}

/// Determines whether an event updates the session status.
/// Note: SessionEnd is handled separately in run() before this function is called.
///
/// A `Stop` (or `Notification(idle_prompt)`) while a Bash bg shell or
/// Task-tool subagent is still pending (see `Session::has_pending_bg_tasks`)
/// still resolves to `Stopped` here: the main loop really did go idle.
/// `Session::display_status` surfaces it as `Background`, or `WaitingInput`
/// when a crit URL is linked, for `agent list` / `agent watch` / tmux.
fn determine_status(event: HookEvent, input: &HookInput) -> Option<SessionStatus> {
    let status = match event {
        HookEvent::Stop | HookEvent::Interrupt => Some(SessionStatus::Stopped),
        HookEvent::StopFailure => Some(SessionStatus::Failed),
        HookEvent::PermissionRequest => Some(SessionStatus::WaitingInput),
        HookEvent::Notification => match input.notification_type.as_deref() {
            Some("permission_prompt") => Some(SessionStatus::WaitingInput),
            Some("idle_prompt") => Some(SessionStatus::Stopped),
            _ => None,
        },
        // A resumed session (`claude -r` / `claude -c` / `/resume`) is waiting
        // for input just like a session that already hit Stop: if the user
        // sends no prompt, no further hook will ever fire to correct the
        // status. Reporting Running here would leave the session stuck
        // forever, invisible to `a agent sweep`'s idle-timeout check.
        HookEvent::SessionStart if input.source.as_deref() == Some("resume") => {
            Some(SessionStatus::Stopped)
        }
        HookEvent::SessionStart if input.source.as_deref() == Some("compact") => None,
        HookEvent::PostModelSwitch => None,
        HookEvent::SessionStart
        | HookEvent::UserPromptSubmit
        | HookEvent::PreToolUse
        | HookEvent::PostToolUse
        | HookEvent::SessionEnd => Some(SessionStatus::Running),
        HookEvent::PermissionDenied => None,
        HookEvent::PreCompact => None,
    };

    // A subagent's hook reports its own activity, not whether the main thread
    // resumed. Keep a waiting session's normal resolution path below.
    if input.agent_id.is_some() && event != HookEvent::PermissionRequest {
        None
    } else {
        status
    }
}

/// Checks if notifications are enabled via environment variable.
fn is_notification_enabled(config: &Config) -> bool {
    crate::shared::notification_policy::is_enabled(
        config.notification.enabled,
        EnvVars::load().cc_notify.as_deref(),
    )
}

/// Determines if a notification should be sent for the given event.
fn should_notify(event: HookEvent, has_pending_bg_tasks: bool, config: &Config) -> bool {
    is_notification_enabled(config) && is_notifiable_event(event, has_pending_bg_tasks)
}

/// Checks if the event type warrants a notification.
/// Uses PermissionRequest for permission notifications (has tool details),
/// skips Notification/permission_prompt to avoid duplicates.
///
/// A `Stop` with a pending background task (see `Session::has_pending_bg_tasks`)
/// is synthetic -- Claude's main loop went idle but the user's turn hasn't
/// actually arrived yet -- so it's suppressed to avoid a notification per
/// finished subagent/bg shell instead of one when the session is truly idle.
/// `PermissionRequest` remains notifiable because it carries the tool details.
/// Both engines route it through a delayed worker because another handler can
/// resolve the request before the engine shows the user approval UI.
///
/// Accepted trade-off: a bg shell that never exits (e.g. a dev server)
/// keeps `has_pending_bg_tasks` true for as long as it runs, suppressing
/// every Stop notification for that session until the process ends --
/// consistent with how `display_status`, `auto_pause`, and `auto_compact`
/// all treat the same field.
fn is_notifiable_event(event: HookEvent, has_pending_bg_tasks: bool) -> bool {
    match event {
        HookEvent::Stop => !has_pending_bg_tasks,
        HookEvent::PermissionRequest => true,
        _ => false,
    }
}

/// Sends a notification for the given event.
/// Errors are printed to stderr but don't fail the hook.
#[cfg(not(test))]
fn send_notification(event: HookEvent, input: &HookInput, session: &Session, config: &Config) {
    let notification = build_notification(event, input, session, config);

    // Print notification errors to stderr without failing the hook
    if let Err(e) = crate::infra::notification::send(&notification) {
        eprintln!("[armyknife] warning: failed to send notification: {e}");
    }
}

/// Truncates a string to the specified maximum length.
/// If truncated, appends "..." to indicate truncation.
fn truncate_string(s: &str, max_len: usize) -> String {
    if s.chars().count() <= max_len {
        s.to_string()
    } else {
        let truncated: String = s.chars().take(max_len.saturating_sub(3)).collect();
        format!("{}...", truncated)
    }
}

/// Builds a notification for the given event.
fn build_notification(
    event: HookEvent,
    input: &HookInput,
    session: &Session,
    config: &Config,
) -> Notification {
    // Message: for permission requests, show tool details (e.g., "Bash: cargo test").
    // For stop events, use last_message if available.
    let message = match event {
        HookEvent::PermissionRequest => permission_notification_message(input),
        // Falls back on `session.status` rather than `event` so the body
        // never contradicts the title above: a `Stop` with a still-pending
        // bg task reports `Running`, not `Stopped` (see
        // `Session::has_pending_bg_tasks`), and `keep_paused` can likewise
        // hold `session.status` at `Paused` through a `Stop` event.
        _ => session
            .last_message
            .as_ref()
            .map(|m| truncate_string(m, 100))
            .unwrap_or_else(|| match session.status {
                SessionStatus::Stopped => "Session stopped".to_string(),
                SessionStatus::Failed => "Session failed".to_string(),
                _ => "Notification".to_string(),
            }),
    };

    build_notification_with_message(message, session, config)
}

fn build_notification_with_message(
    message: String,
    session: &Session,
    config: &Config,
) -> Notification {
    let (emoji, status_label) = match session.status {
        SessionStatus::WaitingInput => ("\u{23f3}", "Waiting"),
        SessionStatus::Stopped => ("\u{23f9}", "Stopped"),
        SessionStatus::Failed => ("\u{274c}", "Failed"),
        SessionStatus::Running => ("\u{25b6}\u{fe0f}", "Running"),
        SessionStatus::Paused => ("\u{23f8}", "Paused"),
        SessionStatus::Ended => ("\u{1f3c1}", "Ended"),
    };
    let engine_label = match session.engine {
        Engine::Claude => "Claude Code",
        Engine::Codex => "Codex",
    };
    let title = format!("{} {} - {}", emoji, engine_label, status_label);

    let subtitle = build_subtitle(session);

    let mut notification = Notification::new(&title, message);

    // Set group ID to session ID for notification management (replace/remove)
    notification = notification.with_group(&session.session_id);

    // Set app icon for visual identification
    if let Some(icon_path) = crate::infra::notification::icon::ensure_icon()
        && let Some(path_str) = icon_path.to_str()
    {
        notification = notification.with_app_icon(path_str);
    }

    // Use configured sound; empty string means silent
    if !config.notification.sound.is_empty() {
        notification = notification.with_sound(&config.notification.sound);
    }

    if let Some(subtitle) = subtitle {
        notification = notification.with_subtitle(subtitle);
    }

    // Add click action to focus tmux pane via `a agent focus` + app focus
    if session.tmux_info.is_some() {
        let session_id = shlex::try_quote(&session.session_id)
            .unwrap_or_else(|_| session.session_id.clone().into());
        let focus_cmd = config.editor.focus_app_command();
        let command = format!("a agent focus {session_id}; {focus_cmd}");
        notification = notification.with_action(NotificationAction::new(command));
    }

    notification
}

/// Builds the subtitle for a notification.
/// Format: "session:window | タイトル" or just "session:window" if no title.
fn build_subtitle(session: &Session) -> Option<String> {
    let tmux_info = session.tmux_info.as_ref()?;
    let tmux_part = format!("{}:{}", tmux_info.session_name, tmux_info.window_name);

    // Get session title: label (armyknife) > Claude Code session title
    // (custom-title > ai-title > first user prompt)
    let session_title = session
        .label
        .clone()
        .or_else(|| claude_sessions::get_session_title(&session.cwd, &session.session_id));

    // Build full subtitle first, then truncate once to avoid double-truncation issues
    let subtitle = match session_title {
        Some(title) if !title.is_empty() => format!("{} | {}", tmux_part, title),
        _ => tmux_part,
    };

    Some(truncate_string(&subtitle, 50))
}

#[cfg(test)]
mod tests {
    use super::side_effects::PaneBindingOperations;
    use super::*;
    use crate::commands::agent::compact_transcript_slim::TRANSCRIPT_SLIM_MIN_BYTES;
    use crate::commands::agent::session_pr_context::fixed_context_capture;
    use crate::commands::agent::test_support::expected_session_end_card_state;
    use crate::commands::agent::types::{
        AgentStatus, PersistentSkillState, TMUX_SESSION_OPTION, WebUiRegistration,
    };
    use chrono::{TimeDelta, TimeZone};
    use indoc::indoc;
    use rstest::{fixture, rstest};

    fn normalize_permission_request_timestamp(
        request: Option<store::PermissionRequestData>,
    ) -> Option<store::PermissionRequestData> {
        request.map(|mut data| {
            data.requested_at = data.requested_at.map(|_| Utc.timestamp_opt(0, 0).unwrap());
            data
        })
    }

    #[test]
    fn codex_post_tool_use_routes_receipt_context() {
        assert_eq!(
            codex_receipt_context(
                HookEvent::PostToolUse,
                Engine::Codex,
                "fixture-session",
                Some("fixture-tool-use"),
                Some(Path::new("/fixture/rollout.jsonl")),
                Some("fixture-turn"),
            ),
            Some((
                "fixture-session",
                "fixture-tool-use",
                Some(Path::new("/fixture/rollout.jsonl")),
                "fixture-turn",
            )),
        );
    }

    struct PersistentSkillContextGateCase {
        event: HookEvent,
        engine: Engine,
        agent_id: Option<&'static str>,
        work_type: Option<&'static str>,
        has_persistent_skill_state: bool,
        resolver_result: bool,
        expected_should_prepare: bool,
        expected_resolver_calls: usize,
    }

    #[rstest]
    #[case::unconfigured_session(PersistentSkillContextGateCase {
        event: HookEvent::UserPromptSubmit,
        engine: Engine::Claude,
        agent_id: None,
        work_type: None,
        has_persistent_skill_state: false,
        resolver_result: false,
        expected_should_prepare: false,
        expected_resolver_calls: 0,
    })]
    #[case::non_persistent_work_type(PersistentSkillContextGateCase {
        event: HookEvent::UserPromptSubmit,
        engine: Engine::Claude,
        agent_id: None,
        work_type: Some("fixture-skill"),
        has_persistent_skill_state: false,
        resolver_result: false,
        expected_should_prepare: false,
        expected_resolver_calls: 1,
    })]
    #[case::persistent_work_type(PersistentSkillContextGateCase {
        event: HookEvent::UserPromptSubmit,
        engine: Engine::Claude,
        agent_id: None,
        work_type: Some("fixture-skill"),
        has_persistent_skill_state: false,
        resolver_result: true,
        expected_should_prepare: true,
        expected_resolver_calls: 1,
    })]
    #[case::existing_state_needs_cleanup(PersistentSkillContextGateCase {
        event: HookEvent::UserPromptSubmit,
        engine: Engine::Claude,
        agent_id: None,
        work_type: None,
        has_persistent_skill_state: true,
        resolver_result: false,
        expected_should_prepare: true,
        expected_resolver_calls: 0,
    })]
    #[case::codex_session(PersistentSkillContextGateCase {
        event: HookEvent::UserPromptSubmit,
        engine: Engine::Codex,
        agent_id: None,
        work_type: Some("fixture-skill"),
        has_persistent_skill_state: false,
        resolver_result: false,
        expected_should_prepare: false,
        expected_resolver_calls: 0,
    })]
    #[case::subagent_event(PersistentSkillContextGateCase {
        event: HookEvent::PostToolUse,
        engine: Engine::Claude,
        agent_id: Some("fixture-agent"),
        work_type: Some("fixture-skill"),
        has_persistent_skill_state: false,
        resolver_result: false,
        expected_should_prepare: false,
        expected_resolver_calls: 0,
    })]
    fn persistent_skill_context_gate_avoids_unneeded_resolution(
        #[case] case: PersistentSkillContextGateCase,
    ) {
        use std::cell::Cell;

        let PersistentSkillContextGateCase {
            event,
            engine,
            agent_id,
            work_type,
            has_persistent_skill_state,
            resolver_result,
            expected_should_prepare,
            expected_resolver_calls,
        } = case;

        let mut input = create_test_input(None);
        input.engine = engine;
        input.agent_id = agent_id.map(str::to_owned);
        let session_hint = PersistentSkillSessionHint {
            cwd: PathBuf::from("/fixture/project"),
            work_type: work_type.map(str::to_owned),
            has_persistent_skill_state,
        };
        let resolver_calls = Cell::new(0);
        let should_prepare =
            should_prepare_persistent_skill_context(event, &input, &session_hint, |_, _| {
                resolver_calls.set(resolver_calls.get() + 1);
                resolver_result
            });

        assert_eq!(
            (should_prepare, resolver_calls.get()),
            (expected_should_prepare, expected_resolver_calls),
        );
    }

    #[rstest]
    #[case::new_session_startup(ProcessResult::SessionSaved, false)]
    #[case::existing_session_startup(ProcessResult::Skipped, true)]
    fn processing_session_start_populates_persistent_skill_hint(
        #[case] expected_result: ProcessResult,
        #[case] existing_session: bool,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temporary directory should be created");
        let sessions_dir = temp_dir.path();
        let input = create_test_input_with_source(None, Some("startup"));
        let mut env = EnvVars::default();
        if existing_session {
            let mut session = create_test_session(None);
            session.work_type = Some("fixture-skill".to_owned());
            session.persistent_skill = Some(PersistentSkillState {
                skill_name: "fixture-skill".to_owned(),
                skill_path: None,
                version_in_context: None,
                context_skill_name: None,
                injected_at: None,
                delivery: None,
                last_error: None,
            });
            store::save_session_to(sessions_dir, &session).expect("session should save");
        } else {
            env.session_launch_id = Some("fixture-launch".to_owned());
            env.session_work_type = Some("fixture-skill".to_owned());
        }
        let config_cache = new_hook_config_cache();
        let claude_env_file = temp_dir.path().join("claude-env");
        let claude_env_file = claude_env_file
            .to_str()
            .expect("temporary env file path should be UTF-8");
        let claude_config_dir = temp_dir.path().join("claude-config");
        let claude_config_dir = claude_config_dir
            .to_str()
            .expect("temporary Claude config path should be UTF-8");
        let xdg_config_home = temp_dir.path().join("xdg-config");
        let xdg_config_home = xdg_config_home
            .to_str()
            .expect("temporary XDG config path should be UTF-8");

        let result = temp_env::with_vars(
            [
                ("CLAUDE_ENV_FILE", Some(claude_env_file)),
                ("CLAUDE_CONFIG_DIR", Some(claude_config_dir)),
                ("XDG_CONFIG_HOME", Some(xdg_config_home)),
            ],
            || {
                process_hook_event_impl_with_env_and_config_cache(
                    HookEvent::SessionStart,
                    input,
                    sessions_dir,
                    &SideEffects::none(),
                    None,
                    env,
                    config_cache.clone(),
                )
            },
        )
        .expect("session start should process");

        assert_eq!(
            (result, persistent_skill_session(&config_cache)),
            (
                expected_result,
                Some(PersistentSkillSessionHint {
                    cwd: PathBuf::from("/tmp/test"),
                    work_type: Some("fixture-skill".to_owned()),
                    has_persistent_skill_state: existing_session,
                }),
            ),
        );
    }

    #[rstest]
    #[case::pre_tool_use(
        HookEvent::PreToolUse,
        Engine::Codex,
        Some("fixture-tool-use"),
        Some("fixture-turn")
    )]
    #[case::claude_post_tool_use(
        HookEvent::PostToolUse,
        Engine::Claude,
        Some("fixture-tool-use"),
        Some("fixture-turn")
    )]
    #[case::post_tool_use_without_id(
        HookEvent::PostToolUse,
        Engine::Codex,
        None,
        Some("fixture-turn")
    )]
    #[case::post_tool_use_without_turn_id(
        HookEvent::PostToolUse,
        Engine::Codex,
        Some("fixture-tool-use"),
        None
    )]
    fn only_codex_post_tool_use_with_receipt_ids_routes_receipt_context(
        #[case] event: HookEvent,
        #[case] engine: Engine,
        #[case] tool_use_id: Option<&str>,
        #[case] turn_id: Option<&str>,
    ) {
        assert_eq!(
            codex_receipt_context(
                event,
                engine,
                "fixture-session",
                tool_use_id,
                Some(Path::new("/fixture/rollout.jsonl")),
                turn_id,
            ),
            None,
        );
    }

    #[fixture]
    fn pending_deferred_stop() -> (tempfile::TempDir, Session, chrono::DateTime<chrono::Utc>) {
        let sessions_dir = tempfile::TempDir::new().expect("temp dir");
        let mut session = crate::commands::agent::test_support::deferred_stop_delegate();
        session.pending_bg_task_ids.insert("bg-1".to_string());
        let stopped_at = session.updated_at;
        store::save_session_to(sessions_dir.path(), &session).expect("save");
        store::record_deferred_stop(sessions_dir.path(), &session, "fixture-parent", stopped_at)
            .expect("deferred stop should be recorded");

        (sessions_dir, session, stopped_at)
    }

    #[derive(Clone, Copy)]
    enum TestClaudeConfigDir {
        Default,
        Custom,
        Empty,
    }

    #[rstest]
    #[case::claude_refreshes_existing_directory(Engine::Claude, true, TestClaudeConfigDir::Default, (true, true))]
    #[case::claude_refreshes_custom_config_directory(Engine::Claude, true, TestClaudeConfigDir::Custom, (true, true))]
    #[case::empty_custom_config_directory_falls_back(Engine::Claude, true, TestClaudeConfigDir::Empty, (true, true))]
    #[case::codex_leaves_directory_unchanged(Engine::Codex, true, TestClaudeConfigDir::Default, (true, false))]
    #[case::missing_directory_stays_absent(Engine::Claude, false, TestClaudeConfigDir::Default, (false, false))]
    fn hook_refreshes_only_existing_claude_session_env(
        #[case] engine: Engine,
        #[case] create_session_env: bool,
        #[case] config_dir_kind: TestClaudeConfigDir,
        #[case] expected_state: (bool, bool),
    ) {
        use std::fs::{self, File, FileTimes};
        use std::time::{Duration, SystemTime};

        let home_dir = tempfile::TempDir::new().expect("home directory should be created");
        let sessions_dir = tempfile::TempDir::new().expect("sessions directory should be created");
        let session_id = "fixture-session";
        let default_config_dir = home_dir.path().join(".claude");
        let custom_config_dir = home_dir.path().join("custom-claude");
        let config_root = match config_dir_kind {
            TestClaudeConfigDir::Default | TestClaudeConfigDir::Empty => &default_config_dir,
            TestClaudeConfigDir::Custom => &custom_config_dir,
        };
        let session_env_dir = config_root.join("session-env").join(session_id);
        let old_time = SystemTime::now() - Duration::from_secs(60 * 60 * 24);
        if create_session_env {
            fs::create_dir_all(&session_env_dir).expect("session env should be created");
            File::open(&session_env_dir)
                .expect("session env directory should open")
                .set_times(FileTimes::new().set_modified(old_time))
                .expect("old timestamp should be set");
        }
        let mut session = create_test_session(None);
        session.session_id = session_id.to_string();
        store::save_session_to(sessions_dir.path(), &session).expect("session should be saved");
        let mut input = create_test_input(None);
        input.session_id = session_id.to_string();
        input.engine = engine;
        let home = home_dir.path().to_str().expect("home path should be UTF-8");
        let custom_config = custom_config_dir
            .to_str()
            .expect("custom config path should be UTF-8");
        let config_dir_override = match config_dir_kind {
            TestClaudeConfigDir::Default => None,
            TestClaudeConfigDir::Custom => Some(custom_config),
            TestClaudeConfigDir::Empty => Some(""),
        };

        let result = temp_env::with_vars(
            [
                ("HOME", Some(home)),
                ("CLAUDE_CONFIG_DIR", config_dir_override),
            ],
            || {
                process_hook_event_impl(
                    HookEvent::UserPromptSubmit,
                    input,
                    sessions_dir.path(),
                    &SideEffects::none(),
                )
            },
        )
        .expect("hook should succeed");
        let refresh_state = match fs::symlink_metadata(&session_env_dir) {
            Ok(metadata) => (
                true,
                metadata
                    .modified()
                    .expect("session env timestamp should be available")
                    > old_time,
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (false, false),
            Err(error) => panic!("session env should be inspectable: {error}"),
        };

        assert_eq!(
            (result, refresh_state),
            (ProcessResult::SessionSaved, expected_state)
        );
    }

    fn process_hook_event_without_instruction(
        event: HookEvent,
        input: HookInput,
        sessions_dir: &Path,
        side_effects: &SideEffects,
    ) -> Result<ProcessResult> {
        process_hook_event_impl_with_instruction(event, input, sessions_dir, side_effects, None)
    }

    #[rstest]
    #[case::parent_then_two_subagents(
        vec![
            (None, "/fixture/parent.jsonl"),
            (Some("fixture-agent-a"), "/fixture/child-a.jsonl"),
            (Some("fixture-agent-b"), "/fixture/child-b.jsonl"),
            (None, "/fixture/parent.jsonl"),
        ],
        vec![
            Some("/fixture/parent.jsonl"),
            Some("/fixture/parent.jsonl"),
            Some("/fixture/parent.jsonl"),
            Some("/fixture/parent.jsonl"),
        ]
    )]
    #[case::subagent_first_does_not_set_path(
        vec![(Some("fixture-agent-a"), "/fixture/child-a.jsonl")],
        vec![None]
    )]
    fn codex_subagent_hooks_do_not_change_stored_transcript_path(
        #[case] steps: Vec<(Option<&str>, &str)>,
        #[case] expected_paths: Vec<Option<&str>>,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("session directory should be created");
        let sessions_dir = temp_dir.path();
        let mut stored_paths = Vec::new();

        for (agent_id, transcript_path) in steps {
            let mut input = create_test_input(None);
            input.engine = Engine::Codex;
            input.agent_id = agent_id.map(str::to_owned);
            input.transcript_path = Some(PathBuf::from(transcript_path));

            process_hook_event_impl(
                HookEvent::UserPromptSubmit,
                input,
                sessions_dir,
                &SideEffects::none(),
            )
            .expect("hook should save the session");

            let session = store::load_session_from(sessions_dir, "test-123")
                .expect("session should load")
                .expect("session should exist");
            stored_paths.push(
                session
                    .transcript_path
                    .map(|path| path.to_string_lossy().into_owned()),
            );
        }

        assert_eq!(
            stored_paths,
            expected_paths
                .into_iter()
                .map(|path| path.map(str::to_owned))
                .collect::<Vec<_>>(),
        );
    }

    #[rstest]
    #[case::large_compact_starts_worker(HookEvent::SessionStart, Engine::Claude, "compact", TRANSCRIPT_SLIM_MIN_BYTES + 1, true)]
    #[case::at_limit_skips_worker(
        HookEvent::SessionStart,
        Engine::Claude,
        "compact",
        TRANSCRIPT_SLIM_MIN_BYTES,
        false
    )]
    #[case::resume_skips_worker(HookEvent::SessionStart, Engine::Claude, "resume", TRANSCRIPT_SLIM_MIN_BYTES + 1, false)]
    #[case::startup_skips_worker(HookEvent::SessionStart, Engine::Claude, "startup", TRANSCRIPT_SLIM_MIN_BYTES + 1, false)]
    #[case::codex_skips_worker(HookEvent::SessionStart, Engine::Codex, "compact", TRANSCRIPT_SLIM_MIN_BYTES + 1, false)]
    #[case::other_hook_skips_worker(HookEvent::PostModelSwitch, Engine::Claude, "compact", TRANSCRIPT_SLIM_MIN_BYTES + 1, false)]
    fn compact_session_start_schedules_transcript_slim_only_for_large_claude_transcripts(
        #[case] event: HookEvent,
        #[case] engine: Engine,
        #[case] source: &str,
        #[case] transcript_size: u64,
        #[case] expected_scheduled: bool,
    ) {
        use std::fs::File;
        use std::io::{Seek, SeekFrom, Write};

        let temp_dir = tempfile::TempDir::new().expect("hook fixture directory should be created");
        let project_dir = temp_dir.path().join("fixture-project");
        let transcript_dir = temp_dir.path().join("fixture-transcripts");
        std::fs::create_dir(&project_dir).expect("project directory should be created");
        std::fs::create_dir(&transcript_dir).expect("transcript directory should be created");
        let transcript_path = transcript_dir.join("fixture-session.jsonl");
        let expected_transcript_path = transcript_path.clone();
        let assistant_row = br#"{"type":"assistant","message":{"model":"fixture-model"}}"#;
        let mut transcript =
            File::create(&transcript_path).expect("transcript fixture should be created");
        transcript
            .set_len(transcript_size - assistant_row.len() as u64 - 2)
            .expect("transcript fixture size should be set");
        transcript
            .seek(SeekFrom::End(0))
            .expect("transcript fixture should seek to the end");
        transcript
            .write_all(b"\n")
            .and_then(|()| transcript.write_all(assistant_row))
            .and_then(|()| transcript.write_all(b"\n"))
            .expect("assistant fixture row should be written");

        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let side_effects = SideEffects {
            transcript_slim: true,
            transcript_slim_calls: Some(calls.clone()),
            ..SideEffects::none()
        };
        let mut input = create_test_input_with_source(None, Some(source));
        input.cwd = project_dir.clone();
        input.transcript_path = Some(transcript_path);
        input.engine = engine;

        let home = temp_dir
            .path()
            .to_str()
            .expect("fixture home should be UTF-8");
        temp_env::with_vars(
            [
                ("HOME", Some(home)),
                ("CLAUDE_CONFIG_DIR", None::<&str>),
                ("CLAUDE_ENV_FILE", None::<&str>),
            ],
            || {
                process_hook_event_impl_with_instruction(
                    event,
                    input,
                    temp_dir.path(),
                    &side_effects,
                    None,
                )
            },
        )
        .expect("hook event should succeed");

        assert_eq!(
            calls
                .lock()
                .expect("transcript slim calls should lock")
                .clone(),
            if expected_scheduled {
                vec![(
                    "test-123".to_string(),
                    expected_transcript_path.clone(),
                    vec![
                        "agent".to_string(),
                        "transcript".to_string(),
                        "slim".to_string(),
                        "test-123".to_string(),
                        "--transcript-path".to_string(),
                        expected_transcript_path.to_string_lossy().into_owned(),
                    ],
                )]
            } else {
                Vec::new()
            },
        );
    }

    #[rstest]
    #[case::armed_compact_session_start(
        true,
        HookEvent::SessionStart,
        Engine::Claude,
        "compact",
        true,
        true
    )]
    #[case::unarmed_skipped_hook(
        false,
        HookEvent::SessionStart,
        Engine::Claude,
        "compact",
        false,
        false
    )]
    #[case::resume_skipped_hook(
        true,
        HookEvent::SessionStart,
        Engine::Claude,
        "resume",
        true,
        false
    )]
    #[case::codex_skipped_hook(
        true,
        HookEvent::SessionStart,
        Engine::Codex,
        "compact",
        false,
        false
    )]
    #[case::other_skipped_hook(
        true,
        HookEvent::PostModelSwitch,
        Engine::Claude,
        "compact",
        false,
        false
    )]
    fn skipped_hooks_slim_only_armed_large_claude_compact_transcripts(
        #[case] allow_compact_slim: bool,
        #[case] event: HookEvent,
        #[case] engine: Engine,
        #[case] source: &str,
        #[case] expected_input_read: bool,
        #[case] expected_scheduled: bool,
    ) {
        use std::cell::Cell;

        let temp_dir = tempfile::TempDir::new().expect("hook fixture directory should be created");
        let transcript_path = temp_dir.path().join("fixture-transcript.jsonl");
        let transcript =
            fs::File::create(&transcript_path).expect("transcript fixture should be created");
        transcript
            .set_len(TRANSCRIPT_SLIM_MIN_BYTES + 1)
            .expect("transcript fixture size should be set");
        let expected_transcript_path = transcript_path.clone();
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let side_effects = SideEffects {
            transcript_slim: true,
            transcript_slim_calls: Some(calls.clone()),
            ..SideEffects::none()
        };
        let env_vars = EnvVars {
            skip_hooks: true,
            slim_transcript_on_compact: allow_compact_slim,
            ..EnvVars::default()
        };
        let read_count = Cell::new(0);
        let mut input = create_test_input_with_source(None, Some(source));
        input.engine = engine;
        input.transcript_path = Some(transcript_path);

        process_skipped_hook_compact_slim(
            event,
            engine,
            &env_vars,
            || {
                read_count.set(read_count.get() + 1);
                Ok(input)
            },
            |session_id, path| side_effects.schedule_transcript_slim(session_id, path),
        )
        .expect("skipped hook processing should succeed");

        let expected_calls = if expected_scheduled {
            vec![(
                "test-123".to_string(),
                expected_transcript_path.clone(),
                vec![
                    "agent".to_string(),
                    "transcript".to_string(),
                    "slim".to_string(),
                    "test-123".to_string(),
                    "--transcript-path".to_string(),
                    expected_transcript_path.to_string_lossy().into_owned(),
                ],
            )]
        } else {
            Vec::new()
        };
        assert_eq!(
            (
                read_count.get(),
                calls
                    .lock()
                    .expect("transcript slim calls should lock")
                    .clone(),
            ),
            (usize::from(expected_input_read), expected_calls),
        );
    }

    #[test]
    fn stop_generates_a_clean_peer_title_only_once() {
        use indoc::indoc;
        use std::fs;
        use tempfile::TempDir;

        let sessions_dir = TempDir::new().expect("sessions dir");
        let home_dir = TempDir::new().expect("home dir");
        let cwd = Path::new("/fictional/project");
        let session_id = "fixture-title-session";
        let project_dir = home_dir
            .path()
            .join(".claude")
            .join("projects")
            .join(claude_sessions::encode_project_path(cwd));
        fs::create_dir_all(&project_dir).expect("project dir");
        fs::write(
            project_dir.join(format!("{session_id}.jsonl")),
            indoc! {r#"
                {"type":"user","message":{"content":"Another Claude session sent a message:\n⟦armyknife-user:fixture-marker-zeta⟧\nThis message was sent by the human user in armyknife watch-web, either as a message or an action notification.\n## Rebuild the sample index\n\nPlease rebuild the sample index."}}
                {"type":"assistant","message":{"content":[{"type":"text","text":"The fictional index is repaired."}]}}
            "#},
        )
        .expect("transcript fixture");
        let mut session = create_test_session(None);
        session.session_id = session_id.to_string();
        session.cwd = cwd.to_path_buf();
        session.label = Some(" ".to_string());
        store::save_session_to(sessions_dir.path(), &session).expect("save fixture session");

        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let side_effects = SideEffects {
            title_generation: true,
            title_generation_calls: Some(calls.clone()),
            ..SideEffects::none()
        };
        let failed_spawn_side_effects = SideEffects {
            title_generation: true,
            ..SideEffects::none()
        };
        let home = home_dir.path().to_str().expect("utf8 home");
        let attempts = [
            (false, &side_effects),
            (true, &failed_spawn_side_effects),
            (true, &side_effects),
            (true, &side_effects),
        ];

        let mut outcomes = Vec::new();
        temp_env::with_vars([("HOME", Some(home))], || {
            for (stop_hook_active, effects) in attempts {
                let input: HookInput = serde_json::from_value(serde_json::json!({
                    "session_id": session_id,
                    "cwd": cwd,
                    "stop_hook_active": stop_hook_active,
                }))
                .expect("stop input");
                let result = process_hook_event_impl_with_instruction(
                    HookEvent::Stop,
                    input,
                    sessions_dir.path(),
                    effects,
                    Some(TEST_STOP_HOOK_INSTRUCTION),
                )
                .expect("stop event should save");
                let call_count = calls.lock().expect("title generation calls").len();
                outcomes.push((result, call_count));
            }
        });

        let observed = (
            outcomes,
            calls.lock().expect("title generation calls").clone(),
        );
        assert_eq!(
            observed,
            (
                vec![
                    (
                        ProcessResult::StopBlocked(TEST_STOP_HOOK_INSTRUCTION.to_string()),
                        0,
                    ),
                    (ProcessResult::SessionSaved, 0),
                    (ProcessResult::SessionSaved, 1),
                    (ProcessResult::SessionSaved, 1),
                ],
                vec![(
                    session_id.to_string(),
                    super::super::tui::title_generate::build_prompt(
                        indoc! {"
                            ## Rebuild the sample index

                            Please rebuild the sample index.
                        "}
                        .trim_end(),
                        "The fictional index is repaired.",
                    ),
                    Some(" ".to_string()),
                    true,
                )],
            ),
        );
    }

    #[test]
    fn skipped_claude_session_start_response_omits_the_agent_instruction() {
        let mut output = Vec::new();

        write_stop_response(Engine::Claude, HookEvent::SessionStart, None, &mut output)
            .expect("skipped SessionStart response should serialize");

        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&output)
                .expect("response should be valid JSON"),
            serde_json::json!({
                "hookSpecificOutput": {
                    "hookEventName": "SessionStart",
                    "additionalContext": "",
                }
            }),
        );
    }

    pub(super) struct TqArchiveContext {
        pub(super) temp_dir: tempfile::TempDir,
        pub(super) archived_calls: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        pub(super) side_effects: SideEffects,
        pub(super) session_end_cards: crate::commands::agent::test_support::SessionEndCardFixture,
    }

    type PaneBindingResolveCall = (bool, Option<bool>);
    type PaneBindingResolveCallSink = std::sync::Arc<std::sync::Mutex<Vec<PaneBindingResolveCall>>>;

    struct RecordingPaneBinding {
        pane_info: tmux::PaneInfo,
        option_writes: std::sync::Arc<std::sync::Mutex<Vec<(String, String, String)>>>,
        resolve_calls: PaneBindingResolveCallSink,
        session_start_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        classification_checks: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        fallback_has_parent_agent:
            std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<Option<bool>>>>,
    }

    impl PaneBindingOperations for RecordingPaneBinding {
        fn resolve(
            &self,
            _input: &HookInput,
            is_session_start: bool,
            cached_has_parent_agent: Option<bool>,
        ) -> pane_binding::Resolution {
            self.resolve_calls
                .lock()
                .expect("pane binding resolve calls lock should not be poisoned")
                .push((is_session_start, cached_has_parent_agent));
            let has_parent_agent = if is_session_start {
                Some(
                    self.session_start_calls
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                        > 0,
                )
            } else {
                match cached_has_parent_agent {
                    Some(state) => Some(state),
                    None => {
                        self.classification_checks
                            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        self.fallback_has_parent_agent
                            .lock()
                            .expect("classification result queue lock should not be poisoned")
                            .pop_front()
                            .unwrap_or(None)
                    }
                }
            };
            pane_binding::Resolution {
                pane_info: (has_parent_agent == Some(false)).then(|| self.pane_info.clone()),
                has_parent_agent,
            }
        }

        fn session_id(&self, pane_id: &str) -> Option<String> {
            self.option_writes
                .lock()
                .expect("pane option writes lock should not be poisoned")
                .iter()
                .rev()
                .find(|(written_pane_id, ..)| written_pane_id == pane_id)
                .map(|(.., session_id)| session_id.clone())
        }

        fn set_session_id(&self, pane_id: &str, session_id: &str) {
            self.option_writes
                .lock()
                .expect("pane option writes lock should not be poisoned")
                .push((
                    pane_id.to_string(),
                    TMUX_SESSION_OPTION.to_string(),
                    session_id.to_string(),
                ));
        }

        fn current_socket_path(&self) -> anyhow::Result<Option<String>> {
            Ok(Some("test-socket".to_string()))
        }
    }

    #[fixture]
    pub(super) fn tq_archive_context() -> TqArchiveContext {
        let archived_calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let mut side_effects = SideEffects::none();
        side_effects.tq_archive = true;
        side_effects.tq_archive_calls = Some(archived_calls.clone());
        TqArchiveContext {
            temp_dir: tempfile::TempDir::new().expect("temp dir"),
            archived_calls,
            side_effects,
            session_end_cards: crate::commands::agent::test_support::session_end_cards(),
        }
    }

    type ExpectedHookSessionEnd = (SessionStatus, bool, Vec<String>);

    fn create_test_input(notification_type: Option<&str>) -> HookInput {
        create_test_input_with_source(notification_type, None)
    }

    fn load_agent_status_state(sessions_dir: &Path) -> (Option<AgentStatus>, bool, SessionStatus) {
        let session = store::load_session_from(sessions_dir, "test-123")
            .expect("session should load")
            .expect("session should exist");
        (
            session.agent_status,
            session.agent_status_clear_pending,
            session.status,
        )
    }

    fn create_test_input_with_source(
        notification_type: Option<&str>,
        source: Option<&str>,
    ) -> HookInput {
        create_test_input_with_session_and_source("test-123", notification_type, source)
    }

    fn create_test_input_with_session_and_source(
        session_id: &str,
        notification_type: Option<&str>,
        source: Option<&str>,
    ) -> HookInput {
        let mut json_parts = vec![
            format!(r#""session_id":"{session_id}""#),
            r#""cwd":"/tmp/test""#.to_string(),
        ];
        if let Some(t) = notification_type {
            json_parts.push(format!(r#""notification_type":"{}""#, t));
        }
        if let Some(s) = source {
            json_parts.push(format!(r#""source":"{}""#, s));
        }
        let json = format!("{{{}}}", json_parts.join(","));
        serde_json::from_str(&json).expect("valid JSON")
    }

    fn create_test_input_with_tool(tool_name: &str, tool_input_json: Option<&str>) -> HookInput {
        let tool_input = match tool_input_json {
            Some(json) => format!(r#","tool_input":{}"#, json),
            None => String::new(),
        };
        let json = format!(
            r#"{{"session_id":"test-123","cwd":"/tmp/test","tool_name":"{}"{}}}"#,
            tool_name, tool_input
        );
        serde_json::from_str(&json).expect("valid JSON")
    }

    #[test]
    fn claude_permission_request_registers_original_tool_input_for_watch_web() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();
        let input = create_test_input_with_tool(
            "AskUserQuestion",
            Some(
                r#"{"questions":[{"question":"Which output format?","options":[{"label":"Option A"}]}]}"#,
            ),
        );
        process_hook_event_impl(
            HookEvent::PermissionRequest,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("permission request should save");
        let session = store::load_session_from(sessions_dir, "test-123")
            .expect("session should load")
            .expect("session should exist");
        let request_id = session
            .pending_permission_request_ids
            .get(MAIN_THREAD_AGENT_KEY)
            .expect("request ID should be recorded");

        let request = normalize_permission_request_timestamp(
            store::permission_request_data(sessions_dir, "test-123", request_id)
                .expect("request data should load"),
        );
        assert_eq!(
            request,
            Some(store::PermissionRequestData {
                tool_name: Some("AskUserQuestion".to_string()),
                tool_input: serde_json::json!({
                    "questions": [{
                        "question": "Which output format?",
                        "options": [{ "label": "Option A" }],
                    }],
                }),
                pending: true,
                requested_at: Some(Utc.timestamp_opt(0, 0).unwrap()),
            }),
        );
    }

    #[test]
    fn claude_subagent_permission_request_registers_its_tool_input_for_watch_web() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();
        let input = serde_json::from_value(serde_json::json!({
            "session_id": "test-123",
            "cwd": "/tmp/test",
            "agent_id": "agent-fixture",
            "tool_name": "Bash",
            "tool_input": { "command": "echo fictional" },
        }))
        .expect("subagent permission input should deserialize");

        process_hook_event_impl(
            HookEvent::PermissionRequest,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("subagent permission request should save");

        let session = store::load_session_from(sessions_dir, "test-123")
            .expect("session should load")
            .expect("session should exist");
        let request_id = session
            .pending_permission_request_ids
            .get("agent-fixture")
            .expect("subagent request ID should be recorded");

        let request = normalize_permission_request_timestamp(
            store::permission_request_data(sessions_dir, "test-123", request_id)
                .expect("subagent request data should load"),
        );
        assert_eq!(
            request,
            Some(store::PermissionRequestData {
                tool_name: Some("Bash".to_string()),
                tool_input: serde_json::json!({ "command": "echo fictional" }),
                pending: true,
                requested_at: Some(Utc.timestamp_opt(0, 0).unwrap()),
            }),
        );
    }

    #[test]
    fn claude_question_tool_resolution_ends_the_permission_wait_without_output() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();
        process_hook_event_impl(
            HookEvent::PermissionRequest,
            create_test_input_with_tool(
                "AskUserQuestion",
                Some(
                    r#"{"questions":[{"question":"Which format?","options":[{"label":"Plain"}]}]}"#,
                ),
            ),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("permission request should save");
        let session = store::load_session_from(sessions_dir, "test-123")
            .expect("session should load")
            .expect("session should exist");
        let request_id = session
            .pending_permission_request_ids
            .get(MAIN_THREAD_AGENT_KEY)
            .expect("request ID should be recorded")
            .clone();
        let mut waiter = store::PermissionRequestWaiter::open(sessions_dir)
            .expect("permission waiter should open");
        assert_eq!(
            waiter
                .poll("test-123", MAIN_THREAD_AGENT_KEY, &request_id)
                .expect("pending question should be visible"),
            store::PermissionRequestWait::Pending,
        );
        process_hook_event_impl(
            HookEvent::PostToolUse,
            create_test_input_with_tool(
                "AskUserQuestion",
                Some(
                    r#"{"questions":[{"question":"Which format?","options":[{"label":"Plain"}]}]}"#,
                ),
            ),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("tool resolution should save");
        let mut output = Vec::new();
        permission_request::wait_for_request(
            Engine::Claude,
            None,
            sessions_dir,
            "test-123",
            &mut output,
        )
        .expect("resolved question should not emit a decision");

        assert_eq!(
            (
                store::permission_request_data(sessions_dir, "test-123", &request_id)
                    .expect("request lookup should succeed"),
                output,
            ),
            (None, Vec::new()),
        );
    }

    #[test]
    fn session_start_persists_the_marker_across_resume() {
        let temp_dir = tempfile::TempDir::new().expect("temporary directory should be created");
        let sessions_dir = temp_dir.path();
        let input = create_test_input_with_session_and_source("fixture-session-id", None, None);
        process_hook_event_impl(
            HookEvent::SessionStart,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("SessionStart should save the session and marker");
        let marker = store::watch_web_user_marker_from(sessions_dir, "fixture-session-id")
            .expect("marker should load");
        let resume_input =
            create_test_input_with_session_and_source("fixture-session-id", None, Some("resume"));
        process_hook_event_impl(
            HookEvent::SessionStart,
            resume_input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("resume should preserve the marker");

        assert_eq!(
            (
                marker.clone().is_some(),
                store::watch_web_user_marker_from(sessions_dir, "fixture-session-id")
                    .expect("resumed marker should load"),
            ),
            (true, marker),
        );
    }

    #[test]
    fn session_start_persists_launch_id_from_environment() {
        let temp_dir = tempfile::TempDir::new().expect("temporary directory should be created");
        let env = EnvVars {
            session_launch_id: Some("launch-fixture".to_string()),
            ..EnvVars::default()
        };
        process_hook_event_impl_with_env(
            HookEvent::SessionStart,
            create_test_input(None),
            temp_dir.path(),
            &SideEffects::none(),
            None,
            env,
        )
        .expect("session-start should save the session");
        let session = store::load_session_from(temp_dir.path(), "test-123")
            .expect("session should load")
            .expect("session should exist");
        let mut actual = serde_json::to_value(session).expect("session should serialize");
        actual["created_at"] = serde_json::json!("<timestamp>");
        actual["updated_at"] = serde_json::json!("<timestamp>");

        let mut expected = create_test_session(None);
        expected.launch_id = Some("launch-fixture".to_string());
        let mut expected =
            serde_json::to_value(expected).expect("expected session should serialize");
        expected["created_at"] = serde_json::json!("<timestamp>");
        expected["updated_at"] = serde_json::json!("<timestamp>");

        assert_eq!(actual, expected);
    }

    #[rstest]
    #[case::without_initial_prompt(Some(false), SessionStatus::Stopped)]
    #[case::with_initial_prompt(Some(true), SessionStatus::Running)]
    #[case::legacy_launch_without_marker(None, SessionStatus::Running)]
    fn watch_web_startup_status_matches_initial_prompt_presence(
        #[case] has_initial_prompt: Option<bool>,
        #[case] expected_status: SessionStatus,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temporary directory should be created");
        let env = EnvVars {
            session_launch_id: Some("launch-fixture".to_string()),
            session_has_initial_prompt: has_initial_prompt,
            ..EnvVars::default()
        };
        let option_writes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let resolve_calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let session_start_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let classification_checks = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let pane_info = tmux::PaneInfo {
            session_name: "main".to_string(),
            window_name: "claude".to_string(),
            window_index: 0,
            pane_id: "%42".to_string(),
        };
        let side_effects = SideEffects {
            pane_binding: Some(std::sync::Arc::new(RecordingPaneBinding {
                pane_info,
                option_writes: option_writes.clone(),
                resolve_calls: resolve_calls.clone(),
                session_start_calls,
                classification_checks: classification_checks.clone(),
                fallback_has_parent_agent: std::sync::Arc::new(std::sync::Mutex::new(
                    std::collections::VecDeque::new(),
                )),
            })),
            ..SideEffects::none()
        };
        let result = process_hook_event_impl_with_env(
            HookEvent::SessionStart,
            create_test_input_with_source(None, Some("startup")),
            temp_dir.path(),
            &side_effects,
            None,
            env,
        )
        .expect("startup should save the session");
        let session = store::load_session_from(temp_dir.path(), "test-123")
            .expect("session should load")
            .expect("session should exist");
        let mut actual = serde_json::to_value(session).expect("session should serialize");

        let mut expected = create_test_session(None);
        expected.launch_id = Some("launch-fixture".to_string());
        expected.last_prompted_at = (has_initial_prompt == Some(true)).then_some(Utc::now());
        expected.tmux_info = Some(TmuxInfo {
            session_name: "main".to_string(),
            window_name: "claude".to_string(),
            window_index: 0,
            pane_id: "%42".to_string(),
            socket_path: Some("test-socket".to_string()),
        });
        expected.status = expected_status;
        expected.read_at = (expected_status == SessionStatus::Stopped).then_some(Utc::now());
        let mut expected = serde_json::to_value(expected).expect("session should serialize");
        normalize_session_timestamps(&mut actual);
        normalize_session_timestamps(&mut expected);

        assert_eq!(
            (
                result,
                actual,
                option_writes
                    .lock()
                    .expect("pane option writes lock should not be poisoned")
                    .clone(),
            ),
            (
                ProcessResult::SessionSaved,
                expected,
                vec![(
                    "%42".to_string(),
                    TMUX_SESSION_OPTION.to_string(),
                    "test-123".to_string(),
                )],
            ),
        );
    }

    #[test]
    fn hook_reuses_session_pane_classification_and_retries_unknown_state() {
        let temp_dir = tempfile::TempDir::new().expect("temporary directory should be created");
        let resolve_calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let session_start_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let classification_checks = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let side_effects = SideEffects {
            pane_binding: Some(std::sync::Arc::new(RecordingPaneBinding {
                pane_info: tmux::PaneInfo {
                    session_name: "main".to_string(),
                    window_name: "claude".to_string(),
                    window_index: 0,
                    pane_id: "%42".to_string(),
                },
                option_writes: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
                resolve_calls: resolve_calls.clone(),
                session_start_calls,
                classification_checks: classification_checks.clone(),
                fallback_has_parent_agent: std::sync::Arc::new(std::sync::Mutex::new(
                    std::collections::VecDeque::from([None, Some(false)]),
                )),
            })),
            ..SideEffects::none()
        };
        process_hook_event_impl_with_env(
            HookEvent::SessionStart,
            create_test_input_with_source(None, Some("startup")),
            temp_dir.path(),
            &side_effects,
            None,
            EnvVars {
                session_launch_id: Some("launch-fixture".to_string()),
                ..EnvVars::default()
            },
        )
        .expect("startup should save the session classification");

        process_hook_event_impl_with_env(
            HookEvent::PostToolUse,
            create_test_input_with_source(None, None),
            temp_dir.path(),
            &side_effects,
            None,
            EnvVars::default(),
        )
        .expect("tool event should use the saved pane classification");
        let session = store::load_session_from(temp_dir.path(), "test-123")
            .expect("session should load")
            .expect("session should exist");
        assert_eq!(
            (
                store::load_hook_session_state_from(temp_dir.path(), "test-123")
                    .expect("hook state should load")
                    .1,
                resolve_calls
                    .lock()
                    .expect("pane binding resolve calls lock should not be poisoned")
                    .clone(),
                session.tmux_info.map(|info| info.pane_id),
            ),
            (
                Some(false),
                vec![(true, None), (false, Some(false))],
                Some("%42".to_string()),
            ),
        );

        let mut subagent_input = create_test_input_with_source(None, None);
        subagent_input.agent_id = Some("fixture-agent-cobalt".to_string());
        process_hook_event_impl_with_env(
            HookEvent::PostToolUse,
            subagent_input,
            temp_dir.path(),
            &side_effects,
            None,
            EnvVars::default(),
        )
        .expect("a subagent should reuse the session classification");
        store::set_has_parent_agent_process_from(temp_dir.path(), "test-123", None)
            .expect("session classification should be unavailable");
        process_hook_event_impl_with_env(
            HookEvent::PostToolUse,
            create_test_input_with_source(None, None),
            temp_dir.path(),
            &side_effects,
            None,
            EnvVars::default(),
        )
        .expect("missing classification should trigger one fallback check");
        process_hook_event_impl_with_env(
            HookEvent::PostToolUse,
            create_test_input_with_source(None, None),
            temp_dir.path(),
            &side_effects,
            None,
            EnvVars::default(),
        )
        .expect("the next fallback should recover the classification");
        process_hook_event_impl_with_env(
            HookEvent::PostToolUse,
            create_test_input_with_source(None, None),
            temp_dir.path(),
            &side_effects,
            None,
            EnvVars::default(),
        )
        .expect("a recovered classification should be reused");
        let session = store::load_session_from(temp_dir.path(), "test-123")
            .expect("session should load")
            .expect("session should exist");
        assert_eq!(
            (
                store::load_hook_session_state_from(temp_dir.path(), "test-123")
                    .expect("hook state should load")
                    .1,
                resolve_calls
                    .lock()
                    .expect("pane binding resolve calls lock should not be poisoned")
                    .clone(),
                classification_checks.load(std::sync::atomic::Ordering::Relaxed),
                session.tmux_info.map(|info| info.pane_id),
            ),
            (
                Some(false),
                vec![
                    (true, None),
                    (false, Some(false)),
                    (false, Some(false)),
                    (false, None),
                    (false, None),
                    (false, Some(false)),
                ],
                2,
                Some("%42".to_string()),
            ),
        );

        process_hook_event_impl_with_env(
            HookEvent::SessionStart,
            create_test_input_with_source(None, None),
            temp_dir.path(),
            &side_effects,
            None,
            EnvVars::default(),
        )
        .expect("a later SessionStart should refresh the saved classification");
        assert_eq!(
            (
                store::load_hook_session_state_from(temp_dir.path(), "test-123")
                    .expect("hook state should load")
                    .1,
                resolve_calls
                    .lock()
                    .expect("pane binding resolve calls lock should not be poisoned")
                    .clone(),
            ),
            (
                Some(true),
                vec![
                    (true, None),
                    (false, Some(false)),
                    (false, Some(false)),
                    (false, None),
                    (false, None),
                    (false, Some(false)),
                    (true, None),
                ],
            ),
        );
    }

    #[rstest]
    #[case::session_start(HookEvent::SessionStart, None, None, Some(SessionStatus::Running))]
    #[case::session_start_startup(
        HookEvent::SessionStart,
        None,
        Some("startup"),
        Some(SessionStatus::Running)
    )]
    #[case::session_start_resume(
        HookEvent::SessionStart,
        None,
        Some("resume"),
        Some(SessionStatus::Stopped)
    )]
    #[case::session_start_clear(
        HookEvent::SessionStart,
        None,
        Some("clear"),
        Some(SessionStatus::Running)
    )]
    #[case::session_start_compact(HookEvent::SessionStart, None, Some("compact"), None)]
    #[case::pre_compact(HookEvent::PreCompact, None, None, None)]
    #[case::user_prompt_submit(
        HookEvent::UserPromptSubmit,
        None,
        None,
        Some(SessionStatus::Running)
    )]
    #[case::pre_tool_use(HookEvent::PreToolUse, None, None, Some(SessionStatus::Running))]
    #[case::post_tool_use(HookEvent::PostToolUse, None, None, Some(SessionStatus::Running))]
    #[case::post_model_switch(HookEvent::PostModelSwitch, None, None, None)]
    #[case::permission_request(
        HookEvent::PermissionRequest,
        None,
        None,
        Some(SessionStatus::WaitingInput)
    )]
    #[case::permission_denied(HookEvent::PermissionDenied, None, None, None)]
    #[case::stop(HookEvent::Stop, None, None, Some(SessionStatus::Stopped))]
    #[case::interrupt(HookEvent::Interrupt, None, None, Some(SessionStatus::Stopped))]
    #[case::stop_failure(HookEvent::StopFailure, None, None, Some(SessionStatus::Failed))]
    #[case::notification_unknown(HookEvent::Notification, Some("info"), None, None)]
    #[case::notification_missing_type(HookEvent::Notification, None, None, None)]
    #[case::notification_permission(
        HookEvent::Notification,
        Some("permission_prompt"),
        None,
        Some(SessionStatus::WaitingInput)
    )]
    #[case::notification_idle(
        HookEvent::Notification,
        Some("idle_prompt"),
        None,
        Some(SessionStatus::Stopped)
    )]
    fn test_determine_status(
        #[case] event: HookEvent,
        #[case] notification_type: Option<&str>,
        #[case] source: Option<&str>,
        #[case] expected: Option<SessionStatus>,
    ) {
        let input = create_test_input_with_source(notification_type, source);
        let result = determine_status(event, &input);
        assert_eq!(result, expected);
    }

    #[fixture]
    fn hook_status_sessions_dir() -> tempfile::TempDir {
        tempfile::TempDir::new().expect("temp dir")
    }

    #[fixture]
    fn compacting_hook_sessions_dir() -> tempfile::TempDir {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        process_hook_event_without_instruction(
            HookEvent::PreCompact,
            create_test_input(None),
            temp_dir.path(),
            &SideEffects::none(),
        )
        .expect("pre-compact hook should succeed");
        temp_dir
    }

    #[rstest]
    #[case::pre_tool_use_after_stop(HookEvent::PreToolUse, SessionStatus::Stopped)]
    #[case::pre_tool_use_while_running(HookEvent::PreToolUse, SessionStatus::Running)]
    #[case::post_tool_use_after_stop(HookEvent::PostToolUse, SessionStatus::Stopped)]
    #[case::post_tool_use_while_running(HookEvent::PostToolUse, SessionStatus::Running)]
    #[case::stop_after_main_activity(HookEvent::Stop, SessionStatus::Running)]
    #[case::stop_failure_after_main_stop(HookEvent::StopFailure, SessionStatus::Stopped)]
    fn agent_event_preserves_main_thread_status(
        #[case] event: HookEvent,
        #[case] initial_status: SessionStatus,
        hook_status_sessions_dir: tempfile::TempDir,
    ) {
        let sessions_dir = hook_status_sessions_dir.path();

        save_test_session(sessions_dir, "agent-event-sess", |session| {
            session.status = initial_status;
        });

        let mut input = create_test_input_with_session_and_source("agent-event-sess", None, None);
        input.agent_id = Some("agent-a".to_string());
        process_hook_event_impl(event, input, sessions_dir, &SideEffects::none())
            .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "agent-event-sess")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, initial_status);
    }

    #[rstest]
    #[case::unknown_notification_after_stop(Some("future_prompt"), SessionStatus::Stopped)]
    #[case::missing_type_while_running(None, SessionStatus::Running)]
    fn unknown_notification_preserves_session_status(
        #[case] notification_type: Option<&str>,
        #[case] initial_status: SessionStatus,
        hook_status_sessions_dir: tempfile::TempDir,
    ) {
        let sessions_dir = hook_status_sessions_dir.path();

        save_test_session(sessions_dir, "unknown-notif-sess", |session| {
            session.status = initial_status;
        });

        let input = create_test_input_with_session_and_source(
            "unknown-notif-sess",
            notification_type,
            None,
        );
        process_hook_event_impl(
            HookEvent::Notification,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "unknown-notif-sess")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, initial_status);
    }

    #[test]
    fn stop_failure_persists_failed_until_the_next_prompt() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        let sessions_dir = temp_dir.path();
        let failure_message = "The request could not be completed.";
        let failure_input: HookInput = serde_json::from_value(serde_json::json!({
            "session_id": "failed-session",
            "cwd": "/tmp/example",
            "error": "simulated_failure",
            "error_details": "simulated provider response",
            "last_assistant_message": failure_message,
        }))
        .expect("stop-failure payload should deserialize");

        let result = process_hook_event_impl(
            HookEvent::StopFailure,
            failure_input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("stop-failure hook should succeed");
        let after_failure = store::load_session_from(sessions_dir, "failed-session")
            .expect("session should load")
            .expect("session should exist");

        process_hook_event_impl(
            HookEvent::Notification,
            create_test_input_with_session_and_source("failed-session", Some("idle_prompt"), None),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("idle-prompt notification should succeed");
        let after_idle_prompt = store::load_session_from(sessions_dir, "failed-session")
            .expect("session should load")
            .expect("session should exist");

        process_hook_event_impl(
            HookEvent::UserPromptSubmit,
            create_test_input_with_session_and_source("failed-session", None, None),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("user-prompt-submit hook should succeed");
        let after_prompt = store::load_session_from(sessions_dir, "failed-session")
            .expect("session should load")
            .expect("session should exist");

        assert_eq!(
            (
                result,
                after_failure.status,
                after_failure.last_message,
                after_idle_prompt.status,
                after_prompt.status,
            ),
            (
                ProcessResult::SessionSaved,
                SessionStatus::Failed,
                Some(failure_message.to_string()),
                SessionStatus::Failed,
                SessionStatus::Running,
            )
        );
    }

    #[rstest]
    #[case::session_start("session-start", HookEvent::SessionStart)]
    #[case::pre_compact("pre-compact", HookEvent::PreCompact)]
    #[case::user_prompt_submit("user-prompt-submit", HookEvent::UserPromptSubmit)]
    #[case::pre_tool_use("pre-tool-use", HookEvent::PreToolUse)]
    #[case::post_tool_use("post-tool-use", HookEvent::PostToolUse)]
    #[case::permission_request("permission-request", HookEvent::PermissionRequest)]
    #[case::permission_denied("permission-denied", HookEvent::PermissionDenied)]
    #[case::notification("notification", HookEvent::Notification)]
    #[case::stop("stop", HookEvent::Stop)]
    #[case::stop_failure("stop-failure", HookEvent::StopFailure)]
    #[case::interrupt("interrupt", HookEvent::Interrupt)]
    #[case::post_model_switch("post-model-switch", HookEvent::PostModelSwitch)]
    #[case::session_end("session-end", HookEvent::SessionEnd)]
    fn test_hook_event_parsing(#[case] event: &str, #[case] expected: HookEvent) {
        assert_eq!(HookEvent::from_str(event).expect("valid event"), expected);
    }

    #[test]
    fn permission_denied_records_operation_without_changing_session_status() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();
        save_test_session(sessions_dir, "denied-session", |session| {
            session.status = SessionStatus::WaitingInput;
            session
                .pending_permission_agent_ids
                .insert(MAIN_THREAD_AGENT_KEY.to_string());
            session.pending_permission_request_ids.insert(
                MAIN_THREAD_AGENT_KEY.to_string(),
                "pending-request-fixture".to_string(),
            );
        });
        let input = serde_json::from_value(serde_json::json!({
            "session_id": "denied-session",
            "cwd": "/tmp/test",
            "tool_name": "Bash",
            "tool_input": { "command": "printf fixture" },
            "tool_use_id": "tool-call-fixture",
            "reason": "[Sensitive Operation]",
        }))
        .expect("PermissionDenied input should deserialize");

        let result = process_hook_event_impl(
            HookEvent::PermissionDenied,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("PermissionDenied hook should succeed");
        let session = store::load_session_from(sessions_dir, "denied-session")
            .expect("session should load")
            .expect("session should exist");
        let denied = store::permission_denied_operations_from(sessions_dir, "denied-session")
            .expect("denied operation should load");

        assert_eq!(
            (
                result,
                session.status,
                session.pending_permission_agent_ids,
                session.pending_permission_request_ids,
                denied
                    .into_iter()
                    .map(|operation| (
                        operation.seq,
                        operation.tool_use_id,
                        operation.tool_name,
                        operation.tool_input,
                        operation.reason,
                        operation.resolved_at.is_some(),
                    ))
                    .collect::<Vec<_>>(),
            ),
            (
                ProcessResult::SessionSaved,
                SessionStatus::WaitingInput,
                BTreeSet::new(),
                std::collections::BTreeMap::new(),
                vec![(
                    1,
                    Some("tool-call-fixture".to_string()),
                    "Bash".to_string(),
                    serde_json::json!({ "command": "printf fixture" }),
                    Some("[Sensitive Operation]".to_string()),
                    false,
                )],
            ),
        );
    }

    struct PermissionDeniedRetryCase {
        event: HookEvent,
        engine: Engine,
        event_session_id: &'static str,
        tool_name: &'static str,
        denied_tool_name: Option<&'static str>,
        tool_input: serde_json::Value,
        denied_tool_input: Option<serde_json::Value>,
        reason: &'static str,
        denial_count: usize,
        expected: Vec<(i64, bool, Option<store::PermissionDeniedResolution>)>,
    }

    #[rstest]
    #[case::claude_retry(PermissionDeniedRetryCase {
        event: HookEvent::PostToolUse,
        engine: Engine::Claude,
        event_session_id: "retry-session",
        tool_name: "Bash",
        denied_tool_name: None,
        tool_input: serde_json::json!({"command": "printf fixture"}),
        denied_tool_input: None,
        reason: "Classifier unavailable",
        denial_count: 1,
        expected: vec![(1, true, Some(store::PermissionDeniedResolution::Approved))],
    })]
    #[case::codex_retry(PermissionDeniedRetryCase {
        event: HookEvent::PostToolUse,
        engine: Engine::Codex,
        event_session_id: "retry-session",
        tool_name: "Bash",
        denied_tool_name: None,
        tool_input: serde_json::json!({"command": "printf fixture"}),
        denied_tool_input: None,
        reason: "Classifier unavailable",
        denial_count: 1,
        expected: vec![(1, true, Some(store::PermissionDeniedResolution::Approved))],
    })]
    #[case::multiple_matching_denials(PermissionDeniedRetryCase {
        event: HookEvent::PostToolUse,
        engine: Engine::Claude,
        event_session_id: "retry-session",
        tool_name: "Bash",
        denied_tool_name: None,
        tool_input: serde_json::json!({"command": "printf fixture"}),
        denied_tool_input: None,
        reason: "Classifier unavailable",
        denial_count: 2,
        expected: vec![
            (1, true, Some(store::PermissionDeniedResolution::Approved)),
            (2, true, Some(store::PermissionDeniedResolution::Approved)),
        ],
    })]
    #[case::different_session(PermissionDeniedRetryCase {
        event: HookEvent::PostToolUse,
        engine: Engine::Claude,
        event_session_id: "other-session",
        tool_name: "Bash",
        denied_tool_name: None,
        tool_input: serde_json::json!({"command": "printf fixture"}),
        denied_tool_input: None,
        reason: "Classifier unavailable",
        denial_count: 1,
        expected: vec![(1, false, None)],
    })]
    #[case::different_tool_input(PermissionDeniedRetryCase {
        event: HookEvent::PostToolUse,
        engine: Engine::Claude,
        event_session_id: "retry-session",
        tool_name: "Bash",
        denied_tool_name: None,
        tool_input: serde_json::json!({"command": "printf other"}),
        denied_tool_input: None,
        reason: "Classifier unavailable",
        denial_count: 1,
        expected: vec![(1, false, None)],
    })]
    #[case::different_tool_name(PermissionDeniedRetryCase {
        event: HookEvent::PostToolUse,
        engine: Engine::Claude,
        event_session_id: "retry-session",
        tool_name: "Read",
        denied_tool_name: None,
        tool_input: serde_json::json!({"command": "printf fixture"}),
        denied_tool_input: None,
        reason: "Classifier unavailable",
        denial_count: 1,
        expected: vec![(1, false, None)],
    })]
    #[case::no_successful_tool_result(PermissionDeniedRetryCase {
        event: HookEvent::PreToolUse,
        engine: Engine::Claude,
        event_session_id: "retry-session",
        tool_name: "Bash",
        denied_tool_name: None,
        tool_input: serde_json::json!({"command": "printf fixture"}),
        denied_tool_input: None,
        reason: "Classifier unavailable",
        denial_count: 1,
        expected: vec![(1, false, None)],
    })]
    #[case::classified_denial(PermissionDeniedRetryCase {
        event: HookEvent::PostToolUse,
        engine: Engine::Claude,
        event_session_id: "retry-session",
        tool_name: "Bash",
        denied_tool_name: None,
        tool_input: serde_json::json!({"command": "printf fixture"}),
        denied_tool_input: None,
        reason: "[Destructive Operation]",
        denial_count: 1,
        expected: vec![(1, false, None)],
    })]
    #[case::claude_bash_reworded_description(PermissionDeniedRetryCase {
        event: HookEvent::PostToolUse,
        engine: Engine::Claude,
        event_session_id: "retry-session",
        tool_name: "Bash",
        denied_tool_name: None,
        tool_input: serde_json::json!({
            "command": "printf fixture",
            "description": "Print the fixture",
        }),
        denied_tool_input: Some(serde_json::json!({
            "command": "printf fixture",
            "description": "Run the fixture command",
        })),
        reason: "Classifier unavailable",
        denial_count: 1,
        expected: vec![(1, true, Some(store::PermissionDeniedResolution::Approved))],
    })]
    #[case::codex_bash_reworded_description(PermissionDeniedRetryCase {
        event: HookEvent::PostToolUse,
        engine: Engine::Codex,
        event_session_id: "retry-session",
        tool_name: "Bash",
        denied_tool_name: None,
        tool_input: serde_json::json!({
            "command": "printf fixture",
            "description": "Print the fixture",
        }),
        denied_tool_input: Some(serde_json::json!({
            "command": "printf fixture",
            "description": "Run the fixture command",
        })),
        reason: "Classifier unavailable",
        denial_count: 1,
        expected: vec![(1, true, Some(store::PermissionDeniedResolution::Approved))],
    })]
    #[case::non_bash_input_remains_exact(PermissionDeniedRetryCase {
        event: HookEvent::PostToolUse,
        engine: Engine::Claude,
        event_session_id: "retry-session",
        tool_name: "Agent",
        denied_tool_name: Some("Agent"),
        tool_input: serde_json::json!({
            "description": "Inspect the project",
            "prompt": "Summarize the project structure",
        }),
        denied_tool_input: Some(serde_json::json!({
            "description": "Review the repository",
            "prompt": "Summarize the project structure",
        })),
        reason: "Classifier unavailable",
        denial_count: 1,
        expected: vec![(1, false, None)],
    })]
    fn matching_successful_retry_resolves_only_unclassified_denials(
        #[case] scenario: PermissionDeniedRetryCase,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();
        let mut retry_session = create_test_session(None);
        retry_session.session_id = "retry-session".to_string();
        store::save_session_to(sessions_dir, &retry_session).expect("session should be saved");
        let default_denied_input = serde_json::json!({"command": "printf fixture"});
        let denied_input = scenario
            .denied_tool_input
            .as_ref()
            .unwrap_or(&default_denied_input);
        let denied_tool_name = scenario.denied_tool_name.unwrap_or("Bash");
        for seq in 1..=scenario.denial_count {
            let tool_use_id = format!("denied-tool-call-{seq}");
            store::add_permission_denied_from(
                sessions_dir,
                "retry-session",
                Some(&tool_use_id),
                denied_tool_name,
                denied_input,
                Some(scenario.reason),
            )
            .expect("denial should be recorded");
        }
        let mut input: HookInput = serde_json::from_value(serde_json::json!({
            "session_id": scenario.event_session_id,
            "cwd": "/tmp/test",
            "tool_name": scenario.tool_name,
            "tool_input": scenario.tool_input,
        }))
        .expect("hook input should deserialize");
        input.engine = scenario.engine;

        process_hook_event_impl(scenario.event, input, sessions_dir, &SideEffects::none())
            .expect("hook should succeed");
        let denied = store::permission_denied_operations_from(sessions_dir, "retry-session")
            .expect("denial should load");

        assert_eq!(
            denied
                .into_iter()
                .map(|operation| (
                    operation.seq,
                    operation.resolved_at.is_some(),
                    operation.resolution
                ))
                .collect::<Vec<_>>(),
            scenario.expected,
        );
    }

    #[test]
    fn test_hook_event_parsing_rejects_unknown_event() {
        assert!(HookEvent::from_str("unknown").is_err());
    }

    #[test]
    fn pre_compact_marks_session_until_compaction_or_turn_ends() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        let sessions_dir = temp_dir.path();

        process_hook_event_without_instruction(
            HookEvent::PreCompact,
            create_test_input(None),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("pre-compact hook should succeed");
        assert_eq!(
            store::watch_web_session_states_from(sessions_dir)
                .expect("watch-web state should load")
                .first()
                .map(|state| state.is_compacting),
            Some(true),
        );

        process_hook_event_without_instruction(
            HookEvent::SessionStart,
            create_test_input_with_source(None, Some("compact")),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("compaction SessionStart hook should succeed");
        assert_eq!(
            store::watch_web_session_states_from(sessions_dir)
                .expect("watch-web state should load")
                .first()
                .map(|state| state.is_compacting),
            Some(false),
        );
    }

    #[rstest]
    #[case::user_prompt_submit(HookEvent::UserPromptSubmit, None, None, Vec::new())]
    #[case::subagent_prompt_submit(
        HookEvent::UserPromptSubmit,
        None,
        Some("fixture-agent"),
        vec!["until-done-session".to_owned()]
    )]
    #[case::compact_session_start(
        HookEvent::SessionStart,
        Some("compact"),
        None,
        vec!["until-done-session".to_owned()]
    )]
    #[case::resume_session_start(HookEvent::SessionStart, Some("resume"), None, Vec::new())]
    fn until_done_needs_action_clears_for_user_prompts_but_survives_compaction(
        #[case] event: HookEvent,
        #[case] source: Option<&str>,
        #[case] agent_id: Option<&str>,
        #[case] expected: Vec<String>,
        hook_status_sessions_dir: tempfile::TempDir,
    ) {
        let sessions_dir = hook_status_sessions_dir.path();
        save_test_session(sessions_dir, "until-done-session", |session| {
            session.status = SessionStatus::Stopped;
        });
        store::set_watch_web_until_done_needs_action_from(
            sessions_dir,
            "until-done-session",
            "sample-task-id",
            true,
        )
        .expect("needs-action state should save");
        let mut input =
            create_test_input_with_session_and_source("until-done-session", None, source);
        input.agent_id = agent_id.map(str::to_owned);
        if event == HookEvent::UserPromptSubmit {
            input.prompt = Some("Continue with the sample task.".to_owned());
        }

        process_hook_event_without_instruction(event, input, sessions_dir, &SideEffects::none())
            .expect("hook should save the session");

        assert_eq!(
            store::watch_web_until_done_needs_action_from(
                sessions_dir,
                &["until-done-session".to_owned()],
            )
            .expect("needs-action state should load"),
            expected,
        );
    }

    #[rstest]
    fn idle_compaction_preserves_stopped_session_status(
        hook_status_sessions_dir: tempfile::TempDir,
    ) {
        let sessions_dir = hook_status_sessions_dir.path();
        save_test_session(sessions_dir, "idle-compaction-session", |session| {
            session.status = SessionStatus::Stopped;
        });

        let mut observed_statuses = Vec::new();
        process_hook_event_without_instruction(
            HookEvent::PreCompact,
            create_test_input_with_session_and_source("idle-compaction-session", None, None),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("pre-compact hook should succeed");
        observed_statuses.push(
            store::load_session_from(sessions_dir, "idle-compaction-session")
                .expect("session should load")
                .expect("session should exist")
                .status,
        );

        process_hook_event_without_instruction(
            HookEvent::SessionStart,
            create_test_input_with_session_and_source(
                "idle-compaction-session",
                None,
                Some("compact"),
            ),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("compaction SessionStart hook should succeed");
        observed_statuses.push(
            store::load_session_from(sessions_dir, "idle-compaction-session")
                .expect("session should load")
                .expect("session should exist")
                .status,
        );

        assert_eq!(
            observed_statuses,
            vec![SessionStatus::Stopped, SessionStatus::Stopped],
        );
    }

    #[rstest]
    fn turn_compaction_stops_after_the_turn_finishes(hook_status_sessions_dir: tempfile::TempDir) {
        let sessions_dir = hook_status_sessions_dir.path();
        save_test_session(sessions_dir, "turn-compaction-session", |session| {
            session.status = SessionStatus::Running;
        });

        let mut observed_statuses = Vec::new();
        for event in [
            HookEvent::PreCompact,
            HookEvent::SessionStart,
            HookEvent::Stop,
        ] {
            let source = (event == HookEvent::SessionStart).then_some("compact");
            process_hook_event_without_instruction(
                event,
                create_test_input_with_session_and_source("turn-compaction-session", None, source),
                sessions_dir,
                &SideEffects::none(),
            )
            .expect("compaction lifecycle hook should succeed");
            observed_statuses.push(
                store::load_session_from(sessions_dir, "turn-compaction-session")
                    .expect("session should load")
                    .expect("session should exist")
                    .status,
            );
        }

        assert_eq!(
            observed_statuses,
            vec![
                SessionStatus::Running,
                SessionStatus::Running,
                SessionStatus::Stopped,
            ],
        );
    }

    #[rstest]
    #[case::pre_tool_use(HookEvent::PreToolUse, None, false)]
    #[case::post_tool_use(HookEvent::PostToolUse, None, false)]
    #[case::permission_request(HookEvent::PermissionRequest, None, false)]
    #[case::stop(HookEvent::Stop, None, false)]
    #[case::stop_failure(HookEvent::StopFailure, None, false)]
    #[case::session_end(HookEvent::SessionEnd, None, false)]
    #[case::compaction_start(HookEvent::SessionStart, Some("compact"), false)]
    #[case::interrupt(HookEvent::Interrupt, None, false)]
    #[case::resume(HookEvent::SessionStart, Some("resume"), false)]
    #[case::startup_preserves_marker(HookEvent::SessionStart, Some("startup"), true)]
    fn compaction_state_clears_after_main_thread_tool_and_lifecycle_events(
        #[case] event: HookEvent,
        #[case] source: Option<&str>,
        #[case] expected: bool,
        compacting_hook_sessions_dir: tempfile::TempDir,
    ) {
        let sessions_dir = compacting_hook_sessions_dir.path();

        process_hook_event_without_instruction(
            event,
            create_test_input_with_source(None, source),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("lifecycle hook should succeed");

        assert_eq!(
            store::watch_web_session_states_from(sessions_dir)
                .expect("watch-web state should load")
                .first()
                .map(|state| state.is_compacting),
            Some(expected),
        );
    }

    #[rstest]
    fn main_thread_tool_hook_updates_compaction_with_session_revision(
        compacting_hook_sessions_dir: tempfile::TempDir,
    ) {
        let sessions_dir = compacting_hook_sessions_dir.path();
        let updated_at_before = store::load_session_from(sessions_dir, "test-123")
            .expect("session should load")
            .expect("session should exist")
            .updated_at;
        let revision_before = store::session_store_revision_from(sessions_dir)
            .expect("session store revision should load");

        process_hook_event_without_instruction(
            HookEvent::PreToolUse,
            create_test_input(None),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("tool hook should succeed");

        let revision_after = store::session_store_revision_from(sessions_dir)
            .expect("session store revision should load");
        let is_compacting = store::watch_web_session_states_from(sessions_dir)
            .expect("watch-web state should load")
            .first()
            .map(|state| state.is_compacting);
        let updated_at_after = store::load_session_from(sessions_dir, "test-123")
            .expect("session should load")
            .expect("session should exist")
            .updated_at;

        assert_eq!(
            (
                revision_after - revision_before,
                is_compacting,
                updated_at_after == updated_at_before,
            ),
            (1, Some(false), true)
        );
    }

    #[rstest]
    #[case::pre_tool_use(HookEvent::PreToolUse)]
    #[case::post_tool_use(HookEvent::PostToolUse)]
    fn time_only_tool_hooks_do_not_advance_revision_within_threshold(#[case] event: HookEvent) {
        let temp_dir = tempfile::TempDir::new().expect("session directory should be created");
        let sessions_dir = temp_dir.path();
        let saved_at = Utc::now() - TimeDelta::seconds(10);
        save_test_session(sessions_dir, "time-only-session", |session| {
            session.updated_at = saved_at;
        });
        let revision_before = store::session_store_revision_from(sessions_dir)
            .expect("session store revision should load");

        process_hook_event_without_instruction(
            event,
            create_test_input_with_session_and_source("time-only-session", None, None),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("tool hook should succeed");

        let revision_after = store::session_store_revision_from(sessions_dir)
            .expect("session store revision should load");
        let updated_at_after = store::load_session_from(sessions_dir, "time-only-session")
            .expect("session should load")
            .expect("session should exist")
            .updated_at;

        assert_eq!(
            (revision_after, updated_at_after),
            (revision_before, saved_at)
        );
    }

    #[rstest]
    #[case::pre_tool_use(HookEvent::PreToolUse)]
    #[case::post_tool_use(HookEvent::PostToolUse)]
    fn time_only_tool_hooks_advance_revision_after_threshold(#[case] event: HookEvent) {
        let temp_dir = tempfile::TempDir::new().expect("session directory should be created");
        let sessions_dir = temp_dir.path();
        let saved_at = Utc::now() - TimeDelta::seconds(31);
        save_test_session(sessions_dir, "stale-session", |session| {
            session.updated_at = saved_at;
        });
        let revision_before = store::session_store_revision_from(sessions_dir)
            .expect("session store revision should load");

        process_hook_event_without_instruction(
            event,
            create_test_input_with_session_and_source("stale-session", None, None),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("tool hook should succeed");

        let revision_after = store::session_store_revision_from(sessions_dir)
            .expect("session store revision should load");
        let updated_at_after = store::load_session_from(sessions_dir, "stale-session")
            .expect("session should load")
            .expect("session should exist")
            .updated_at;

        assert_eq!(
            (
                revision_after - revision_before,
                updated_at_after > saved_at
            ),
            (1, true)
        );
    }

    #[test]
    fn tool_hook_saves_other_session_changes_within_threshold() {
        let temp_dir = tempfile::TempDir::new().expect("session directory should be created");
        let sessions_dir = temp_dir.path();
        save_test_session(sessions_dir, "changed-session", |session| {
            session.updated_at = Utc::now() - TimeDelta::seconds(10);
        });
        let revision_before = store::session_store_revision_from(sessions_dir)
            .expect("session store revision should load");
        let mut input = create_test_input_with_session_and_source("changed-session", None, None);
        input.tool_name = Some("FictionalTool".to_string());

        process_hook_event_without_instruction(
            HookEvent::PreToolUse,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("tool hook should succeed");

        let revision_after = store::session_store_revision_from(sessions_dir)
            .expect("session store revision should load");
        let current_tool_name = store::load_session_from(sessions_dir, "changed-session")
            .expect("session should load")
            .expect("session should exist")
            .current_tool_name;

        assert_eq!(
            (revision_after - revision_before, current_tool_name),
            (1, Some("FictionalTool".to_string()))
        );
    }

    #[test]
    fn non_tool_event_saves_timestamp_only_session_within_threshold() {
        let temp_dir = tempfile::TempDir::new().expect("session directory should be created");
        let sessions_dir = temp_dir.path();
        let saved_at = Utc::now() - TimeDelta::seconds(10);
        save_test_session(sessions_dir, "lifecycle-session", |session| {
            session.updated_at = saved_at;
        });
        let revision_before = store::session_store_revision_from(sessions_dir)
            .expect("session store revision should load");

        process_hook_event_without_instruction(
            HookEvent::Notification,
            create_test_input_with_session_and_source("lifecycle-session", None, None),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("hook should succeed");

        let revision_after = store::session_store_revision_from(sessions_dir)
            .expect("session store revision should load");
        let updated_at_after = store::load_session_from(sessions_dir, "lifecycle-session")
            .expect("session should load")
            .expect("session should exist")
            .updated_at;

        assert_eq!(
            (
                revision_after - revision_before,
                updated_at_after > saved_at
            ),
            (1, true)
        );
    }

    #[rstest]
    fn subagent_tool_event_does_not_clear_main_thread_compaction_state(
        compacting_hook_sessions_dir: tempfile::TempDir,
    ) {
        let sessions_dir = compacting_hook_sessions_dir.path();
        let mut input = create_test_input(None);
        input.agent_id = Some("fixture-agent".to_string());
        process_hook_event_without_instruction(
            HookEvent::PreToolUse,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("subagent tool hook should succeed");

        assert_eq!(
            store::watch_web_session_states_from(sessions_dir)
                .expect("watch-web state should load")
                .first()
                .map(|state| state.is_compacting),
            Some(true),
        );
    }

    #[rstest]
    #[case::claude_subagent(Engine::Claude, Some("fixture-agent"))]
    #[case::codex_main_thread(Engine::Codex, None)]
    fn pre_compact_ignores_events_outside_the_claude_main_thread(
        #[case] engine: Engine,
        #[case] agent_id: Option<&str>,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        let sessions_dir = temp_dir.path();
        let mut input = create_test_input(None);
        input.engine = engine;
        input.agent_id = agent_id.map(str::to_string);

        process_hook_event_without_instruction(
            HookEvent::PreCompact,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("pre-compact hook should succeed");

        assert_eq!(
            store::watch_web_session_states_from(sessions_dir)
                .expect("watch-web state should load"),
            Vec::new(),
        );
    }

    #[test]
    fn stop_failure_stays_failed_while_sibling_waits_for_permission() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        let sessions_dir = temp_dir.path();
        let mut permission_input = create_test_input(None);
        permission_input.agent_id = Some("sibling-agent".to_string());
        process_hook_event_impl(
            HookEvent::PermissionRequest,
            permission_input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("sibling permission hook should succeed");

        process_hook_event_impl(
            HookEvent::StopFailure,
            create_test_input(None),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("stop-failure hook should succeed");

        let session = store::load_session_from(sessions_dir, "test-123")
            .expect("session should load")
            .expect("session should exist");
        assert_eq!(
            (session.status, session.pending_permission_agent_ids),
            (
                SessionStatus::Failed,
                BTreeSet::from(["sibling-agent".to_string()]),
            ),
        );
    }

    #[rstest]
    #[case::sdk_cli(Some("sdk-cli"), true)]
    #[case::sdk_other(Some("sdk-py"), true)]
    #[case::interactive_cli(Some("cli"), false)]
    #[case::unset(None, false)]
    fn test_is_headless_entrypoint(#[case] entrypoint: Option<&str>, #[case] expected: bool) {
        assert_eq!(is_headless_entrypoint(entrypoint), expected);
    }

    #[rstest]
    #[case::stop_notifies_without_pending(HookEvent::Stop, false, true)]
    #[case::stop_no_notify_with_pending(HookEvent::Stop, true, false)]
    #[case::interrupt_no_notify(HookEvent::Interrupt, false, false)]
    #[case::permission_request_notifies_without_pending(HookEvent::PermissionRequest, false, true)]
    #[case::permission_request_notifies_with_pending(HookEvent::PermissionRequest, true, true)]
    #[case::notification_no_notify(HookEvent::Notification, false, false)]
    #[case::user_prompt_no_notification(HookEvent::UserPromptSubmit, false, false)]
    #[case::pre_tool_no_notification(HookEvent::PreToolUse, false, false)]
    #[case::post_tool_no_notification(HookEvent::PostToolUse, false, false)]
    fn test_is_notifiable_event(
        #[case] event: HookEvent,
        #[case] has_pending_bg_tasks: bool,
        #[case] expected: bool,
    ) {
        assert_eq!(is_notifiable_event(event, has_pending_bg_tasks), expected);
    }

    #[test]
    fn test_build_notification_stop_event() {
        let input = create_test_input(None);
        let mut session = create_test_session(None);
        session.status = SessionStatus::Stopped;
        let notification =
            build_notification(HookEvent::Stop, &input, &session, &Config::default());

        // Title includes emoji and status
        assert_eq!(notification.title(), "\u{23f9} Claude Code - Stopped");
        // Message falls back to "Session stopped" when no last_message
        assert_eq!(notification.message(), "Session stopped");
        assert_eq!(notification.sound(), Some("Glass"));
        // No subtitle without tmux_info
        assert!(notification.subtitle().is_none());
        assert!(notification.action().is_none());
        // Group is set to session ID
        assert_eq!(notification.group(), Some("test-123"));
    }

    #[test]
    fn test_build_notification_stop_event_with_pending_bg_task_does_not_claim_stopped() {
        // `session.status` (not `event`) drives the body text: a session
        // whose status is `Running` must not get the "Session stopped"
        // fallback, even on a `Stop` event, and there's no last_message to
        // fall back on either.
        let input = create_test_input(None);
        let mut session = create_test_session(None);
        session.status = SessionStatus::Running;
        let notification =
            build_notification(HookEvent::Stop, &input, &session, &Config::default());

        assert_eq!(
            notification.title(),
            "\u{25b6}\u{fe0f} Claude Code - Running"
        );
        assert_eq!(notification.message(), "Notification");
    }

    #[rstest]
    #[case::bash_command(
        "Bash",
        Some(r#"{"command":"cargo test --all"}"#),
        "Bash: cargo test --all"
    )]
    #[case::edit_file_path("Edit", Some(r#"{"file_path":"src/main.rs"}"#), "Edit: src/main.rs")]
    #[case::grep_pattern("Grep", Some(r#"{"pattern":"TODO"}"#), "Grep: TODO")]
    #[case::task_no_input("Task", None, "Task")]
    fn test_build_notification_permission_request_message(
        #[case] tool_name: &str,
        #[case] tool_input_json: Option<&str>,
        #[case] expected_message: &str,
    ) {
        let input = create_test_input_with_tool(tool_name, tool_input_json);
        let mut session = create_test_session(None);
        session.status = SessionStatus::WaitingInput;
        let notification = build_notification(
            HookEvent::PermissionRequest,
            &input,
            &session,
            &Config::default(),
        );

        assert_eq!(notification.title(), "\u{23f3} Claude Code - Waiting");
        assert_eq!(notification.message(), expected_message);
    }

    #[test]
    fn test_build_notification_permission_request_ignores_last_message() {
        let input = create_test_input_with_tool("Bash", Some(r#"{"command":"rm -rf /tmp/test"}"#));
        let mut session = create_test_session(None);
        session.status = SessionStatus::WaitingInput;
        // Even when last_message exists, permission_request should use tool details
        session.last_message = Some("I'll clean up the temp files.".to_string());
        let notification = build_notification(
            HookEvent::PermissionRequest,
            &input,
            &session,
            &Config::default(),
        );

        // Should show tool details, not last assistant message
        assert_eq!(notification.message(), "Bash: rm -rf /tmp/test");
    }

    #[test]
    fn test_build_notification_permission_request_fallback() {
        // Input without tool_name (edge case)
        let input = create_test_input(None);
        let mut session = create_test_session(None);
        session.status = SessionStatus::WaitingInput;
        let notification = build_notification(
            HookEvent::PermissionRequest,
            &input,
            &session,
            &Config::default(),
        );

        // Falls back to generic message
        assert_eq!(notification.message(), "Permission required");
    }

    #[rstest]
    #[case::running(SessionStatus::Running, "\u{25b6}\u{fe0f} Claude Code - Running")]
    #[case::ended(SessionStatus::Ended, "\u{1f3c1} Claude Code - Ended")]
    #[case::waiting(SessionStatus::WaitingInput, "\u{23f3} Claude Code - Waiting")]
    #[case::stopped(SessionStatus::Stopped, "\u{23f9} Claude Code - Stopped")]
    fn test_build_notification_emoji_title(
        #[case] status: SessionStatus,
        #[case] expected_title: &str,
    ) {
        let input = create_test_input(None);
        let mut session = create_test_session(None);
        session.status = status;
        let notification = build_notification(
            HookEvent::Notification,
            &input,
            &session,
            &Config::default(),
        );

        assert_eq!(notification.title(), expected_title);
        assert_eq!(notification.group(), Some("test-123"));
    }

    #[test]
    fn test_build_notification_codex_engine_label() {
        let input = create_test_input(None);
        let mut session = create_test_session(None);
        session.status = SessionStatus::Stopped;
        session.engine = Engine::Codex;
        let notification =
            build_notification(HookEvent::Stop, &input, &session, &Config::default());

        assert_eq!(notification.title(), "\u{23f9} Codex - Stopped");
    }

    #[test]
    fn test_build_notification_fallback_message() {
        let input = create_test_input(None);
        let mut session = create_test_session(None);
        session.status = SessionStatus::Running;
        let notification = build_notification(
            HookEvent::Notification,
            &input,
            &session,
            &Config::default(),
        );

        // Non-stop, non-permission events without last_message fall back to "Notification"
        assert_eq!(notification.message(), "Notification");
    }

    #[test]
    fn test_build_notification_with_last_message() {
        let input = create_test_input(None);
        let mut session = create_test_session(None);
        session.status = SessionStatus::Stopped;
        session.last_message = Some("I've updated the code as requested.".to_string());
        let notification =
            build_notification(HookEvent::Stop, &input, &session, &Config::default());

        // Message uses last_message when available
        assert_eq!(
            notification.message(),
            "I've updated the code as requested."
        );
    }

    #[test]
    fn test_build_notification_with_tmux_info() {
        let input = create_test_input(None);
        let mut session = create_test_session(Some(TmuxInfo {
            session_name: "main".to_string(),
            window_name: "dev".to_string(),
            window_index: 1,
            pane_id: "%123".to_string(),
            socket_path: None,
        }));
        session.status = SessionStatus::Stopped;
        let notification =
            build_notification(HookEvent::Stop, &input, &session, &Config::default());

        // Subtitle should contain session:window (no title since we can't mock Claude sessions)
        assert_eq!(notification.subtitle(), Some("main:dev"));

        // Action should focus the session pane and activate the terminal app
        assert!(notification.action().is_some());
        let action = notification.action().expect("action present");
        assert!(action.command().contains("a agent focus"));
        assert!(action.command().contains("WezTerm"));
    }

    #[test]
    fn test_build_notification_custom_sound() {
        let input = create_test_input(None);
        let mut session = create_test_session(None);
        session.status = SessionStatus::Stopped;
        let mut config = Config::default();
        config.notification.sound = "Ping".to_string();
        let notification = build_notification(HookEvent::Stop, &input, &session, &config);

        assert_eq!(notification.sound(), Some("Ping"));
    }

    #[test]
    fn test_build_notification_silent_sound() {
        let input = create_test_input(None);
        let mut session = create_test_session(None);
        session.status = SessionStatus::Stopped;
        let mut config = Config::default();
        config.notification.sound = String::new();
        let notification = build_notification(HookEvent::Stop, &input, &session, &config);

        // Empty string means no sound
        assert!(notification.sound().is_none());
    }

    #[test]
    fn test_build_notification_custom_focus_app() {
        let input = create_test_input(None);
        let mut session = create_test_session(Some(TmuxInfo {
            session_name: "main".to_string(),
            window_name: "dev".to_string(),
            window_index: 1,
            pane_id: "%123".to_string(),
            socket_path: None,
        }));
        session.status = SessionStatus::Stopped;
        let mut config = Config::default();
        config.editor.focus_app = Some("Alacritty".to_string());
        let notification = build_notification(HookEvent::Stop, &input, &session, &config);

        // Action command should use the configured focus_app
        assert!(notification.action().is_some());
        let action = notification.action().expect("action present");
        assert!(
            action.command().contains("open -a Alacritty"),
            "expected 'open -a Alacritty' in command, got: {}",
            action.command()
        );
    }

    #[rstest]
    #[case::config_disabled_stop(false, HookEvent::Stop, false, false)]
    #[case::config_disabled_permission_request(false, HookEvent::PermissionRequest, false, false)]
    #[case::config_enabled_stop(true, HookEvent::Stop, false, true)]
    #[case::config_enabled_permission_request(true, HookEvent::PermissionRequest, false, true)]
    #[case::config_enabled_non_notifiable_event(true, HookEvent::UserPromptSubmit, false, false)]
    #[case::stop_skipped_with_pending_bg_tasks(true, HookEvent::Stop, true, false)]
    #[case::permission_request_ignores_pending_bg_tasks(
        true,
        HookEvent::PermissionRequest,
        true,
        true
    )]
    fn test_should_notify(
        #[case] config_enabled: bool,
        #[case] event: HookEvent,
        #[case] has_pending_bg_tasks: bool,
        #[case] expected: bool,
    ) {
        let mut config = Config::default();
        config.notification.enabled = config_enabled;

        assert_eq!(
            should_notify(event, has_pending_bg_tasks, &config),
            expected
        );
    }

    #[test]
    fn test_truncate_string() {
        // String within limit
        assert_eq!(truncate_string("hello", 10), "hello");

        // String at exact limit
        assert_eq!(truncate_string("hello", 5), "hello");

        // String exceeds limit
        assert_eq!(truncate_string("hello world", 8), "hello...");

        // Very short limit
        assert_eq!(truncate_string("hello world", 5), "he...");
    }

    #[rstest]
    #[case::stop_preserves_paused(HookEvent::Stop, None, SessionStatus::Paused)]
    #[case::interrupt_preserves_paused(HookEvent::Interrupt, None, SessionStatus::Paused)]
    #[case::pre_tool_use_transitions_to_running(
        HookEvent::PreToolUse,
        None,
        SessionStatus::Running
    )]
    #[case::user_prompt_submit_transitions_to_running(
        HookEvent::UserPromptSubmit,
        None,
        SessionStatus::Running
    )]
    #[case::session_start_resume_exits_paused(
        HookEvent::SessionStart,
        Some("resume"),
        SessionStatus::Stopped
    )]
    fn hook_on_paused_session(
        #[case] event: HookEvent,
        #[case] source: Option<&str>,
        #[case] expected: SessionStatus,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        let session = Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: "paused-sess".to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: "/tmp/test".into(),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: SessionStatus::Paused,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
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
        };
        store::save_session_to(sessions_dir, &session).expect("save");

        let input = create_test_input_with_session_and_source("paused-sess", None, source);

        process_hook_event_without_instruction(event, input, sessions_dir, &SideEffects::none())
            .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "paused-sess")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            reloaded.status, expected,
            "{event:?} on Paused session should result in {expected:?}"
        );
    }

    // No transcript file exists at the payloads' `cwd`, so a result of
    // `Some(..)` proves the message came from the payload; the transcript
    // fallback (see `get_last_message_with_retry`) would leave `None`.
    #[rstest]
    #[case::codex(
        r#"{"session_id":"s","cwd":"/tmp/test","engine":"codex","last_assistant_message":"All done."}"#,
        Engine::Codex,
        Some("All done.")
    )]
    #[case::claude(
        r#"{"session_id":"s","cwd":"/tmp/test","hook_event_name":"Stop","last_assistant_message":"All done."}"#,
        Engine::Claude,
        Some("All done.")
    )]
    #[case::claude_empty_falls_back_to_transcript(
        r#"{"session_id":"s","cwd":"/tmp/test","hook_event_name":"Stop","last_assistant_message":""}"#,
        Engine::Claude,
        None
    )]
    #[case::claude_absent_falls_back_to_transcript(
        r#"{"session_id":"s","cwd":"/tmp/test","hook_event_name":"Stop"}"#,
        Engine::Claude,
        None
    )]
    fn stop_last_assistant_message(
        #[case] payload: &str,
        #[case] expected_engine: Engine,
        #[case] expected_message: Option<&str>,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();
        let input: HookInput = serde_json::from_str(payload).expect("valid JSON");

        process_hook_event_without_instruction(
            HookEvent::Stop,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "s")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (reloaded.last_message, reloaded.engine),
            (expected_message.map(str::to_string), expected_engine)
        );
    }

    /// A payload with the fields Codex puts on every hook event (see
    /// `codex-rs/hooks/src/schema.rs`), plus the event-specific `extra`.
    fn codex_payload(event_name: &str, extra: serde_json::Value) -> String {
        let mut payload = serde_json::json!({
            "session_id": "codex-lifecycle",
            "turn_id": "turn-1",
            "transcript_path": null,
            "cwd": "/tmp/test",
            "hook_event_name": event_name,
            "model": "gpt-5",
            "permission_mode": "default",
        });
        payload
            .as_object_mut()
            .expect("object")
            .extend(extra.as_object().expect("object").clone());
        payload.to_string()
    }

    #[test]
    fn codex_payloads_drive_the_session_lifecycle() {
        // Includes a `tool_input` that is a bare string, which Codex sends for
        // tools whose arguments aren't a JSON object.
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        let steps = [
            (
                HookEvent::UserPromptSubmit,
                codex_payload("UserPromptSubmit", serde_json::json!({"prompt": "hi"})),
            ),
            (
                HookEvent::PostToolUse,
                codex_payload(
                    "PostToolUse",
                    serde_json::json!({
                        "tool_name": "custom_tool",
                        "tool_input": "raw arguments",
                        "tool_response": "ok",
                        "tool_use_id": "call-1",
                    }),
                ),
            ),
            (
                HookEvent::PermissionRequest,
                codex_payload(
                    "PermissionRequest",
                    serde_json::json!({
                        "tool_name": "Bash",
                        "tool_input": {"command": "rm x", "description": null},
                    }),
                ),
            ),
            (
                HookEvent::Stop,
                codex_payload(
                    "Stop",
                    serde_json::json!({
                        "stop_hook_active": false,
                        "last_assistant_message": "done",
                    }),
                ),
            ),
        ];

        let statuses: Vec<SessionStatus> = steps
            .into_iter()
            .map(|(event, payload)| {
                let mut input = parse_stdin_json(&payload).expect("Codex payload should parse");
                input.engine = Engine::Codex;
                process_hook_event_without_instruction(
                    event,
                    input,
                    sessions_dir,
                    &SideEffects::none(),
                )
                .expect("hook should succeed");
                store::load_session_from(sessions_dir, "codex-lifecycle")
                    .expect("load")
                    .expect("session exists")
                    .status
            })
            .collect();

        assert_eq!(
            statuses,
            vec![
                SessionStatus::Running,
                SessionStatus::Running,
                SessionStatus::WaitingInput,
                SessionStatus::Stopped,
            ]
        );
    }

    #[rstest]
    #[case::allow_by_hook(
        HookEvent::PostToolUse,
        "PostToolUse",
        serde_json::json!({
            "tool_name": "Bash",
            "tool_input": {"command": "echo done"},
            "tool_response": "done",
            "tool_use_id": "call-2",
        }),
        SessionStatus::Running,
    )]
    #[case::deny_by_hook(
        HookEvent::Stop,
        "Stop",
        serde_json::json!({
            "stop_hook_active": false,
            "last_assistant_message": "permission denied",
        }),
        SessionStatus::Stopped,
    )]
    fn codex_permission_resolution_clears_waiting_state(
        #[case] resolution_event: HookEvent,
        #[case] resolution_event_name: &str,
        #[case] resolution_extra: serde_json::Value,
        #[case] expected_status: SessionStatus,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        let mut permission_input = parse_stdin_json(&codex_payload(
            "PermissionRequest",
            serde_json::json!({
                "tool_name": "Bash",
                "tool_input": {"command": "echo done"},
            }),
        ))
        .expect("Codex permission payload should parse");
        permission_input.engine = Engine::Codex;
        process_hook_event_without_instruction(
            HookEvent::PermissionRequest,
            permission_input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("permission hook should succeed");

        let mut resolution_input =
            parse_stdin_json(&codex_payload(resolution_event_name, resolution_extra))
                .expect("Codex resolution payload should parse");
        resolution_input.engine = Engine::Codex;
        process_hook_event_without_instruction(
            resolution_event,
            resolution_input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("resolution hook should succeed");

        let session = store::load_session_from(sessions_dir, "codex-lifecycle")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (session.status, session.pending_permission_agent_ids),
            (expected_status, BTreeSet::new()),
        );
    }

    #[test]
    fn codex_permission_request_stays_waiting_without_resolution() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        let mut input = parse_stdin_json(&codex_payload(
            "PermissionRequest",
            serde_json::json!({
                "tool_name": "Bash",
                "tool_input": {"command": "echo waiting"},
            }),
        ))
        .expect("Codex permission payload should parse");
        input.engine = Engine::Codex;
        process_hook_event_impl(
            HookEvent::PermissionRequest,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("permission hook should succeed");

        let session = store::load_session_from(sessions_dir, "codex-lifecycle")
            .expect("load")
            .expect("session exists");
        let request = normalize_permission_request_timestamp(
            store::permission_request_data(
                sessions_dir,
                "codex-lifecycle",
                session
                    .pending_permission_request_ids
                    .get(MAIN_THREAD_AGENT_KEY)
                    .expect("Codex request should be tracked"),
            )
            .expect("permission data should load"),
        );
        assert_eq!(
            (
                session.status,
                session.pending_permission_agent_ids,
                request,
            ),
            (
                SessionStatus::WaitingInput,
                BTreeSet::from([MAIN_THREAD_AGENT_KEY.to_string()]),
                Some(store::PermissionRequestData {
                    tool_name: Some("Bash".to_string()),
                    tool_input: serde_json::json!({"command": "echo waiting"}),
                    pending: true,
                    requested_at: Some(Utc.timestamp_opt(0, 0).unwrap()),
                }),
            ),
        );
    }

    #[test]
    fn notification_after_permission_request_keeps_delayed_notification_current() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        let mut permission_input =
            create_test_input_with_tool("Bash", Some(r#"{"command":"echo waiting"}"#));
        permission_input.engine = Engine::Codex;
        process_hook_event_impl(
            HookEvent::PermissionRequest,
            permission_input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("permission hook should succeed");

        let mut notification_input =
            create_test_input_with_session_and_source("test-123", Some("permission_prompt"), None);
        notification_input.engine = Engine::Codex;
        process_hook_event_impl(
            HookEvent::Notification,
            notification_input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("notification hook should succeed");

        let session = store::load_session_from(sessions_dir, "test-123")
            .expect("load")
            .expect("session exists");
        let is_current = permission_notification::is_current(&session, MAIN_THREAD_AGENT_KEY);
        assert_eq!(
            (
                session.status,
                session.pending_permission_agent_ids,
                is_current
            ),
            (
                SessionStatus::WaitingInput,
                BTreeSet::from([MAIN_THREAD_AGENT_KEY.to_string()]),
                true,
            ),
        );
    }

    #[test]
    fn stop_with_pending_bg_task_keeps_paused_session_paused() {
        // A session already confirmed Paused (its process is dead) can still
        // receive one last `Stop` fired by that process's own SIGTERM
        // shutdown, which maps to `Stopped` regardless of the still-listed
        // task. `keep_paused` must hold the line and not let a dead
        // session's shutdown noise knock it out of `Paused`, since no
        // further hook will ever arrive to correct it.
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        let mut session = create_test_session(None);
        session.session_id = "paused-bg-sess".to_string();
        session.status = SessionStatus::Paused;
        store::save_session_to(sessions_dir, &session).expect("save");

        let payload = r#"{"session_id":"paused-bg-sess","cwd":"/tmp/test","background_tasks":[{"id":"bg-1","type":"shell","status":"running"}]}"#;
        let input: HookInput = serde_json::from_str(payload).expect("valid JSON");

        process_hook_event_without_instruction(
            HookEvent::Stop,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "paused-bg-sess")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Paused);
    }

    #[rstest]
    #[case::stop(HookEvent::Stop)]
    #[case::pre_tool_use(HookEvent::PreToolUse)]
    fn non_session_end_event_clears_sweep_signaled(#[case] event: HookEvent) {
        // sweep_signaled marks "sweep requested shutdown and is awaiting
        // confirmation via a later sweep pass or SessionEnd" (see
        // `sweep/mod.rs`). Any other hook event firing means the process is
        // still responding on its own, so that pending signal is stale and
        // must not later be mistaken for a sweep-driven SessionEnd.
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        let mut session = create_test_session(None);
        session.session_id = "signaled-sess".to_string();
        session.status = SessionStatus::Stopped;
        session.sweep_signaled = true;
        store::save_session_to(sessions_dir, &session).expect("save");

        let input = create_test_input_with_session_and_source("signaled-sess", None, None);

        process_hook_event_without_instruction(event, input, sessions_dir, &SideEffects::none())
            .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "signaled-sess")
            .expect("load")
            .expect("session exists");
        assert!(
            !reloaded.sweep_signaled,
            "{event:?} should clear a stale sweep_signaled flag"
        );
    }

    #[fixture]
    fn session_activity_sessions_dir() -> tempfile::TempDir {
        tempfile::TempDir::new().expect("temporary session directory should be created")
    }

    #[rstest]
    fn main_thread_stop_records_agent_response_activity(
        session_activity_sessions_dir: tempfile::TempDir,
    ) -> Result<()> {
        let sessions_dir = session_activity_sessions_dir.path();
        save_test_session(sessions_dir, "test-123", |session| {
            session.status = SessionStatus::Running;
        });
        let started_at = Utc::now();

        process_hook_event_impl(
            HookEvent::Stop,
            create_test_input(None),
            sessions_dir,
            &SideEffects::none(),
        )?;

        let finished_at = Utc::now();
        let actual = store::WatchWebReadStore::open(sessions_dir)
            .agent_response_timestamps()?
            .into_iter()
            .map(|(session_id, timestamp)| {
                (
                    session_id,
                    timestamp >= started_at && timestamp <= finished_at,
                )
            })
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(
            actual,
            std::collections::HashMap::from([("test-123".to_string(), true)]),
        );
        Ok(())
    }

    #[rstest]
    fn main_thread_question_records_agent_response_activity(
        session_activity_sessions_dir: tempfile::TempDir,
    ) -> Result<()> {
        let sessions_dir = session_activity_sessions_dir.path();
        let started_at = Utc::now();

        process_hook_event_impl(
            HookEvent::PermissionRequest,
            create_test_input_with_tool(
                "AskUserQuestion",
                Some(r#"{"questions":[{"question":"Which format?"}]}"#),
            ),
            sessions_dir,
            &SideEffects::none(),
        )?;

        let finished_at = Utc::now();
        let session = store::load_session_from(sessions_dir, "test-123")?
            .expect("question session should exist");
        let actual = (
            session.status,
            session.current_tool_name,
            store::WatchWebReadStore::open(sessions_dir)
                .agent_response_timestamps()?
                .get("test-123")
                .is_some_and(|timestamp| *timestamp >= started_at && *timestamp <= finished_at),
        );
        assert_eq!(
            actual,
            (
                SessionStatus::WaitingInput,
                Some("AskUserQuestion".to_string()),
                true,
            ),
        );
        Ok(())
    }

    #[rstest]
    #[case::main_stop_failure(HookEvent::StopFailure, None, None, true)]
    #[case::subagent_stop(HookEvent::Stop, Some("agent-fixture"), None, false)]
    #[case::non_question_permission_request(
        HookEvent::PermissionRequest,
        None,
        Some("Bash"),
        false
    )]
    fn response_activity_tracks_main_thread_responses_only(
        session_activity_sessions_dir: tempfile::TempDir,
        #[case] event: HookEvent,
        #[case] agent_id: Option<&str>,
        #[case] tool_name: Option<&str>,
        #[case] should_record_response: bool,
    ) -> Result<()> {
        let sessions_dir = session_activity_sessions_dir.path();
        let prior_response_at = Utc.timestamp_opt(800, 0).single().expect("valid timestamp");
        let mut session = create_test_session(None);
        session.status = SessionStatus::Running;
        let session_lock = store::lock_session_for_update(sessions_dir, &session.session_id)?;
        session_lock.record_agent_response_at(prior_response_at)?;
        session_lock.save(&session)?;
        let started_at = Utc::now();

        process_hook_event_impl(
            event,
            serde_json::from_value(serde_json::json!({
                "session_id": "test-123",
                "cwd": "/tmp/test",
                "agent_id": agent_id,
            "tool_name": tool_name,
            }))?,
            sessions_dir,
            &SideEffects::none(),
        )?;

        let finished_at = Utc::now();
        let actual = store::WatchWebReadStore::open(sessions_dir)
            .agent_response_timestamps()?
            .into_iter()
            .map(|(session_id, timestamp)| {
                (
                    session_id,
                    if should_record_response {
                        timestamp >= started_at && timestamp <= finished_at
                    } else {
                        timestamp == prior_response_at
                    },
                )
            })
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(
            actual,
            std::collections::HashMap::from([("test-123".to_string(), true)]),
        );
        Ok(())
    }

    #[rstest]
    fn stop_during_pause_preserves_the_last_agent_response_activity(
        session_activity_sessions_dir: tempfile::TempDir,
    ) -> Result<()> {
        let sessions_dir = session_activity_sessions_dir.path();
        let mut session = create_test_session(None);
        session.status = SessionStatus::Paused;
        let responded_at = Utc.timestamp_opt(900, 0).single().expect("valid timestamp");
        let session_lock = store::lock_session_for_update(sessions_dir, &session.session_id)?;
        session_lock.record_agent_response_at(responded_at)?;
        session_lock.save(&session)?;

        process_hook_event_impl(
            HookEvent::Stop,
            create_test_input(None),
            sessions_dir,
            &SideEffects::none(),
        )?;

        assert_eq!(
            store::WatchWebReadStore::open(sessions_dir).agent_response_timestamps()?,
            std::collections::HashMap::from([("test-123".to_string(), responded_at)]),
        );
        Ok(())
    }

    #[rstest]
    #[case::claude_user_ended_clears_notification_and_archives(
        Engine::Claude,
        SessionStatus::Running,
        false,
        (
            SessionStatus::Ended,
            false,
            vec!["end-sess".to_string()],
        ),
        true,
    )]
    #[case::claude_sweep_paused_keeps_notification_and_session(
        Engine::Claude,
        SessionStatus::Paused,
        false,
        (SessionStatus::Paused, true, Vec::<String>::new()),
        false,
    )]
    #[case::claude_sweep_signaled_stopped_keeps_notification_and_session(
        Engine::Claude,
        SessionStatus::Stopped,
        true,
        (SessionStatus::Paused, false, Vec::<String>::new()),
        false,
    )]
    #[case::codex_session_end_stops_without_finalizing(
        Engine::Codex,
        SessionStatus::Running,
        false,
        (SessionStatus::Stopped, false, Vec::<String>::new()),
        false,
    )]
    #[case::codex_already_ended_stays_ended_without_repeating_side_effects(
        Engine::Codex,
        SessionStatus::Ended,
        false,
        (SessionStatus::Ended, true, Vec::<String>::new()),
        false,
    )]
    #[case::codex_sweep_signaled_confirms_pause(
        Engine::Codex,
        SessionStatus::Stopped,
        true,
        (SessionStatus::Paused, false, Vec::<String>::new()),
        false,
    )]
    fn session_end_applies_engine_specific_lifecycle(
        #[case] engine: Engine,
        #[case] initial_status: SessionStatus,
        #[case] sweep_signaled: bool,
        #[case] expected: ExpectedHookSessionEnd,
        #[case] expected_cards_withdrawn: bool,
        tq_archive_context: TqArchiveContext,
    ) {
        let TqArchiveContext {
            temp_dir,
            archived_calls,
            mut side_effects,
            session_end_cards,
        } = tq_archive_context;
        let sessions_dir = temp_dir.path();

        let session = Session {
            launch_id: None,
            archived_at: Some(Utc::now()),
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: "end-sess".to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: "/tmp/test".into(),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: initial_status,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            agent_status: None,
            agent_status_clear_pending: false,
            engine,
            model: None,
            effort: None,
            persistent_skill: None,
        };
        store::save_session_to(sessions_dir, &session).expect("save");
        session_end_cards.add_to(sessions_dir, &session.session_id);

        let removed = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        side_effects.removed_notification_groups = Some(removed.clone());

        let input: HookInput =
            serde_json::from_str(r#"{"session_id":"end-sess","cwd":"/tmp/test"}"#)
                .expect("valid JSON");

        process_hook_event_impl(HookEvent::SessionEnd, input, sessions_dir, &side_effects)
            .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "end-sess")
            .expect("load")
            .expect("session exists");
        let recorded = (
            reloaded.status,
            reloaded.archived_at.is_some(),
            removed.lock().expect("lock").clone(),
            archived_calls.lock().expect("lock").clone(),
            crate::commands::agent::test_support::agent_card_state(sessions_dir, "end-sess")
                .expect("cards should load"),
        );
        assert_eq!(
            recorded,
            (
                expected.0,
                expected.1,
                expected.2.clone(),
                expected.2,
                expected_session_end_card_state(expected_cards_withdrawn),
            ),
        );
    }

    #[test]
    fn claude_session_end_keeps_web_ui_registrations_for_watch_web_cleanup() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();
        let mut session = create_test_session(None);
        session.session_id = "end-sess".to_owned();
        session.web_uis = vec![WebUiRegistration {
            name: "Editor".to_owned(),
            url: "http://127.0.0.1:48761/design/sample/".to_owned(),
            exposed_url: Some("https://public.example.test/design/sample/".to_owned()),
        }];
        store::save_session_to(sessions_dir, &session).expect("save session");
        let side_effects = SideEffects::none();
        let input: HookInput = serde_json::from_value(serde_json::json!({
            "session_id": "end-sess",
            "cwd": "/tmp/test"
        }))
        .expect("input should deserialize");

        process_hook_event_without_instruction(
            HookEvent::SessionEnd,
            input,
            sessions_dir,
            &side_effects,
        )
        .expect("SessionEnd should succeed");

        let updated = store::load_session_from(sessions_dir, "end-sess")
            .expect("session should load")
            .expect("session should remain available");
        assert_eq!(
            (updated.status, updated.web_uis),
            (SessionStatus::Ended, session.web_uis)
        );
    }

    #[rstest]
    #[case::claude_sweep_paused_keeps_one(
        Engine::Claude,
        SessionStatus::Paused,
        false,
        SessionStatus::Paused
    )]
    #[case::claude_user_ended_clears(
        Engine::Claude,
        SessionStatus::Running,
        false,
        SessionStatus::Ended
    )]
    #[case::claude_user_ctrlc_from_stopped_clears(
        Engine::Claude,
        SessionStatus::Stopped,
        false,
        SessionStatus::Ended
    )]
    #[case::codex_shutdown_stops(
        Engine::Codex,
        SessionStatus::Running,
        false,
        SessionStatus::Stopped
    )]
    #[case::sweep_signaled_stopped_confirms_paused(
        Engine::Claude,
        SessionStatus::Stopped,
        true,
        SessionStatus::Paused
    )]
    fn session_end_syncs_pane_status_preserving_paused(
        #[case] engine: Engine,
        #[case] initial_status: SessionStatus,
        #[case] sweep_signaled: bool,
        #[case] expected_synced: SessionStatus,
    ) {
        // A Paused session reaching SessionEnd is sweep's own shutdown path;
        // that Paused must be pushed through to tmux unchanged. So is a
        // still-Stopped session with sweep_signaled set: sweep requested
        // shutdown without confirming Paused yet (see `sweep/mod.rs`), and
        // this SessionEnd is that confirmation. Neither must turn into Ended.
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        let mut session = create_test_session(Some(TmuxInfo {
            session_name: "main".to_string(),
            window_name: "claude".to_string(),
            window_index: 0,
            pane_id: "%42".to_string(),
            socket_path: None,
        }));
        session.session_id = "pane-sess".to_string();
        session.engine = engine;
        session.status = initial_status;
        session.sweep_signaled = sweep_signaled;
        store::save_session_to(sessions_dir, &session).expect("save");

        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let side_effects = SideEffects {
            tmux: false,
            notifications: false,
            auto_compact: false,
            transcript_slim: false,
            title_generation: false,
            capture_pr_context: None,
            tq_archive: false,
            track_bg_run_tasks: false,
            redeliver_bg_notifications: false,
            pane_binding: None,
            pane_pid: None,
            removed_notification_groups: None,
            tmux_sync_calls: Some(calls.clone()),
            tq_archive_calls: None,
            notification_calls: None,
            auto_compact_calls: None,
            transcript_slim_calls: None,
            title_generation_calls: None,
            redelivery_calls: None,
            prompt_resender: None,
        };

        let input: HookInput =
            serde_json::from_str(r#"{"session_id":"pane-sess","cwd":"/tmp/test"}"#)
                .expect("valid JSON");

        process_hook_event_impl(HookEvent::SessionEnd, input, sessions_dir, &side_effects)
            .expect("hook should succeed");

        let recorded = calls.lock().expect("lock").clone();
        assert_eq!(
            recorded,
            vec![(
                Some("%42".to_string()),
                Some(expected_synced),
                Some("pane-sess".to_string()),
                sessions_dir.to_path_buf(),
            )],
        );
    }

    fn set_of(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| (*s).to_string()).collect()
    }

    #[rstest]
    #[case::nothing_pending("[]", &["task-sess"])]
    #[case::shell_task(r#"[{"id":"shell-1","type":"shell","status":"running"}]"#, &[])]
    #[case::subagent_only(r#"[{"id":"task-1","type":"subagent","status":"running"}]"#, &[])]
    fn stop_schedules_auto_compact_only_without_pending_work(
        #[case] background_tasks: &str,
        #[case] expected: &[&str],
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let side_effects = SideEffects {
            auto_compact: true,
            auto_compact_calls: Some(calls.clone()),
            ..SideEffects::none()
        };
        let payload = format!(
            r#"{{"session_id":"task-sess","cwd":"/tmp/test","background_tasks":{background_tasks}}}"#
        );
        let input: HookInput = serde_json::from_str(&payload).expect("valid JSON");

        temp_env::with_vars(
            [("ARMYKNIFE_AGENT__AUTO_COMPACT__ENABLED", Some("true"))],
            || {
                process_hook_event_impl_with_instruction(
                    HookEvent::Stop,
                    input,
                    temp_dir.path(),
                    &side_effects,
                    None,
                )
            },
        )
        .expect("hook should succeed");

        assert_eq!(*calls.lock().expect("lock"), expected);
    }

    #[rstest]
    // A shell task and a subagent task both reported running -- each id
    // lands in the field matching its own `type`, not the other's. The
    // session still transitions to Stopped: `status` reflects the main loop
    // going idle, not whether a bg task is pending (see
    // `Session::has_pending_bg_tasks` / `display_status`).
    #[case::mixed_types_split_by_field(
        &[], &[],
        r#","background_tasks":[{"id":"shell-1","type":"shell","status":"running"},{"id":"task-1","type":"subagent","status":"running"}]"#,
        &["shell-1"], &["task-1"], SessionStatus::Stopped,
    )]
    // Other task-registry entry types (monitor, workflow, teammate, cloud
    // session, MCP task) are not acted on by armyknife.
    #[case::other_registry_types_are_ignored(
        &[], &[],
        r#","background_tasks":[{"id":"mon-1","type":"monitor","status":"running"}]"#,
        &[], &[], SessionStatus::Stopped,
    )]
    // Stop overwrites both sets wholesale from the registry's current view --
    // an id no longer present in background_tasks is dropped, not merged
    // with whatever was pending before. Without a configured instruction,
    // the Stop hook lets the session transition to Stopped.
    #[case::stale_ids_are_dropped(
        &["stale-bg"], &["stale-agent"],
        r#","background_tasks":[]"#,
        &[], &[], SessionStatus::Stopped,
    )]
    // Claude Code older than v2.1.145 omits the field entirely; it
    // deserializes to an empty vec and both sets fall back to "nothing
    // pending".
    #[case::missing_field_falls_back_to_empty(
        &["stale-bg"], &["stale-agent"], "", &[], &[], SessionStatus::Stopped,
    )]
    fn stop_refreshes_pending_task_ids_from_background_tasks(
        #[case] initial_bg: &[&str],
        #[case] initial_agent: &[&str],
        #[case] background_tasks_json: &str,
        #[case] expected_bg: &[&str],
        #[case] expected_agent: &[&str],
        #[case] expected_status: SessionStatus,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        let mut existing = create_test_session(None);
        existing.session_id = "task-sess".to_string();
        existing.pending_bg_task_ids = set_of(initial_bg);
        existing.pending_agent_task_ids = set_of(initial_agent);
        store::save_session_to(sessions_dir, &existing).expect("save");

        let payload =
            format!(r#"{{"session_id":"task-sess","cwd":"/tmp/test"{background_tasks_json}}}"#);
        let input: HookInput = serde_json::from_str(&payload).expect("valid JSON");

        process_hook_event_impl_with_instruction(
            HookEvent::Stop,
            input,
            sessions_dir,
            &SideEffects::none(),
            None,
        )
        .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "task-sess")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (
                reloaded.pending_bg_task_ids,
                reloaded.pending_agent_task_ids,
                reloaded.status,
            ),
            (set_of(expected_bg), set_of(expected_agent), expected_status),
        );
    }

    #[rstest]
    fn notification_idle_prompt_keeps_a_deferred_stop_eligible(
        pending_deferred_stop: (tempfile::TempDir, Session, chrono::DateTime<chrono::Utc>),
    ) {
        let (temp_dir, mut existing, stopped_at) = pending_deferred_stop;
        let sessions_dir = temp_dir.path();

        existing.engine = Engine::Claude;
        store::save_session_to(sessions_dir, &existing).expect("save");

        let mut input = create_test_input_with_session_and_source(
            &existing.session_id,
            Some("idle_prompt"),
            None,
        );
        input.engine = Engine::Claude;
        let config_dir = tempfile::TempDir::new().expect("Claude config dir");
        let config_dir = config_dir.path().to_string_lossy().into_owned();
        temp_env::with_vars(
            [
                ("CLAUDE_CONFIG_DIR", Some(config_dir.as_str())),
                ("TMUX_PANE", None::<&str>),
            ],
            || {
                process_hook_event_impl(
                    HookEvent::Notification,
                    input,
                    sessions_dir,
                    &SideEffects::none(),
                )
                .expect("hook should succeed");
            },
        );

        let reloaded = store::load_session_from(sessions_dir, &existing.session_id)
            .expect("load")
            .expect("session exists");
        let mature = store::take_mature_deferred_stops(
            sessions_dir,
            reloaded.updated_at + chrono::Duration::minutes(30),
            crate::commands::agent::test_support::notify_after(30),
        )
        .expect("deferred stop should be available to sweep");

        assert_eq!(
            (
                reloaded.status,
                reloaded.pending_bg_task_ids,
                reloaded.updated_at > stopped_at,
                mature,
            ),
            (
                SessionStatus::Stopped,
                set_of(&["bg-1"]),
                true,
                vec![store::DeferredStop {
                    session_id: "fixture-delegate".to_string(),
                    parent_session_id: "fixture-parent".to_string(),
                    stopped_at,
                    last_message: None,
                }],
            ),
        );
    }

    #[rstest]
    fn codex_peer_prompt_marks_a_turn_running_without_a_prompt_timestamp(
        pending_deferred_stop: (tempfile::TempDir, Session, chrono::DateTime<chrono::Utc>),
    ) {
        let (temp_dir, existing, stopped_at) = pending_deferred_stop;
        let sessions_dir = temp_dir.path();

        let mut input = create_test_input_with_session_and_source(&existing.session_id, None, None);
        input.engine = Engine::Codex;
        input.prompt = Some(
            indoc! {"
                <peer-message>
                - From session_id: fixture-parent

                A fictional instruction.
                </peer-message>"
            }
            .to_string(),
        );
        process_hook_event_impl(
            HookEvent::UserPromptSubmit,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("peer prompt hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, &existing.session_id)
            .expect("load")
            .expect("session exists");
        let mature = store::take_mature_deferred_stops(
            sessions_dir,
            reloaded.updated_at + chrono::Duration::minutes(30),
            crate::commands::agent::test_support::notify_after(30),
        )
        .expect("deferred stop should be consumed without notifying");

        assert_eq!(
            (
                reloaded.status,
                reloaded.last_prompted_at,
                reloaded.updated_at > stopped_at,
                mature,
            ),
            (SessionStatus::Running, None, true, Vec::new()),
        );
    }

    #[test]
    fn non_stop_event_does_not_touch_pending_task_ids() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        let mut existing = create_test_session(None);
        existing.session_id = "task-sess-2".to_string();
        existing.pending_bg_task_ids.insert("bg-1".to_string());
        existing.pending_agent_task_ids.insert("task-1".to_string());
        store::save_session_to(sessions_dir, &existing).expect("save");

        let input: HookInput = serde_json::from_str(
            r#"{"session_id":"task-sess-2","cwd":"/tmp/test","tool_name":"Task","tool_response":{"status":"async_launched"}}"#,
        )
        .expect("valid JSON");

        process_hook_event_impl(
            HookEvent::PostToolUse,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "task-sess-2")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (
                reloaded.pending_bg_task_ids,
                reloaded.pending_agent_task_ids
            ),
            (set_of(&["bg-1"]), set_of(&["task-1"])),
        );
    }

    #[rstest]
    #[case::claude_startup_clears_persisted_tasks(Engine::Claude, "startup", &[], &[])]
    #[case::claude_resume_clears_persisted_tasks(Engine::Claude, "resume", &[], &[])]
    #[case::claude_compact_preserves_live_tasks(
        Engine::Claude,
        "compact",
        &["bg-1"],
        &["agent-task-1"],
    )]
    #[case::codex_resume_preserves_pending_tasks(
        Engine::Codex,
        "resume",
        &["bg-1"],
        &["agent-task-1"],
    )]
    fn session_start_handles_pending_tasks_for_process_source(
        #[case] engine: Engine,
        #[case] source: &str,
        #[case] expected_pending_bg_task_ids: &[&str],
        #[case] expected_pending_agent_task_ids: &[&str],
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        let mut existing = create_test_session(None);
        existing.pending_bg_task_ids.insert("bg-1".to_string());
        existing
            .pending_bg_task_ids
            .insert(crate::commands::agent::types::BG_RUN_PENDING_TASK_MARKER.to_string());
        existing
            .pending_agent_task_ids
            .insert("agent-task-1".to_string());
        store::save_session_to(sessions_dir, &existing).expect("save");

        let mut input = create_test_input_with_source(None, Some(source));
        input.engine = engine;
        process_hook_event_impl(
            HookEvent::SessionStart,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("session start should succeed");

        let reloaded = store::load_session_from(sessions_dir, &existing.session_id)
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (
                reloaded.pending_bg_task_ids,
                reloaded.pending_agent_task_ids,
            ),
            (
                set_of(expected_pending_bg_task_ids),
                set_of(expected_pending_agent_task_ids),
            ),
        );
    }

    #[test]
    fn clearing_claude_tasks_preserves_detached_bg_run_marker() {
        let mut session = create_test_session(None);
        session.pending_bg_task_ids.insert("bg-1".to_string());
        session
            .pending_bg_task_ids
            .insert(crate::commands::agent::types::BG_RUN_PENDING_TASK_MARKER.to_string());
        session
            .pending_agent_task_ids
            .insert("agent-task-1".to_string());

        let cleared = session_start::clear_pending_tasks_for_new_process(
            &mut session,
            Engine::Claude,
            Some("resume"),
        );

        assert_eq!(
            (
                cleared,
                session.pending_bg_task_ids,
                session.pending_agent_task_ids,
            ),
            (
                true,
                set_of(&[crate::commands::agent::types::BG_RUN_PENDING_TASK_MARKER]),
                BTreeSet::new(),
            ),
        );
    }

    #[rstest]
    #[case::requested_in_background(
        r#"{"session_id":"task-sess-3","cwd":"/tmp/test","tool_name":"Bash","tool_input":{"command":"sample-command","run_in_background":true},"tool_response":{"backgroundTaskId":"task-id"}}"#
    )]
    #[case::moved_to_background_on_timeout(
        r#"{"session_id":"task-sess-3","cwd":"/tmp/test","tool_name":"Bash","tool_input":{"command":"sample-command"},"tool_response":{"backgroundTaskId":"task-id","timedOutAfterMs":120000}}"#
    )]
    fn post_tool_use_registers_background_bash_task(#[case] input: &str) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        let mut existing = create_test_session(None);
        existing.session_id = "task-sess-3".to_string();
        store::save_session_to(sessions_dir, &existing).expect("save");

        let input: HookInput = serde_json::from_str(input).expect("valid JSON");

        process_hook_event_impl(
            HookEvent::PostToolUse,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "task-sess-3")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.pending_bg_task_ids, set_of(&["task-id"]));
    }

    #[test]
    fn permission_request_with_agent_id_sets_waiting_input_and_records_key() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        save_test_session(sessions_dir, "agent-sess", |session| {
            session.status = SessionStatus::Running;
        });

        let input: HookInput = serde_json::from_str(
            r#"{"session_id":"agent-sess","cwd":"/tmp/test","agent_id":"agent-a"}"#,
        )
        .expect("valid JSON");

        process_hook_event_impl(
            HookEvent::PermissionRequest,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "agent-sess")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (
                reloaded.status,
                reloaded.pending_permission_agent_ids,
                reloaded
                    .pending_permission_request_ids
                    .contains_key("agent-a"),
            ),
            (SessionStatus::WaitingInput, set_of(&["agent-a"]), true,),
        );
    }

    #[test]
    fn pre_tool_use_persists_the_structured_tool_name() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        process_hook_event_impl(
            HookEvent::PreToolUse,
            create_test_input_with_tool("ExitPlanMode", None),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("hook should save the tool name");

        let session = store::load_session_from(sessions_dir, "test-123")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (session.current_tool_name, session.current_tool),
            (
                Some("ExitPlanMode".to_string()),
                Some("ExitPlanMode".to_string())
            ),
        );
    }

    #[test]
    fn sibling_agent_event_does_not_clear_another_agents_pending_permission() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        save_test_session(sessions_dir, "multi-agent-sess", |session| {
            session.status = SessionStatus::WaitingInput;
            session.pending_permission_agent_ids = set_of(&["agent-a"]);
        });

        // agent-b's own PreToolUse must not clobber agent-a's still-open wait.
        let input: HookInput = serde_json::from_str(
            r#"{"session_id":"multi-agent-sess","cwd":"/tmp/test","agent_id":"agent-b"}"#,
        )
        .expect("valid JSON");

        process_hook_event_impl(
            HookEvent::PreToolUse,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "multi-agent-sess")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (reloaded.status, reloaded.pending_permission_agent_ids),
            (SessionStatus::WaitingInput, set_of(&["agent-a"])),
        );
    }

    #[test]
    fn main_permission_tool_survives_sibling_agent_events() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        save_test_session(sessions_dir, "multi-agent-sess", |session| {
            session.status = SessionStatus::Running;
        });

        let main_permission: HookInput = serde_json::from_str(
            r#"{"session_id":"multi-agent-sess","cwd":"/tmp/test","tool_name":"Bash","tool_input":{"command":"main-command"}}"#,
        )
        .expect("valid JSON");
        process_hook_event_impl(
            HookEvent::PermissionRequest,
            main_permission,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("main permission request should succeed");

        let sibling_tool_json = r#"{"session_id":"multi-agent-sess","cwd":"/tmp/test","agent_id":"agent-b","tool_name":"Bash","tool_input":{"command":"sibling-command"}}"#;
        let sibling_pre_tool: HookInput =
            serde_json::from_str(sibling_tool_json).expect("valid JSON");
        process_hook_event_impl(
            HookEvent::PreToolUse,
            sibling_pre_tool,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("sibling pre-tool event should succeed");
        let sibling_post_tool: HookInput =
            serde_json::from_str(sibling_tool_json).expect("valid JSON");
        process_hook_event_impl(
            HookEvent::PostToolUse,
            sibling_post_tool,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("sibling post-tool event should succeed");

        let reloaded = store::load_session_from(sessions_dir, "multi-agent-sess")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (
                reloaded.current_tool,
                reloaded.current_tool_name,
                reloaded.pending_permission_agent_ids,
            ),
            (
                Some("Bash(main-command)".to_string()),
                Some("Bash".to_string()),
                set_of(&[MAIN_THREAD_AGENT_KEY]),
            ),
        );
    }

    #[rstest]
    // Notification never carries `agent_id` (see `HookInput::agent_id`), so
    // this always resolves to `MAIN_THREAD_AGENT_KEY` -- but the `Notification`
    // match arm is a no-op regardless of key, and must stay that way even for
    // `permission_prompt`, since it accompanies the main thread's own
    // `PermissionRequest` for the same prompt.
    #[case::no_existing_key(&[], &[])]
    #[case::existing_key_preserved(&[MAIN_THREAD_AGENT_KEY], &[MAIN_THREAD_AGENT_KEY])]
    fn notification_event_does_not_touch_pending_permission_set(
        #[case] initial_pending: &[&str],
        #[case] expected_pending: &[&str],
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        save_test_session(sessions_dir, "notif-sess", |session| {
            session.pending_permission_agent_ids = set_of(initial_pending);
        });

        let input = create_test_input_with_session_and_source(
            "notif-sess",
            Some("permission_prompt"),
            None,
        );

        process_hook_event_impl(
            HookEvent::Notification,
            input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "notif-sess")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            reloaded.pending_permission_agent_ids,
            set_of(expected_pending)
        );
    }

    #[rstest]
    #[case::post_tool_use_approval(HookEvent::PostToolUse)]
    #[case::pre_tool_use_retry_after_denial(HookEvent::PreToolUse)]
    fn same_agent_event_removes_own_pending_permission_key(#[case] event: HookEvent) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        save_test_session(sessions_dir, "resolve-sess", |session| {
            session.status = SessionStatus::WaitingInput;
            session.pending_permission_agent_ids = set_of(&["agent-a"]);
        });

        let input: HookInput = serde_json::from_str(
            r#"{"session_id":"resolve-sess","cwd":"/tmp/test","agent_id":"agent-a"}"#,
        )
        .expect("valid JSON");

        process_hook_event_without_instruction(event, input, sessions_dir, &SideEffects::none())
            .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "resolve-sess")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (reloaded.status, reloaded.pending_permission_agent_ids),
            (SessionStatus::Running, BTreeSet::new()),
        );
    }

    #[rstest]
    #[case::tool_ran(None, HookEvent::PostToolUse, &["approved"])]
    #[case::subagent_tool_ran(Some("agent-a"), HookEvent::PostToolUse, &["approved"])]
    #[case::tool_about_to_run(None, HookEvent::PreToolUse, &[])]
    fn only_a_finished_tool_records_a_terminal_approval(
        #[case] agent_id: Option<&str>,
        #[case] event: HookEvent,
        #[case] expected: &[&str],
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();
        let input = || -> HookInput {
            let mut input: HookInput = serde_json::from_str(
                r#"{"session_id":"terminal-sess","cwd":"/tmp/test","tool_name":"Bash","tool_input":{"command":"echo fictional"}}"#,
            )
            .expect("valid JSON");
            input.agent_id = agent_id.map(str::to_owned);
            input
        };
        save_test_session(sessions_dir, "terminal-sess", |_| {});

        for event in [HookEvent::PermissionRequest, event] {
            process_hook_event_without_instruction(
                event,
                input(),
                sessions_dir,
                &SideEffects::none(),
            )
            .expect("hook should succeed");
        }

        let outcomes = store::WatchWebReadStore::open(sessions_dir)
            .settled_permission_requests("terminal-sess")
            .expect("settled requests should load")
            .into_iter()
            .map(|request| request.outcome)
            .collect::<Vec<_>>();
        assert_eq!(outcomes, expected);
    }

    #[rstest]
    #[case::no_background_tasks_field("", &[], SessionStatus::Stopped)]
    // `background_tasks` present but agent-x's subagent already finished.
    #[case::empty_background_tasks_array(r#","background_tasks":[]"#, &[], SessionStatus::Stopped)]
    // A different subagent (agent-y) is still live; agent-x's stale key is
    // still dropped. The session still transitions to Stopped: `status`
    // reflects the main loop going idle, not agent-y's still-pending task
    // (see `Session::has_pending_bg_tasks` / `display_status`).
    #[case::different_live_subagent_still_pending(
        r#","background_tasks":[{"id":"agent-y","type":"subagent","status":"running"}]"#,
        &["agent-y"],
        SessionStatus::Stopped
    )]
    fn stop_drops_stale_agent_permission_key_not_in_live_registry(
        #[case] background_tasks_json: &str,
        #[case] expected_agent_task_ids: &[&str],
        #[case] expected_status: SessionStatus,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        save_test_session(sessions_dir, "stale-perm-sess", |session| {
            session.pending_permission_agent_ids = set_of(&["agent-x"]);
        });

        let payload = format!(
            r#"{{"session_id":"stale-perm-sess","cwd":"/tmp/test"{background_tasks_json}}}"#
        );
        let input: HookInput = serde_json::from_str(&payload).expect("valid JSON");

        process_hook_event_impl_with_instruction(
            HookEvent::Stop,
            input,
            sessions_dir,
            &SideEffects::none(),
            None,
        )
        .expect("hook should succeed");

        let reloaded = store::load_session_from(sessions_dir, "stale-perm-sess")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (
                reloaded.pending_permission_agent_ids,
                reloaded.pending_agent_task_ids,
                reloaded.status,
            ),
            (
                BTreeSet::new(),
                set_of(expected_agent_task_ids),
                expected_status,
            ),
        );
    }

    #[test]
    fn stop_dropping_the_only_wait_of_a_paused_session_stops_it() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();
        save_test_session(sessions_dir, "paused-perm-sess", |session| {
            session.status = SessionStatus::Paused;
            session.read_at = Some(Utc::now());
        });

        // The `Stop` reports no `background_tasks`, so it drops the subagent's wait.
        for (event, agent_id) in [
            (HookEvent::PermissionRequest, Some("agent-a")),
            (HookEvent::Stop, None),
        ] {
            let input = serde_json::from_value(serde_json::json!({
                "session_id": "paused-perm-sess",
                "cwd": "/tmp/test",
                "agent_id": agent_id,
            }))
            .expect("valid input");
            process_hook_event_without_instruction(
                event,
                input,
                sessions_dir,
                &SideEffects::none(),
            )
            .expect("hook should succeed");
        }

        let session = store::load_session_from(sessions_dir, "paused-perm-sess")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (
                session.status,
                session.pending_permission_agent_ids,
                session.read_at,
            ),
            (SessionStatus::Stopped, BTreeSet::new(), None),
        );
    }

    #[derive(Clone, Copy)]
    enum Step {
        Hook(HookEvent, Option<&'static str>),
        IdlePrompt,
        /// The notification that accompanies a permission request.
        PermissionPrompt,
        /// A main thread `Stop` while the `agent-a` subagent is still running.
        MainStop,
        /// A status written outside the hooks, as `sweep` and `close` do.
        Write(SessionStatus),
        /// A record saved without the status to return to.
        ForgetStatusAfterPermission,
        /// A session the user has not read.
        ForgetReadAt,
    }

    #[derive(Clone, Copy)]
    enum PermissionAnswer {
        WatchWeb,
        Timeout,
        Terminal,
    }

    const ASK_A: Step = Step::Hook(HookEvent::PermissionRequest, Some("agent-a"));

    #[rstest]
    #[case::running(SessionStatus::Running, Some("agent-a"), &[ASK_A], SessionStatus::Running, false)]
    #[case::main_thread_asks(
        SessionStatus::Stopped,
        None,
        &[Step::Hook(HookEvent::PermissionRequest, None)],
        SessionStatus::Running,
        false
    )]
    #[case::stopped_before(SessionStatus::Stopped, Some("agent-a"), &[ASK_A], SessionStatus::Stopped, false)]
    #[case::paused_before(SessionStatus::Paused, Some("agent-a"), &[ASK_A], SessionStatus::Stopped, false)]
    #[case::failed_before(SessionStatus::Failed, Some("agent-a"), &[ASK_A], SessionStatus::Failed, false)]
    #[case::idle_prompt_after_a_failure(
        SessionStatus::Failed,
        Some("agent-a"),
        &[ASK_A, Step::IdlePrompt],
        SessionStatus::Failed,
        false
    )]
    #[case::main_stops_while_waiting(
        SessionStatus::Running,
        Some("agent-a"),
        &[ASK_A, Step::MainStop],
        SessionStatus::Stopped,
        true
    )]
    #[case::permission_prompt_while_waiting(
        SessionStatus::Stopped,
        Some("agent-a"),
        &[ASK_A, Step::PermissionPrompt],
        SessionStatus::Stopped,
        false
    )]
    #[case::idle_prompt_while_waiting(
        SessionStatus::Running,
        Some("agent-a"),
        &[ASK_A, Step::IdlePrompt],
        SessionStatus::Stopped,
        false
    )]
    #[case::idle_prompt_while_waiting_and_unread(
        SessionStatus::Running,
        Some("agent-a"),
        &[Step::ForgetReadAt, ASK_A, Step::IdlePrompt],
        SessionStatus::Stopped,
        false
    )]
    #[case::idle_prompt_after_the_main_stopped_while_waiting(
        SessionStatus::Running,
        Some("agent-a"),
        &[ASK_A, Step::MainStop, Step::IdlePrompt],
        SessionStatus::Stopped,
        true
    )]
    #[case::main_fails_while_waiting(
        SessionStatus::Running,
        Some("agent-a"),
        &[ASK_A, Step::Hook(HookEvent::StopFailure, None)],
        SessionStatus::Failed,
        false
    )]
    #[case::new_turn_while_waiting(
        SessionStatus::Stopped,
        Some("agent-a"),
        &[ASK_A, Step::Hook(HookEvent::UserPromptSubmit, None)],
        SessionStatus::Running,
        false
    )]
    #[case::paused_while_waiting(
        SessionStatus::Running,
        Some("agent-a"),
        &[ASK_A, Step::Write(SessionStatus::Paused)],
        SessionStatus::Paused,
        false
    )]
    #[case::ended_while_waiting(
        SessionStatus::Running,
        Some("agent-a"),
        &[ASK_A, Step::Write(SessionStatus::Ended)],
        SessionStatus::Ended,
        false
    )]
    #[case::another_agent_still_waiting(
        SessionStatus::Running,
        Some("agent-a"),
        &[ASK_A, Step::Hook(HookEvent::PermissionRequest, Some("agent-b"))],
        SessionStatus::WaitingInput,
        false
    )]
    #[case::earlier_wait_is_forgotten(
        SessionStatus::Stopped,
        Some("agent-a"),
        &[
            ASK_A,
            Step::Hook(HookEvent::PostToolUse, Some("agent-a")),
            Step::Hook(HookEvent::UserPromptSubmit, None),
            ASK_A,
        ],
        SessionStatus::Running,
        false
    )]
    #[case::record_without_the_status_to_return_to(
        SessionStatus::Stopped,
        Some("agent-a"),
        &[ASK_A, Step::ForgetStatusAfterPermission],
        SessionStatus::Running,
        false
    )]
    fn resolving_a_permission_request_restores_the_status(
        #[case] before: SessionStatus,
        #[case] asker: Option<&str>,
        #[case] steps: &[Step],
        #[case] expected_status: SessionStatus,
        #[case] expected_unread: bool,
        #[values(
            PermissionAnswer::WatchWeb,
            PermissionAnswer::Timeout,
            PermissionAnswer::Terminal
        )]
        answer: PermissionAnswer,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();
        let session_id = "permission-wait-sess";
        save_test_session(sessions_dir, session_id, |session| {
            session.status = before;
            session.read_at = Some(Utc::now());
        });
        let run = |event: HookEvent, agent_id: Option<&str>, extra: serde_json::Value| {
            let mut payload = serde_json::json!({
                "session_id": session_id,
                "cwd": "/tmp/test",
                "agent_id": agent_id,
                "tool_name": "Bash",
                "tool_input": { "command": "echo fictional" },
            });
            payload
                .as_object_mut()
                .expect("payload is an object")
                .extend(extra.as_object().expect("extra is an object").clone());
            process_hook_event_without_instruction(
                event,
                serde_json::from_value(payload).expect("valid input"),
                sessions_dir,
                &SideEffects::none(),
            )
            .expect("hook should succeed");
        };
        let load = || {
            store::load_session_from(sessions_dir, session_id)
                .expect("load")
                .expect("session exists")
        };

        let agent_key = asker.unwrap_or(MAIN_THREAD_AGENT_KEY);
        let pending_request_id = || {
            load()
                .pending_permission_request_ids
                .get(agent_key)
                .cloned()
        };
        // Loading a paused or ended session forgets its requests.
        let mut request_id_before_write = None;

        for step in steps {
            match *step {
                Step::Hook(event, agent_id) => run(event, agent_id, serde_json::json!({})),
                Step::PermissionPrompt => run(
                    HookEvent::Notification,
                    None,
                    serde_json::json!({ "notification_type": "permission_prompt" }),
                ),
                Step::IdlePrompt => run(
                    HookEvent::Notification,
                    None,
                    serde_json::json!({ "notification_type": "idle_prompt" }),
                ),
                Step::MainStop => run(
                    HookEvent::Stop,
                    None,
                    serde_json::json!({ "background_tasks": [
                        { "id": "agent-a", "type": "subagent", "status": "running" },
                    ] }),
                ),
                Step::Write(status) => {
                    request_id_before_write = pending_request_id();
                    store::update_session_in(sessions_dir, session_id, |session| {
                        session.status = status;
                        true
                    })
                    .expect("status should be written");
                }
                Step::ForgetStatusAfterPermission => {
                    store::update_session_in(sessions_dir, session_id, |session| {
                        session.status_after_permission = None;
                        true
                    })
                    .expect("record should be written");
                }
                Step::ForgetReadAt => {
                    store::update_session_in(sessions_dir, session_id, |session| {
                        session.read_at = None;
                        true
                    })
                    .expect("record should be written");
                }
            }
        }

        let request_id = request_id_before_write
            .or_else(pending_request_id)
            .expect("request should be pending");
        let mut waiter = store::PermissionRequestWaiter::open(sessions_dir).expect("waiter");
        match answer {
            PermissionAnswer::WatchWeb => {
                store::resolve_permission_request(
                    sessions_dir,
                    session_id,
                    agent_key,
                    &request_id,
                    &store::PermissionRequestDecision::Allow,
                )
                .expect("decision should be saved");
                waiter
                    .poll(session_id, agent_key, &request_id)
                    .expect("poll should succeed");
            }
            PermissionAnswer::Timeout => {
                waiter
                    .expire_with_deny(session_id, agent_key, &request_id, "timeout fixture")
                    .expect("expiration should succeed");
            }
            PermissionAnswer::Terminal => {
                run(HookEvent::PostToolUse, asker, serde_json::json!({}));
            }
        }

        let session = load();
        assert_eq!(
            (session.status, session.read_at.is_none()),
            (expected_status, expected_unread),
        );
    }

    #[rstest]
    // agent-b is not the agent that's waiting, so the set stays non-empty
    // after this event and the notification group must not be cleared.
    #[case::sibling_agent_leaves_pending_set_non_empty("agent-b", Vec::<String>::new())]
    // agent-a is the agent that's waiting; this event removes its own key,
    // clearing the set within the same event and allowing the group removal
    // gated on `has_pending_permission_requests` to run.
    #[case::same_agent_clears_pending_set(
        "agent-a",
        vec!["notif-suppress-sess".to_string()]
    )]
    fn notification_removal_suppressed_while_permission_pending(
        #[case] firing_agent_id: &str,
        #[case] expected_removed: Vec<String>,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();

        save_test_session(sessions_dir, "notif-suppress-sess", |session| {
            session.status = SessionStatus::WaitingInput;
            session.pending_permission_agent_ids = set_of(&["agent-a"]);
        });

        let removed = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let side_effects = SideEffects {
            tmux: false,
            notifications: false,
            auto_compact: false,
            transcript_slim: false,
            title_generation: false,
            capture_pr_context: None,
            tq_archive: false,
            track_bg_run_tasks: false,
            redeliver_bg_notifications: false,
            pane_binding: None,
            pane_pid: None,
            removed_notification_groups: Some(removed.clone()),
            tmux_sync_calls: None,
            tq_archive_calls: None,
            notification_calls: None,
            auto_compact_calls: None,
            transcript_slim_calls: None,
            title_generation_calls: None,
            redelivery_calls: None,
            prompt_resender: None,
        };

        let payload = format!(
            r#"{{"session_id":"notif-suppress-sess","cwd":"/tmp/test","agent_id":"{firing_agent_id}"}}"#
        );
        let input: HookInput = serde_json::from_str(&payload).expect("valid JSON");

        process_hook_event_impl(HookEvent::PreToolUse, input, sessions_dir, &side_effects)
            .expect("hook should succeed");

        let recorded = removed.lock().expect("lock").clone();
        assert_eq!(recorded, expected_removed);
    }

    #[derive(Debug, PartialEq)]
    enum ReadAt {
        Unread,
        /// The value the record already had.
        Kept,
        Marked,
    }

    #[rstest]
    #[case::stop(
        Some(SessionStatus::Running),
        true,
        HookEvent::Stop,
        "{}",
        ReadAt::Unread
    )]
    #[case::resume(
        Some(SessionStatus::Paused),
        true,
        HookEvent::SessionStart,
        r#"{"source":"resume"}"#,
        ReadAt::Unread
    )]
    #[case::permission_request_keeps_read_at(
        Some(SessionStatus::Running),
        true,
        HookEvent::PermissionRequest,
        r#"{"tool_name":"AskUserQuestion"}"#,
        ReadAt::Kept
    )]
    #[case::plan_permission_keeps_read_at(
        Some(SessionStatus::Running),
        true,
        HookEvent::PermissionRequest,
        r#"{"tool_name":"ExitPlanMode"}"#,
        ReadAt::Kept
    )]
    #[case::permission_notification_keeps_read_at(
        Some(SessionStatus::Running),
        true,
        HookEvent::Notification,
        r#"{"notification_type":"permission_prompt"}"#,
        ReadAt::Kept
    )]
    #[case::failed_turn_keeps_read_at(
        Some(SessionStatus::Running),
        true,
        HookEvent::StopFailure,
        "{}",
        ReadAt::Kept
    )]
    #[case::idle_prompt_after_an_interrupt(
        Some(SessionStatus::Running),
        false,
        HookEvent::Notification,
        r#"{"notification_type":"idle_prompt"}"#,
        ReadAt::Marked
    )]
    #[case::idle_prompt_after_an_interrupt_of_a_read_session(
        Some(SessionStatus::Running),
        true,
        HookEvent::Notification,
        r#"{"notification_type":"idle_prompt"}"#,
        ReadAt::Kept
    )]
    #[case::idle_prompt_before_the_first_turn(
        Some(SessionStatus::Ended),
        false,
        HookEvent::Notification,
        r#"{"notification_type":"idle_prompt"}"#,
        ReadAt::Marked
    )]
    #[case::idle_prompt_without_a_record(
        None,
        false,
        HookEvent::Notification,
        r#"{"notification_type":"idle_prompt"}"#,
        ReadAt::Marked
    )]
    #[case::idle_prompt_while_stopped_and_read(
        Some(SessionStatus::Stopped),
        true,
        HookEvent::Notification,
        r#"{"notification_type":"idle_prompt"}"#,
        ReadAt::Kept
    )]
    #[case::idle_prompt_while_stopped_and_unread(
        Some(SessionStatus::Stopped),
        false,
        HookEvent::Notification,
        r#"{"notification_type":"idle_prompt"}"#,
        ReadAt::Unread
    )]
    #[case::subagent_hook(
        Some(SessionStatus::Stopped),
        true,
        HookEvent::PreToolUse,
        r#"{"agent_id":"agent-a"}"#,
        ReadAt::Kept
    )]
    #[case::pre_compact(
        Some(SessionStatus::Stopped),
        true,
        HookEvent::PreCompact,
        "{}",
        ReadAt::Kept
    )]
    #[case::post_model_switch(
        Some(SessionStatus::Stopped),
        true,
        HookEvent::PostModelSwitch,
        "{}",
        ReadAt::Kept
    )]
    #[case::interrupt(
        Some(SessionStatus::Running),
        false,
        HookEvent::Interrupt,
        "{}",
        ReadAt::Marked
    )]
    #[case::interrupt_of_a_read_session(
        Some(SessionStatus::Running),
        true,
        HookEvent::Interrupt,
        "{}",
        ReadAt::Kept
    )]
    #[case::interrupt_while_stopped_and_unread(
        Some(SessionStatus::Stopped),
        false,
        HookEvent::Interrupt,
        "{}",
        ReadAt::Unread
    )]
    #[case::interrupt_while_stopped_and_read(
        Some(SessionStatus::Stopped),
        true,
        HookEvent::Interrupt,
        "{}",
        ReadAt::Kept
    )]
    fn read_at_changes_only_on_completion_interruption_or_resume(
        #[case] initial_status: Option<SessionStatus>,
        #[case] initially_read: bool,
        #[case] event: HookEvent,
        #[case] extra: &str,
        #[case] expected: ReadAt,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let sessions_dir = temp_dir.path();
        let earlier = initially_read.then(|| Utc::now() - chrono::TimeDelta::hours(1));
        if let Some(status) = initial_status {
            save_test_session(sessions_dir, "read-sess", |session| {
                session.status = status;
                session.read_at = earlier;
            });
        }

        let mut payload: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(extra).expect("valid JSON");
        payload.insert("session_id".to_string(), "read-sess".into());
        payload.insert("cwd".to_string(), "/tmp/test".into());
        let input: HookInput = serde_json::from_value(payload.into()).expect("valid input");

        process_hook_event_without_instruction(event, input, sessions_dir, &SideEffects::none())
            .expect("hook should succeed");

        let read_at = store::load_session_from(sessions_dir, "read-sess")
            .expect("load")
            .expect("session exists")
            .read_at;
        let actual = match read_at {
            None => ReadAt::Unread,
            read_at if read_at == earlier => ReadAt::Kept,
            Some(_) => ReadAt::Marked,
        };
        assert_eq!(actual, expected);
    }

    fn input_of_prompt(agent_id: Option<&str>, prompt_id: Option<&str>) -> HookInput {
        let mut input = create_test_input(None);
        input.agent_id = agent_id.map(str::to_string);
        input.prompt_id = prompt_id.map(str::to_string);
        input
    }

    /// A session in the middle of a turn that has everything an interrupt may touch.
    fn mid_turn_session(permission_agent_key: &str) -> Session {
        let mut session = create_test_session(None);
        session.status = SessionStatus::WaitingInput;
        session.status_after_permission = Some(SessionStatus::Running);
        session.current_tool = Some("Bash(sleep 60)".to_string());
        session.current_tool_name = Some("Bash".to_string());
        session.prompt_id = Some("prompt-1".to_string());
        session
            .pending_permission_agent_ids
            .insert(permission_agent_key.to_string());
        session.pending_permission_request_ids.insert(
            permission_agent_key.to_string(),
            "fixture-request".to_string(),
        );
        session.pending_bg_task_ids.insert("fixture-bg".to_string());
        session
            .pending_agent_task_ids
            .insert("fixture-agent".to_string());
        session.agent_status = Some(AgentStatus {
            kind: "external_wait".to_string(),
            note: "waiting for CI".to_string(),
            set_at: None,
            wait: None,
        });
        session
    }

    fn session_snapshot(sessions_dir: &Path) -> serde_json::Value {
        let session = store::load_session_from(sessions_dir, "test-123")
            .expect("session should load")
            .expect("session should exist");
        let mut snapshot = serde_json::to_value(session).expect("session should serialize");
        normalize_session_timestamps(&mut snapshot);
        snapshot
    }

    fn run_hook(sessions_dir: &Path, event: HookEvent, input: HookInput) {
        process_hook_event_without_instruction(event, input, sessions_dir, &SideEffects::none())
            .expect("hook should succeed");
    }

    #[rstest]
    #[case::main_permission_wait(MAIN_THREAD_AGENT_KEY, Some("prompt-1"))]
    #[case::interrupt_without_a_prompt_id(MAIN_THREAD_AGENT_KEY, None)]
    fn interrupt_stops_the_turn(
        #[case] permission_agent_key: &str,
        #[case] prompt_id: Option<&str>,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let session = mid_turn_session(permission_agent_key);
        store::save_session_to(temp_dir.path(), &session).expect("save");

        run_hook(
            temp_dir.path(),
            HookEvent::Interrupt,
            input_of_prompt(None, prompt_id),
        );

        let mut expected = session;
        expected.status = SessionStatus::Stopped;
        expected.status_after_permission = None;
        expected.current_tool = None;
        expected.current_tool_name = None;
        expected.pending_permission_agent_ids.clear();
        expected.pending_permission_request_ids.clear();
        expected.read_at = Some(Utc::now());
        expected.agent_status_clear_pending = true;
        let mut expected = serde_json::to_value(expected).expect("session should serialize");
        normalize_session_timestamps(&mut expected);
        assert_eq!(session_snapshot(temp_dir.path()), expected);
    }

    #[test]
    fn interrupt_keeps_a_subagent_permission_wait_until_it_resolves() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        store::save_session_to(temp_dir.path(), &mid_turn_session("fixture-agent")).expect("save");
        let statuses = || {
            let session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load")
                .expect("session should exist");
            (session.status, session.status_after_permission)
        };

        run_hook(
            temp_dir.path(),
            HookEvent::Interrupt,
            input_of_prompt(None, Some("prompt-1")),
        );
        let after_interrupt = statuses();
        run_hook(
            temp_dir.path(),
            HookEvent::PostToolUse,
            input_of_prompt(Some("fixture-agent"), Some("prompt-1")),
        );

        assert_eq!(
            [after_interrupt, statuses()],
            [
                (SessionStatus::WaitingInput, Some(SessionStatus::Stopped)),
                (SessionStatus::Stopped, None),
            ]
        );
    }

    #[rstest]
    #[case::failed(SessionStatus::Failed, SessionStatus::Stopped)]
    #[case::ended(SessionStatus::Ended, SessionStatus::Stopped)]
    #[case::paused(SessionStatus::Paused, SessionStatus::Paused)]
    fn interrupt_treats_a_finished_session_like_stop(
        #[case] initial: SessionStatus,
        #[case] expected: SessionStatus,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        save_test_session(temp_dir.path(), "test-123", |session| {
            session.status = initial;
        });

        run_hook(
            temp_dir.path(),
            HookEvent::Interrupt,
            input_of_prompt(None, None),
        );

        let session = store::load_session_from(temp_dir.path(), "test-123")
            .expect("session should load")
            .expect("session should exist");
        assert_eq!(session.status, expected);
    }

    #[test]
    fn interrupt_of_an_earlier_turn_changes_nothing() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        let session = mid_turn_session(MAIN_THREAD_AGENT_KEY);
        store::save_session_to(temp_dir.path(), &session).expect("save");
        let saved = || {
            let session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load")
                .expect("session should exist");
            serde_json::to_value(session).expect("session should serialize")
        };
        let before = saved();

        run_hook(
            temp_dir.path(),
            HookEvent::Interrupt,
            input_of_prompt(None, Some("prompt-0")),
        );

        assert_eq!(saved(), before);
    }

    #[rstest]
    #[case::interrupt_first([
        (HookEvent::Interrupt, "prompt-1"),
        (HookEvent::UserPromptSubmit, "prompt-2"),
    ])]
    #[case::next_prompt_first([
        (HookEvent::UserPromptSubmit, "prompt-2"),
        (HookEvent::Interrupt, "prompt-1"),
    ])]
    fn the_next_turn_runs_in_either_hook_order(#[case] hooks: [(HookEvent, &str); 2]) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        save_test_session(temp_dir.path(), "test-123", |session| {
            session.prompt_id = Some("prompt-1".to_string());
        });

        for (event, prompt_id) in hooks {
            run_hook(
                temp_dir.path(),
                event,
                input_of_prompt(None, Some(prompt_id)),
            );
        }

        let session = store::load_session_from(temp_dir.path(), "test-123")
            .expect("session should load")
            .expect("session should exist");
        assert_eq!(session.status, SessionStatus::Running);
    }

    #[rstest]
    #[case::main_hook(None, Some("prompt-2"), "prompt-2")]
    #[case::subagent_hook(Some("fixture-agent"), Some("prompt-2"), "prompt-1")]
    #[case::hook_without_a_prompt_id(None, None, "prompt-1")]
    fn main_hooks_record_the_prompt_id(
        #[case] agent_id: Option<&str>,
        #[case] prompt_id: Option<&str>,
        #[case] expected: &str,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir");
        save_test_session(temp_dir.path(), "test-123", |session| {
            session.prompt_id = Some("prompt-1".to_string());
        });

        run_hook(
            temp_dir.path(),
            HookEvent::PreToolUse,
            input_of_prompt(agent_id, prompt_id),
        );

        let session = store::load_session_from(temp_dir.path(), "test-123")
            .expect("session should load")
            .expect("session should exist");
        assert_eq!(session.prompt_id.as_deref(), Some(expected));
    }

    fn create_test_session(tmux_info: Option<TmuxInfo>) -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: "test-123".to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: "/tmp/test".into(),
            transcript_path: None,
            tty: None,
            tmux_info,
            status: SessionStatus::Running,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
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

    fn normalize_session_timestamps(snapshot: &mut serde_json::Value) {
        snapshot["created_at"] = serde_json::json!("<timestamp>");
        snapshot["updated_at"] = serde_json::json!("<timestamp>");
        for field in ["last_prompted_at", "read_at"] {
            if !snapshot[field].is_null() {
                snapshot[field] = serde_json::json!("<timestamp>");
            }
        }
    }

    fn save_test_session(sessions_dir: &Path, session_id: &str, mutate: impl FnOnce(&mut Session)) {
        let mut session = create_test_session(None);
        session.session_id = session_id.to_string();
        mutate(&mut session);
        store::save_session_to(sessions_dir, &session).expect("save");
    }

    #[test]
    fn resuming_a_claude_session_clears_its_close_marker() {
        let temp_dir = tempfile::TempDir::new().expect("temp directory should be created");
        let sessions_dir = temp_dir.path();
        save_test_session(sessions_dir, "test-123", |session| {
            session.status = SessionStatus::Ended;
        });
        store::mark_session_closed_from(sessions_dir, "test-123")
            .expect("close marker should be saved");

        process_hook_event_impl(
            HookEvent::SessionStart,
            create_test_input_with_session_and_source("test-123", None, Some("resume")),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("resume hook should save the session");

        assert_eq!(
            (
                store::load_session_from(sessions_dir, "test-123")
                    .expect("session should load")
                    .expect("session should exist")
                    .status,
                store::WatchWebReadStore::open(sessions_dir)
                    .closed_session_ids()
                    .expect("close markers should load"),
            ),
            (SessionStatus::Stopped, std::collections::HashSet::new()),
        );
    }

    #[test]
    fn hook_event_keeps_session_cwd_from_record_creation() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        let sessions_dir = temp_dir.path();
        let launch_cwd = PathBuf::from("/tmp/session-start");
        let mut start_input = create_test_input(None);
        start_input.cwd.clone_from(&launch_cwd);
        process_hook_event_impl(
            HookEvent::SessionStart,
            start_input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("session-start hook should succeed");

        let mut later_input = create_test_input(None);
        later_input.cwd = PathBuf::from("/tmp/changed-directory");
        process_hook_event_impl(
            HookEvent::UserPromptSubmit,
            later_input,
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("later hook should succeed");

        let session = store::load_session_from(sessions_dir, "test-123")
            .expect("session should load")
            .expect("session should exist");
        assert_eq!(session.cwd, launch_cwd);
    }

    #[derive(Debug, Clone, Copy)]
    enum StopReason {
        Unknown,
        StatusSet,
        BackgroundTask,
        SessionCron,
        UnansweredProposal,
        IncompleteTodo,
        PermissionPrompt,
        AskUserQuestion,
        CodexQuestion,
        StopHookActive,
        Paused,
    }

    const TEST_STOP_HOOK_INSTRUCTION: &str = "Please summarize the result before stopping.";

    #[rstest]
    #[case::unknown_with_instruction(StopReason::Unknown, true, true)]
    #[case::unknown_without_instruction(StopReason::Unknown, false, false)]
    #[case::status_set(StopReason::StatusSet, false, false)]
    #[case::background_task(StopReason::BackgroundTask, false, false)]
    #[case::session_cron(StopReason::SessionCron, false, false)]
    #[case::unanswered_proposal(StopReason::UnansweredProposal, true, false)]
    #[case::incomplete_todo(StopReason::IncompleteTodo, true, false)]
    #[case::permission_prompt(StopReason::PermissionPrompt, false, false)]
    #[case::ask_user_question(StopReason::AskUserQuestion, false, false)]
    #[case::codex_question(StopReason::CodexQuestion, true, false)]
    #[case::stop_hook_active(StopReason::StopHookActive, false, false)]
    #[case::paused(StopReason::Paused, false, false)]
    fn stop_blocking_requires_an_instruction_and_an_unknown_reason(
        #[case] reason: StopReason,
        #[case] has_instruction: bool,
        #[case] blocked: bool,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        let sessions_dir = temp_dir.path();
        let payload = match reason {
            StopReason::BackgroundTask => serde_json::json!({
                "session_id": "test-123",
                "cwd": "/tmp/test",
                "background_tasks": [{"id": "example-task", "type": "shell"}],
                "last_assistant_message": "Example response.",
            }),
            StopReason::SessionCron => serde_json::json!({
                "session_id": "test-123",
                "cwd": "/tmp/test",
                "session_crons": [{"id": "example-cron"}],
                "last_assistant_message": "Example response.",
            }),
            StopReason::StopHookActive => serde_json::json!({
                "session_id": "test-123",
                "cwd": "/tmp/test",
                "stop_hook_active": true,
                "last_assistant_message": "Example response.",
            }),
            _ => serde_json::json!({
                "session_id": "test-123",
                "cwd": "/tmp/test",
                "last_assistant_message": "Example response.",
            }),
        };
        let mut input: HookInput =
            serde_json::from_value(payload).expect("stop payload should deserialize");
        if matches!(reason, StopReason::CodexQuestion) {
            input.engine = Engine::Codex;
        }

        save_test_session(sessions_dir, "test-123", |session| match reason {
            StopReason::Unknown
            | StopReason::BackgroundTask
            | StopReason::SessionCron
            | StopReason::StopHookActive => {}
            StopReason::StatusSet => {
                session.agent_status = Some(AgentStatus {
                    kind: "work_finished".to_string(),
                    note: "Example completion.".to_string(),
                    set_at: None,
                    wait: None,
                });
            }
            StopReason::PermissionPrompt => session.status = SessionStatus::WaitingInput,
            StopReason::AskUserQuestion => {
                session.current_tool = Some("AskUserQuestion".to_string());
                session.current_tool_name = Some("AskUserQuestion".to_string());
            }
            StopReason::CodexQuestion => {
                session.engine = Engine::Codex;
                session.current_tool = Some("request_user_input_async".to_string());
                session.current_tool_name = Some("request_user_input_async".to_string());
            }
            StopReason::Paused => session.status = SessionStatus::Paused,
            StopReason::UnansweredProposal | StopReason::IncompleteTodo => {}
        });

        match reason {
            StopReason::UnansweredProposal => {
                store::add_agent_proposal_in(sessions_dir, "test-123", "Review this choice.")
                    .expect("proposal should save");
            }
            StopReason::IncompleteTodo => {
                store::add_agent_todo_in(
                    sessions_dir,
                    "test-123",
                    "Check the deployment",
                    None,
                    false,
                )
                .expect("todo should save");
            }
            _ => {}
        }

        let instruction = has_instruction.then_some(TEST_STOP_HOOK_INSTRUCTION);
        let result = process_hook_event_impl_with_instruction(
            HookEvent::Stop,
            input,
            sessions_dir,
            &SideEffects::none(),
            instruction,
        )
        .expect("stop hook should succeed");

        let expected = if blocked {
            ProcessResult::StopBlocked(TEST_STOP_HOOK_INSTRUCTION.to_string())
        } else {
            ProcessResult::SessionSaved
        };
        assert_eq!(result, expected);
    }

    #[derive(Debug, Clone, Copy)]
    enum NonPendingAgentRequest {
        ResolvedProposal,
        CompletedTodo,
        OtherSessionProposal,
        OtherSessionTodo,
    }

    #[rstest]
    #[case::resolved_proposal(NonPendingAgentRequest::ResolvedProposal)]
    #[case::completed_todo(NonPendingAgentRequest::CompletedTodo)]
    #[case::other_session_proposal(NonPendingAgentRequest::OtherSessionProposal)]
    #[case::other_session_todo(NonPendingAgentRequest::OtherSessionTodo)]
    fn non_pending_agent_requests_do_not_suppress_stop_block(
        #[case] request: NonPendingAgentRequest,
        hook_status_sessions_dir: tempfile::TempDir,
    ) {
        let sessions_dir = hook_status_sessions_dir.path();
        let main_session_id = "fixture-stop-session-cobalt";
        let other_session_id = "fixture-other-session-amber";
        save_test_session(sessions_dir, main_session_id, |_| {});
        let request_session_id = match request {
            NonPendingAgentRequest::ResolvedProposal | NonPendingAgentRequest::CompletedTodo => {
                main_session_id
            }
            NonPendingAgentRequest::OtherSessionProposal
            | NonPendingAgentRequest::OtherSessionTodo => {
                save_test_session(sessions_dir, other_session_id, |_| {});
                other_session_id
            }
        };
        match request {
            NonPendingAgentRequest::ResolvedProposal => {
                let sequence = store::add_agent_proposal_in(
                    sessions_dir,
                    request_session_id,
                    "fixture-proposal-lilac",
                )
                .expect("proposal should save");
                store::resolve_agent_proposal_from(
                    sessions_dir,
                    request_session_id,
                    sequence,
                    None,
                )
                .expect("proposal should resolve");
            }
            NonPendingAgentRequest::CompletedTodo => {
                let sequence = store::add_agent_todo_in(
                    sessions_dir,
                    request_session_id,
                    "fixture-todo-lilac",
                    None,
                    false,
                )
                .expect("todo should save");
                store::resolve_agent_todo_from(
                    sessions_dir,
                    request_session_id,
                    sequence,
                    store::TodoResolution::Completed,
                    None,
                )
                .expect("todo should complete");
            }
            NonPendingAgentRequest::OtherSessionProposal => {
                store::add_agent_proposal_in(
                    sessions_dir,
                    request_session_id,
                    "fixture-proposal-lilac",
                )
                .expect("proposal should save");
            }
            NonPendingAgentRequest::OtherSessionTodo => {
                store::add_agent_todo_in(
                    sessions_dir,
                    request_session_id,
                    "fixture-todo-lilac",
                    None,
                    false,
                )
                .expect("todo should save");
            }
        }

        let result = process_hook_event_impl_with_instruction(
            HookEvent::Stop,
            create_test_input_with_session_and_source(main_session_id, None, None),
            sessions_dir,
            &SideEffects::none(),
            Some(TEST_STOP_HOOK_INSTRUCTION),
        )
        .expect("stop hook should succeed");

        assert_eq!(
            result,
            ProcessResult::StopBlocked(TEST_STOP_HOOK_INSTRUCTION.to_string())
        );
    }

    fn stop_input(engine: Engine, message: &str, stop_hook_active: bool) -> HookInput {
        let mut input: HookInput = serde_json::from_value(serde_json::json!({
            "session_id": "blocked-stop-session",
            "cwd": "/tmp/test",
            "last_assistant_message": message,
            "stop_hook_active": stop_hook_active,
        }))
        .expect("stop payload should deserialize");
        input.engine = engine;
        input
    }

    fn process_test_stop(
        engine: Engine,
        message: &str,
        stop_hook_active: bool,
        sessions_dir: &Path,
    ) -> Result<ProcessResult> {
        process_hook_event_impl_with_instruction(
            HookEvent::Stop,
            stop_input(engine, message, stop_hook_active),
            sessions_dir,
            &SideEffects::none(),
            Some(TEST_STOP_HOOK_INSTRUCTION),
        )
    }

    fn run_hook_and_snapshot(
        event: HookEvent,
        input: HookInput,
        sessions_dir: &Path,
    ) -> Result<(ProcessResult, Option<String>, bool)> {
        let instruction = (event == HookEvent::Stop).then_some(TEST_STOP_HOOK_INSTRUCTION);
        let result = process_hook_event_impl_with_instruction(
            event,
            input,
            sessions_dir,
            &SideEffects::none(),
            instruction,
        )?;
        let session = store::load_session_from(sessions_dir, "blocked-stop-session")
            .expect("session should load")
            .expect("session should exist");
        Ok((
            result,
            session.last_message,
            session.stop_blocked_by_armyknife,
        ))
    }

    #[rstest]
    #[case::claude(Engine::Claude)]
    #[case::codex(Engine::Codex)]
    fn armyknife_block_preserves_the_message_across_continuation_hooks(#[case] engine: Engine) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        let sessions_dir = temp_dir.path();
        let blocked_reason = TEST_STOP_HOOK_INSTRUCTION.to_string();

        let mut recorded = Vec::new();
        recorded.push(
            run_hook_and_snapshot(
                HookEvent::Stop,
                stop_input(engine, "The task is complete.", false),
                sessions_dir,
            )
            .expect("stop hook should succeed"),
        );

        recorded.push(
            run_hook_and_snapshot(
                HookEvent::PostToolUse,
                stop_input(engine, "Tool continuation message.", false),
                sessions_dir,
            )
            .expect("post tool hook should succeed"),
        );

        recorded.push(
            run_hook_and_snapshot(
                HookEvent::PreToolUse,
                stop_input(engine, "Tool preflight message.", false),
                sessions_dir,
            )
            .expect("pre tool hook should succeed"),
        );

        store::update_session_in(sessions_dir, "blocked-stop-session", |session| {
            session.agent_status = Some(AgentStatus {
                kind: "work_finished".to_string(),
                note: "Example completion.".to_string(),
                set_at: None,
                wait: None,
            });
            true
        })
        .expect("session status should update");
        recorded.push(
            run_hook_and_snapshot(
                HookEvent::Stop,
                stop_input(engine, "Status set.", false),
                sessions_dir,
            )
            .expect("stop hook should succeed"),
        );

        store::update_session_in(sessions_dir, "blocked-stop-session", |session| {
            session.agent_status = None;
            true
        })
        .expect("session status should clear");
        recorded.push(
            run_hook_and_snapshot(
                HookEvent::Stop,
                stop_input(engine, "The follow-up turn is complete.", false),
                sessions_dir,
            )
            .expect("stop hook should succeed"),
        );

        assert_eq!(
            recorded,
            vec![
                (
                    ProcessResult::StopBlocked(blocked_reason.clone()),
                    Some("The task is complete.".to_string()),
                    true
                ),
                (
                    ProcessResult::SessionSaved,
                    Some("The task is complete.".to_string()),
                    true
                ),
                (
                    ProcessResult::SessionSaved,
                    Some("The task is complete.".to_string()),
                    true
                ),
                (
                    ProcessResult::SessionSaved,
                    Some("The task is complete.".to_string()),
                    false
                ),
                (
                    ProcessResult::StopBlocked(blocked_reason),
                    Some("The follow-up turn is complete.".to_string()),
                    true,
                ),
            ]
        );
    }

    #[rstest]
    #[case::claude(Engine::Claude)]
    #[case::codex(Engine::Codex)]
    fn user_prompt_submit_clears_the_previous_block_marker(#[case] engine: Engine) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        let sessions_dir = temp_dir.path();
        let blocked_reason = TEST_STOP_HOOK_INSTRUCTION.to_string();

        let first_block = process_test_stop(
            engine,
            "The previous turn is complete.",
            false,
            sessions_dir,
        )
        .expect("stop hook should succeed");
        let prompt_submit = process_hook_event_impl(
            HookEvent::UserPromptSubmit,
            stop_input(engine, "", false),
            sessions_dir,
            &SideEffects::none(),
        )
        .expect("user prompt hook should succeed");
        let after_prompt = store::load_session_from(sessions_dir, "blocked-stop-session")
            .expect("session should load")
            .expect("session should exist");
        let next_block =
            process_test_stop(engine, "The new turn is complete.", false, sessions_dir)
                .expect("stop hook should succeed");
        let after_next_stop = store::load_session_from(sessions_dir, "blocked-stop-session")
            .expect("session should load")
            .expect("session should exist");

        assert_eq!(
            (
                first_block,
                prompt_submit,
                after_prompt.stop_blocked_by_armyknife,
                next_block,
                after_next_stop.last_message,
                after_next_stop.stop_blocked_by_armyknife,
            ),
            (
                ProcessResult::StopBlocked(blocked_reason.clone()),
                ProcessResult::SessionSaved,
                false,
                ProcessResult::StopBlocked(blocked_reason),
                Some("The new turn is complete.".to_string()),
                true,
            )
        );
    }

    #[rstest]
    #[case::claude(Engine::Claude)]
    #[case::codex(Engine::Codex)]
    fn stop_hook_active_does_not_arm_the_message_preservation_marker(#[case] engine: Engine) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        let sessions_dir = temp_dir.path();

        // Another hook can set this flag without armyknife blocking the Stop.
        let external_block_result =
            process_test_stop(engine, "Previous stop message.", true, sessions_dir)
                .expect("stop hook should succeed");
        let after_external_block = store::load_session_from(sessions_dir, "blocked-stop-session")
            .expect("session should load")
            .expect("session should exist");

        let armyknife_block_result =
            process_test_stop(engine, "Current stop message.", false, sessions_dir)
                .expect("stop hook should succeed");
        let after_armyknife_block = store::load_session_from(sessions_dir, "blocked-stop-session")
            .expect("session should load")
            .expect("session should exist");

        assert_eq!(
            (
                external_block_result,
                after_external_block.last_message,
                after_external_block.stop_blocked_by_armyknife,
                armyknife_block_result,
                after_armyknife_block.last_message,
                after_armyknife_block.stop_blocked_by_armyknife,
            ),
            (
                ProcessResult::SessionSaved,
                Some("Previous stop message.".to_string()),
                false,
                ProcessResult::StopBlocked(TEST_STOP_HOOK_INSTRUCTION.to_string(),),
                Some("Current stop message.".to_string()),
                true,
            )
        );
    }

    #[rstest]
    #[case::instruction_only(None, ProcessResult::SessionSaved, SessionStatus::Stopped)]
    #[case::empty_statuses(Some("{}"), ProcessResult::SessionSaved, SessionStatus::Stopped)]
    #[case::configured_status(Some("{ needs_attention: { state: user } }"), ProcessResult::StopBlocked(TEST_STOP_HOOK_INSTRUCTION.to_string()), SessionStatus::Running)]
    fn stop_hook_uses_instruction_from_config(
        #[case] statuses: Option<&str>,
        #[case] expected_result: ProcessResult,
        #[case] expected_status: SessionStatus,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        let config_home = temp_dir.path().join("config");
        let config_dir = config_home.join("armyknife");
        fs::create_dir_all(&config_dir).expect("config directory should be created");
        let mut config_yaml = indoc::indoc! {"
            agent:
              stop_hook_instruction: Please summarize the result before stopping.
        "}
        .to_string();
        if let Some(statuses) = statuses {
            config_yaml.push_str(&format!("  statuses: {statuses}\n"));
        }
        fs::write(config_dir.join("config.yaml"), config_yaml).expect("config should be written");

        let sessions_dir = temp_dir.path().join("sessions");
        fs::create_dir(&sessions_dir).expect("sessions directory should be created");
        let input: HookInput = serde_json::from_value(serde_json::json!({
            "session_id": "test-123",
            "cwd": "/tmp/test",
            "last_assistant_message": "Example response.",
        }))
        .expect("stop payload should deserialize");

        let xdg_config_home = config_home.to_str().expect("config path should be UTF-8");
        let result = temp_env::with_vars(
            [
                ("XDG_CONFIG_HOME", Some(xdg_config_home)),
                ("ARMYKNIFE_AGENT__STOP_HOOK_INSTRUCTION", None::<&str>),
            ],
            || process_hook_event_impl(HookEvent::Stop, input, &sessions_dir, &SideEffects::none()),
        )
        .expect("stop hook should succeed");
        let session = store::load_session_from(&sessions_dir, "test-123")
            .expect("session should load")
            .expect("session should exist");

        assert_eq!((result, session.status), (expected_result, expected_status));
    }

    #[test]
    fn blocked_stop_keeps_session_running_and_skips_side_effects() {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        let sessions_dir = temp_dir.path();
        let tmux_sync_calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let notification_calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let auto_compact_calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let removed_notification_groups = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let side_effects = SideEffects {
            tmux: false,
            notifications: true,
            auto_compact: true,
            transcript_slim: false,
            title_generation: false,
            capture_pr_context: None,
            tq_archive: false,
            track_bg_run_tasks: false,
            redeliver_bg_notifications: false,
            pane_binding: None,
            pane_pid: None,
            removed_notification_groups: Some(removed_notification_groups.clone()),
            tmux_sync_calls: Some(tmux_sync_calls.clone()),
            tq_archive_calls: None,
            notification_calls: Some(notification_calls.clone()),
            auto_compact_calls: Some(auto_compact_calls.clone()),
            transcript_slim_calls: None,
            title_generation_calls: None,
            redelivery_calls: None,
            prompt_resender: None,
        };
        let input: HookInput = serde_json::from_value(serde_json::json!({
            "session_id": "test-123",
            "cwd": "/tmp/test",
            "last_assistant_message": "Example response.",
        }))
        .expect("stop payload should deserialize");

        let result = temp_env::with_vars(
            [
                ("ARMYKNIFE_NOTIFICATION__ENABLED", Some("true")),
                ("ARMYKNIFE_AGENT__AUTO_COMPACT__ENABLED", Some("true")),
            ],
            || {
                process_hook_event_impl_with_instruction(
                    HookEvent::Stop,
                    input,
                    sessions_dir,
                    &side_effects,
                    Some(TEST_STOP_HOOK_INSTRUCTION),
                )
            },
        )
        .expect("stop hook should succeed");
        let saved_session = store::load_session_from(sessions_dir, "test-123")
            .expect("session should load")
            .expect("session should exist");
        let recorded = (
            result,
            saved_session.status,
            tmux_sync_calls
                .lock()
                .expect("tmux sink should lock")
                .clone(),
            removed_notification_groups
                .lock()
                .expect("notification removal sink should lock")
                .clone(),
            notification_calls
                .lock()
                .expect("notification sink should lock")
                .clone(),
            auto_compact_calls
                .lock()
                .expect("auto-compact sink should lock")
                .clone(),
        );

        assert_eq!(
            recorded,
            (
                ProcessResult::StopBlocked(TEST_STOP_HOOK_INSTRUCTION.to_string()),
                SessionStatus::Running,
                vec![(
                    None,
                    Some(SessionStatus::Running),
                    Some("test-123".to_string()),
                    sessions_dir.to_path_buf(),
                )],
                Vec::<String>::new(),
                Vec::<HookEvent>::new(),
                Vec::<String>::new(),
            ),
        );
    }

    #[rstest]
    #[case::missing_session(false, true)]
    #[case::provisional_session(true, true)]
    #[case::bound_session(true, false)]
    fn pane_binding_requirement_tracks_tmux_info(
        #[case] session_exists: bool,
        #[case] expected: bool,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        if session_exists {
            save_test_session(temp_dir.path(), "test-123", |session| {
                if !expected {
                    session.tmux_info = Some(TmuxInfo {
                        session_name: "example".to_string(),
                        window_name: "delegate".to_string(),
                        window_index: 1,
                        pane_id: "%1".to_string(),
                        socket_path: None,
                    });
                }
            });
        }

        assert_eq!(
            session_needs_pane_binding(temp_dir.path(), "test-123")
                .expect("binding check should succeed"),
            expected
        );
    }

    mod hook_log_tests {
        use super::*;
        use rstest::rstest;
        use tempfile::TempDir;

        #[rstest]
        #[case::success_log(true, None)]
        #[case::error_log(false, Some("parse error"))]
        fn creates_hook_log_file(#[case] success: bool, #[case] error_message: Option<&str>) {
            let temp_dir = TempDir::new().expect("temp dir creation should succeed");
            let logs_dir = temp_dir.path().to_path_buf();

            let stdin_content = r#"{"session_id": "test-123"}"#;
            let event = "pre-tool-use";

            let log_path =
                write_hook_log_to_dir(stdin_content, event, success, error_message, &logs_dir)
                    .expect("should succeed");

            assert!(log_path.exists(), "hook log file should be created");

            let written = fs::read_to_string(&log_path).expect("should read log file");

            let expected = if let Some(msg) = error_message {
                formatdoc! {"
                    === Event ===
                    {event}

                    === Status ===
                    error

                    === Error Message ===
                    {msg}

                    === Raw Stdin ===
                    {stdin_content}"}
            } else {
                formatdoc! {"
                    === Event ===
                    {event}

                    === Status ===
                    success

                    === Raw Stdin ===
                    {stdin_content}"}
            };
            assert_eq!(written, expected);
        }

        #[test]
        fn hook_log_filename_format() {
            let temp_dir = TempDir::new().expect("temp dir creation should succeed");
            let logs_dir = temp_dir.path().to_path_buf();

            let log_path = write_hook_log_to_dir("content", "stop", true, None, &logs_dir)
                .expect("should succeed");
            let filename = log_path
                .file_name()
                .expect("should have filename")
                .to_string_lossy();

            assert!(
                filename.starts_with("hook_"),
                "expected to start with 'hook_', got: {filename}"
            );
            assert!(
                filename.ends_with(".log"),
                "expected to end with '.log', got: {filename}"
            );
        }

        #[cfg(unix)]
        #[test]
        fn hook_log_has_restrictive_permissions() {
            use std::os::unix::fs::PermissionsExt;

            let temp_dir = TempDir::new().expect("temp dir creation should succeed");
            let logs_dir = temp_dir.path().to_path_buf();

            let log_path = write_hook_log_to_dir("content", "stop", true, None, &logs_dir)
                .expect("should succeed");
            let metadata = fs::metadata(&log_path).expect("should get metadata");
            let mode = metadata.permissions().mode() & 0o777;

            assert_eq!(mode, 0o600, "hook log file should have 0600 permissions");
        }

        #[test]
        fn logs_dir_uses_cache_directory() {
            let logs = logs_dir().expect("should have cache directory");
            assert!(
                logs.ends_with("cc/logs"),
                "expected to end with 'cc/logs', got: {logs:?}"
            );
        }
    }

    mod session_start_tests {
        use super::*;
        use rstest::{fixture, rstest};
        use tempfile::TempDir;

        /// Creates a temporary directory for session storage.
        fn create_temp_sessions_dir() -> TempDir {
            TempDir::new().expect("temp dir creation should succeed")
        }

        #[fixture]
        fn stopped_session_store() -> TempDir {
            let temp_dir = create_temp_sessions_dir();
            let mut session = create_test_session(None);
            session.status = SessionStatus::Stopped;
            store::save_session_to(temp_dir.path(), &session).expect("session should save");
            temp_dir
        }

        #[test]
        fn hook_unarchives_existing_session_without_dropping_metadata() {
            let temp_dir = create_temp_sessions_dir();
            let sessions_dir = temp_dir.path();
            let mut session = create_test_session(None);
            session.archived_at = Some(Utc::now());
            session.label = Some("retained label".to_string());
            session.crit_urls = vec!["https://example.invalid/review".to_string()];
            session.ancestor_session_ids = vec!["parent-session".to_string()];
            session
                .pending_human_review_ids
                .insert("review-id".to_string());
            session
                .pending_bg_task_ids
                .insert("background-task".to_string());
            session
                .pending_agent_task_ids
                .insert("agent-task".to_string());
            store::save_session_to(sessions_dir, &session).expect("save should succeed");

            process_hook_event_impl(
                HookEvent::UserPromptSubmit,
                create_test_input(None),
                sessions_dir,
                &SideEffects::none(),
            )
            .expect("hook should succeed");

            let reloaded = store::load_session_from(sessions_dir, "test-123")
                .expect("load should succeed")
                .expect("session should remain available by id");
            assert_eq!(
                (
                    reloaded.status,
                    reloaded.archived_at,
                    reloaded.label,
                    reloaded.crit_urls,
                    reloaded.ancestor_session_ids,
                    reloaded.pending_human_review_ids,
                    reloaded.pending_bg_task_ids,
                    reloaded.pending_agent_task_ids,
                ),
                (
                    SessionStatus::Running,
                    None,
                    Some("retained label".to_string()),
                    vec!["https://example.invalid/review".to_string()],
                    vec!["parent-session".to_string()],
                    BTreeSet::from(["review-id".to_string()]),
                    BTreeSet::from(["background-task".to_string()]),
                    BTreeSet::from(["agent-task".to_string()]),
                ),
            );
        }

        #[rstest]
        #[case::startup_skips(Some("startup"), ProcessResult::Skipped)]
        #[case::resume_creates_session(Some("resume"), ProcessResult::SessionSaved)]
        #[case::none_creates_session(None, ProcessResult::SessionSaved)]
        fn session_start_with_source(
            #[case] source: Option<&str>,
            #[case] expected_result: ProcessResult,
        ) {
            let temp_dir = create_temp_sessions_dir();

            // When `claude -c` resumes a session, Claude Code fires two SessionStart hooks:
            // - "startup" with a new (unwanted) session_id -> should be skipped
            // - "resume" with the actual session_id -> should create session
            let input = create_test_input_with_source(None, source);

            let result = process_hook_event_impl(
                HookEvent::SessionStart,
                input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("should succeed");

            assert_eq!(
                result, expected_result,
                "source={:?} should return {:?}",
                source, expected_result
            );
        }

        #[test]
        fn resume_session_start_advances_watch_web_generation() {
            let temp_dir = create_temp_sessions_dir();
            let first_input = create_test_input_with_source(None, Some("resume"));

            process_hook_event_impl(
                HookEvent::SessionStart,
                first_input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("resume SessionStart should save the session");
            let first_generation =
                store::watch_web_session_start_generation_from(temp_dir.path(), "test-123")
                    .expect("first session start generation should load");

            let second_input = create_test_input_with_source(None, Some("resume"));
            process_hook_event_impl(
                HookEvent::SessionStart,
                second_input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("second resume SessionStart should save the session");

            assert_eq!(
                (
                    first_generation,
                    store::watch_web_session_start_generation_from(temp_dir.path(), "test-123",)
                        .expect("second session start generation should load"),
                ),
                (1, 2),
            );
        }

        #[rstest]
        #[case::codex_resume(Some("resume"), Engine::Codex, ProcessResult::SessionSaved, true)]
        #[case::claude_resume(Some("resume"), Engine::Claude, ProcessResult::SessionSaved, true)]
        #[case::startup(Some("startup"), Engine::Codex, ProcessResult::Skipped, false)]
        #[case::source_missing(None, Engine::Codex, ProcessResult::SessionSaved, false)]
        fn session_resume_starts_redelivery_only_for_resume_source(
            #[case] source: Option<&str>,
            #[case] engine: Engine,
            #[case] expected_result: ProcessResult,
            #[case] expected_redelivery: bool,
        ) {
            let temp_dir = create_temp_sessions_dir();
            let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
            let mut side_effects = SideEffects::none();
            side_effects.redeliver_bg_notifications = true;
            side_effects.redelivery_calls = Some(calls.clone());
            let mut input = create_test_input_with_source(None, source);
            input.engine = engine;

            let result = process_hook_event_impl(
                HookEvent::SessionStart,
                input,
                temp_dir.path(),
                &side_effects,
            )
            .expect("session-start should succeed");
            let redelivery_calls = calls
                .lock()
                .expect("redelivery calls should be readable")
                .clone();

            assert_eq!(
                (result, redelivery_calls),
                (
                    expected_result,
                    if expected_redelivery {
                        vec!["test-123".to_string()]
                    } else {
                        Vec::new()
                    },
                ),
            );
        }

        #[rstest]
        #[case::startup_existing(Some("startup"), ProcessResult::Skipped, SessionStatus::Stopped)]
        #[case::resume(Some("resume"), ProcessResult::SessionSaved, SessionStatus::Stopped)]
        #[case::source_missing(None, ProcessResult::SessionSaved, SessionStatus::Running)]
        fn session_start_persists_model(
            #[case] source: Option<&str>,
            #[case] expected_result: ProcessResult,
            #[case] expected_status: SessionStatus,
            stopped_session_store: TempDir,
        ) {
            let mut input = create_test_input_with_source(None, source);
            input.model = Some("fixture-model-amber".to_string());
            let result = process_hook_event_impl(
                HookEvent::SessionStart,
                input,
                stopped_session_store.path(),
                &SideEffects::none(),
            )
            .expect("session-start should succeed");
            let reloaded = store::load_session_from(stopped_session_store.path(), "test-123")
                .expect("session should load")
                .expect("session should exist");

            assert_eq!(
                (result, reloaded.model.as_deref(), reloaded.status),
                (
                    expected_result,
                    Some("fixture-model-amber"),
                    expected_status
                ),
            );
        }

        #[rstest]
        #[case::hook_model(Some("fixture-model-amber"), None, "fixture-model-amber")]
        #[case::transcript_fallback(
            None,
            Some(r#"{"type":"assistant","message":{"model":"fixture-model-cobalt"}}"#),
            "fixture-model-cobalt"
        )]
        fn startup_session_start_persists_model(
            #[case] hook_model: Option<&str>,
            #[case] transcript_content: Option<&str>,
            #[case] expected_model: &str,
        ) {
            let temp_dir = create_temp_sessions_dir();
            let transcript = transcript_content.map(|content| {
                let transcript =
                    tempfile::NamedTempFile::new().expect("transcript should be created");
                std::fs::write(transcript.path(), content).expect("transcript should be written");
                transcript
            });
            let mut input = create_test_input_with_source(None, Some("startup"));
            input.model = hook_model.map(str::to_owned);
            input.transcript_path = transcript
                .as_ref()
                .map(|transcript| transcript.path().to_path_buf());

            let result = process_hook_event_impl(
                HookEvent::SessionStart,
                input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("session-start should succeed");
            let reloaded = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load")
                .expect("startup model should create a session record");

            assert_eq!(
                (result, reloaded.model.as_deref(), reloaded.status),
                (
                    ProcessResult::SessionSaved,
                    Some(expected_model),
                    SessionStatus::Ended,
                ),
            );

            let mut prompt_input = create_test_input(None);
            prompt_input.transcript_path = transcript
                .as_ref()
                .map(|transcript| transcript.path().to_path_buf());
            let prompt_result = process_hook_event_impl(
                HookEvent::UserPromptSubmit,
                prompt_input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("user-prompt-submit should succeed");
            let active_session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load")
                .expect("session should remain available after the prompt");

            assert_eq!(
                (
                    prompt_result,
                    active_session.model.as_deref(),
                    active_session.status,
                ),
                (
                    ProcessResult::SessionSaved,
                    Some(expected_model),
                    SessionStatus::Running,
                ),
            );
        }

        #[test]
        fn startup_model_moves_to_the_restored_session_id() {
            let temp_dir = create_temp_sessions_dir();
            let transcript = tempfile::NamedTempFile::new().expect("transcript should be created");
            let mut startup_input = create_test_input_with_source(None, Some("startup"));
            startup_input.session_id = "temporary-session".to_string();
            startup_input.transcript_path = Some(transcript.path().to_path_buf());
            startup_input.model = Some("fixture-model-cobalt".to_string());

            let startup_result = process_hook_event_impl(
                HookEvent::SessionStart,
                startup_input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("startup should succeed");
            let startup_session = store::load_session_from(temp_dir.path(), "temporary-session")
                .expect("startup session should load")
                .expect("startup metadata should be retained");

            let mut resume_input = create_test_input_with_source(None, Some("resume"));
            resume_input.session_id = "restored-session".to_string();
            resume_input.transcript_path = Some(transcript.path().to_path_buf());
            let resume_result = process_hook_event_impl(
                HookEvent::SessionStart,
                resume_input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("resume should succeed");
            let restored_session = store::load_session_from(temp_dir.path(), "restored-session")
                .expect("restored session should load")
                .expect("resume should create a session record");
            let temporary_session = store::load_session_from(temp_dir.path(), "temporary-session")
                .expect("temporary session should load");

            assert_eq!(
                (
                    startup_result,
                    startup_session.model.as_deref(),
                    startup_session.status,
                    resume_result,
                    restored_session.model.as_deref(),
                    restored_session.status,
                    temporary_session.is_none(),
                ),
                (
                    ProcessResult::SessionSaved,
                    Some("fixture-model-cobalt"),
                    SessionStatus::Ended,
                    ProcessResult::SessionSaved,
                    Some("fixture-model-cobalt"),
                    SessionStatus::Stopped,
                    true,
                ),
            );
        }

        #[rstest]
        fn post_model_switch_persists_model_without_changing_status(
            stopped_session_store: TempDir,
        ) {
            let mut input = create_test_input(None);
            input.to_model = Some("fixture-model-cobalt".to_string());
            let result = process_hook_event_impl(
                HookEvent::PostModelSwitch,
                input,
                stopped_session_store.path(),
                &SideEffects::none(),
            )
            .expect("post-model-switch should succeed");
            let reloaded = store::load_session_from(stopped_session_store.path(), "test-123")
                .expect("session should load")
                .expect("session should exist");

            assert_eq!(
                (result, reloaded.model.as_deref(), reloaded.status),
                (
                    ProcessResult::SessionSaved,
                    Some("fixture-model-cobalt"),
                    SessionStatus::Stopped,
                ),
            );
        }

        #[test]
        fn codex_hook_persists_model_and_latest_transcript_effort() {
            let temp_dir = create_temp_sessions_dir();
            let transcript = tempfile::NamedTempFile::new().expect("transcript should be created");
            std::fs::write(
                transcript.path(),
                indoc::indoc! {r#"
                    {"type":"turn_context","payload":{"model":"fixture-model-amber","effort":"low"}}
                    {"type":"turn_context","payload":{"model":"fixture-model-cobalt","effort":"high"}}
                "#},
            )
            .expect("transcript should be written");

            let mut input = create_test_input(None);
            input.engine = Engine::Codex;
            input.model = Some("fixture-model-cobalt".to_string());
            input.transcript_path = Some(transcript.path().to_path_buf());
            process_hook_event_impl(
                HookEvent::PreToolUse,
                input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("Codex hook should save the session");
            let reloaded = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load")
                .expect("session should exist");

            assert_eq!(
                (reloaded.model.as_deref(), reloaded.effort.as_deref()),
                (Some("fixture-model-cobalt"), Some("high")),
            );
        }

        #[test]
        fn claude_c_resume_scenario() {
            let temp_dir = create_temp_sessions_dir();

            // Simulate `claude -c` which fires two SessionStart hooks in quick succession.
            // The "startup" event should be skipped, "resume" should create the session.

            // First event: "startup" with a new (unwanted) session_id
            let startup_input = create_test_input_with_source(None, Some("startup"));
            let startup_result = process_hook_event_impl(
                HookEvent::SessionStart,
                startup_input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("startup should succeed");
            assert_eq!(
                startup_result,
                ProcessResult::Skipped,
                "startup event should be skipped to prevent empty session creation"
            );

            // Second event: "resume" with the actual session_id being restored
            let resume_input = create_test_input_with_source(None, Some("resume"));
            let resume_result = process_hook_event_impl(
                HookEvent::SessionStart,
                resume_input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("resume should succeed");
            assert_eq!(
                resume_result,
                ProcessResult::SessionSaved,
                "resume event should create the session"
            );
        }

        #[test]
        fn new_session_without_c_flag() {
            let temp_dir = create_temp_sessions_dir();

            // Simulate `claude` (without -c) which fires only one SessionStart hook.
            // Since source="startup", the session is NOT created on SessionStart.
            // Session will be created on first user-prompt-submit instead.
            let input = create_test_input_with_source(None, Some("startup"));

            let result = process_hook_event_impl(
                HookEvent::SessionStart,
                input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("should succeed");

            assert_eq!(
                result,
                ProcessResult::Skipped,
                "new session startup should be skipped; session created on user-prompt-submit"
            );
        }

        #[rstest]
        #[case::missing_prompt(Engine::Claude, None)]
        #[case::claude_prompt(Engine::Claude, Some("Example user prompt"))]
        #[case::codex_prompt(Engine::Codex, Some("Example user prompt"))]
        fn user_prompt_submit_creates_session(
            #[case] engine: Engine,
            #[case] prompt: Option<&str>,
        ) {
            let temp_dir = create_temp_sessions_dir();

            // Verify that user-prompt-submit creates a session (for new sessions that
            // skipped SessionStart due to source="startup")
            let mut input = create_test_input(None);
            input.engine = engine;
            input.prompt = prompt.map(str::to_string);

            let result = process_hook_event_impl(
                HookEvent::UserPromptSubmit,
                input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("should succeed");

            let session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load")
                .expect("session should exist");
            assert_eq!(
                (result, session.last_prompted_at == Some(session.updated_at)),
                (ProcessResult::SessionSaved, true),
            );
        }

        #[test]
        fn watch_web_peer_initial_prompt_uses_launch_timestamp() {
            let temp_dir = create_temp_sessions_dir();
            let env = EnvVars {
                session_launch_id: Some("launch-fixture".to_string()),
                session_has_initial_prompt: Some(true),
                ..EnvVars::default()
            };
            let startup_result = process_hook_event_impl_with_env(
                HookEvent::SessionStart,
                create_test_input_with_source(None, Some("startup")),
                temp_dir.path(),
                &SideEffects::none(),
                None,
                env,
            )
            .expect("watch-web session should start");
            let startup_session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load after startup")
                .expect("session should exist after startup");
            let launch_prompt_at = startup_session.last_prompted_at;
            let marker = store::watch_web_user_marker_from(temp_dir.path(), "test-123")
                .expect("watch-web marker should load")
                .expect("watch-web marker should exist");
            let prefixed_message = crate::commands::agent::watch_web_user_marker::prefix_message(
                &marker,
                "Example user prompt",
            );
            let prompt = indoc::formatdoc! {"
                Another Claude session sent a message:
                {prefixed_message}
            "};
            let mut input = create_test_input(None);
            input.prompt = Some(prompt.clone());

            let result = process_hook_event_impl(
                HookEvent::UserPromptSubmit,
                input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("watch-web initial prompt should succeed");
            let session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load")
                .expect("session should exist");

            assert_eq!(
                (
                    crate::commands::agent::peer_message::is_peer_message(Some(&prompt)),
                    startup_result,
                    launch_prompt_at == Some(startup_session.created_at),
                    result,
                    session.last_prompted_at == launch_prompt_at,
                ),
                (
                    true,
                    ProcessResult::SessionSaved,
                    true,
                    ProcessResult::SessionSaved,
                    true,
                ),
            );
        }

        #[rstest]
        #[case::claude(Engine::Claude)]
        #[case::codex(Engine::Codex)]
        fn agent_new_initial_prompt_is_skipped_but_the_next_human_prompt_is_recorded(
            #[case] engine: Engine,
        ) {
            let temp_dir = create_temp_sessions_dir();
            store::mark_pending_initial_prompt_from(temp_dir.path(), "test-123")
                .expect("initial prompt marker should be saved");

            let mut initial_prompt = create_test_input(None);
            initial_prompt.engine = engine;
            initial_prompt.prompt = Some("Example launch prompt".to_string());
            let initial_result = process_hook_event_impl(
                HookEvent::UserPromptSubmit,
                initial_prompt,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("initial prompt should succeed");
            let initial_session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load")
                .expect("session should exist");
            let initial_snapshot = (
                initial_result,
                initial_session.last_prompted_at.map(|_| "<timestamp>"),
            );

            let mut human_prompt = create_test_input(None);
            human_prompt.engine = engine;
            human_prompt.prompt = Some("Example follow-up prompt".to_string());
            let human_result = process_hook_event_impl(
                HookEvent::UserPromptSubmit,
                human_prompt,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("follow-up prompt should succeed");
            let human_session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load")
                .expect("session should exist");
            let human_snapshot = (
                human_result,
                human_session.last_prompted_at == Some(human_session.updated_at),
            );

            assert_eq!(
                (initial_snapshot, human_snapshot),
                (
                    (ProcessResult::SessionSaved, None),
                    (ProcessResult::SessionSaved, true),
                ),
            );
        }

        #[rstest]
        #[case::peer(
            None,
            indoc::indoc! {"
                Another Claude session sent a message:
                Continue the review.
            "},
            "previous"
        )]
        #[case::armyknife_peer(
            None,
            indoc::indoc! {"
                <peer-message>
                - From session_id: fixture-peer-id

                Continue the review.
                </peer-message>
            "},
            "previous"
        )]
        #[case::task_notification(
            None,
            indoc::indoc! {"
                <task-notification>
                <task-id>fixture-task-id</task-id>
                <status>completed</status>
                </task-notification>
            "},
            "previous"
        )]
        #[case::task_notification_with_leading_whitespace(
            None,
            " \t<task-notification><task-id>fixture-task-id</task-id><status>completed</status></task-notification>",
            "previous"
        )]
        #[case::prefixed_task_notification(
            None,
            indoc::indoc! {"
                [SYSTEM NOTIFICATION - NOT USER INPUT]
                <task-notification><task-id>fixture-task-id</task-id><status>completed</status></task-notification>
            "},
            "previous"
        )]
        #[case::check_in_with_follow_up(
            None,
            indoc::indoc! {"
                <task-notification>
                <summary>Fixture task remains active</summary>
                </task-notification>
                This is a check-in, not a completion. The fictional task may be working quietly.
            "},
            "previous"
        )]
        #[case::human(None, "Continue the review.", "updated")]
        #[case::human_quoting_notification(
            None,
            "Please inspect this quoted notification: <task-notification>Fixture text</task-notification>",
            "updated"
        )]
        #[case::human_starts_with_quoted_notification(
            None,
            "<task-notification><summary>Fixture text</summary></task-notification>\nPlease explain this quoted notification.",
            "updated"
        )]
        #[case::subagent(Some("subagent-id"), "Continue the review.", "previous")]
        fn prompt_timestamp_tracks_human_input(
            #[case] agent_id: Option<&str>,
            #[case] prompt: &str,
            #[case] expected_prompt_timestamp: &str,
        ) {
            let temp_dir = create_temp_sessions_dir();
            let initial_result = process_hook_event_impl(
                HookEvent::UserPromptSubmit,
                create_test_input(None),
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("initial user prompt should succeed");
            assert_eq!(initial_result, ProcessResult::SessionSaved);

            let previous_prompt_at = Utc::now() - chrono::Duration::hours(1);
            let mut session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load")
                .expect("session should exist");
            session.last_prompted_at = Some(previous_prompt_at);
            store::save_session_to(temp_dir.path(), &session).expect("session should save");

            let mut input = create_test_input(None);
            input.agent_id = agent_id.map(str::to_owned);
            input.prompt = Some(prompt.to_string());
            process_hook_event_impl(
                HookEvent::UserPromptSubmit,
                input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("peer prompt should succeed");

            let session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load")
                .expect("session should exist");
            let prompt_timestamp_state = (
                session.last_prompted_at == Some(previous_prompt_at),
                session.last_prompted_at == Some(session.updated_at),
            );
            assert_eq!(
                prompt_timestamp_state,
                (
                    expected_prompt_timestamp == "previous",
                    expected_prompt_timestamp == "updated",
                ),
            );
        }

        #[rstest]
        #[case::claude(Engine::Claude, "/enable-vibe-coding")]
        #[case::codex(Engine::Codex, "$enable-vibe-coding")]
        fn user_prompt_submit_persists_vibe_activation(
            #[case] engine: Engine,
            #[case] prompt: &str,
        ) {
            let temp_dir = create_temp_sessions_dir();
            let mut input = create_test_input(None);
            input.engine = engine;
            input.prompt = Some(prompt.to_owned());

            temp_env::with_vars(
                [
                    (EnvVars::session_label_name(), None::<&str>),
                    (EnvVars::session_work_type_name(), None::<&str>),
                    (EnvVars::session_vibe_launch_name(), None::<&str>),
                    (EnvVars::ancestor_session_ids_name(), None::<&str>),
                ],
                || {
                    process_hook_event_impl(
                        HookEvent::UserPromptSubmit,
                        input,
                        temp_dir.path(),
                        &SideEffects::none(),
                    )
                    .expect("user-prompt-submit should succeed");

                    let session = store::load_session_from(temp_dir.path(), "test-123")
                        .expect("session should load")
                        .expect("session should exist");
                    assert!(session.vibe_enabled);
                },
            );
        }

        #[test]
        fn user_prompt_submit_persists_captured_pr_context() {
            let temp_dir = create_temp_sessions_dir();
            let mut side_effects = SideEffects::none();
            side_effects.capture_pr_context = Some(std::sync::Arc::new(fixed_context_capture));

            let actual = temp_env::with_vars(
                [
                    (EnvVars::session_label_name(), None::<&str>),
                    (EnvVars::session_work_type_name(), None::<&str>),
                    (EnvVars::session_vibe_launch_name(), None::<&str>),
                    (EnvVars::ancestor_session_ids_name(), None::<&str>),
                ],
                || {
                    process_hook_event_impl(
                        HookEvent::UserPromptSubmit,
                        create_test_input(None),
                        temp_dir.path(),
                        &side_effects,
                    )
                    .expect("user-prompt-submit should succeed");

                    let session = store::load_session_from(temp_dir.path(), "test-123")
                        .expect("session should load")
                        .expect("session should exist");
                    let mut actual =
                        serde_json::to_value(session).expect("session should serialize");
                    actual["created_at"] = serde_json::json!("<timestamp>");
                    actual["updated_at"] = serde_json::json!("<timestamp>");
                    actual["last_prompted_at"] = serde_json::json!("<timestamp>");
                    actual
                },
            );

            assert_eq!(
                actual,
                serde_json::json!({
                    "session_id": "test-123",
                    "pr_context": {
                        "owner": "sample-owner",
                        "repo": "sample-repo",
                        "branch": "sample-branch",
                        "worktree_path": "/workspace/sample-worktree",
                        "checklist_item_id": "sample-item"
                    },
                    "cwd": "/tmp/test",
                    "transcript_path": null,
                    "tty": null,
                    "tmux_info": null,
                    "status": "running",
                    "created_at": "<timestamp>",
                    "updated_at": "<timestamp>",
                    "last_prompted_at": "<timestamp>",
                    "last_message": null,
                    "current_tool": null,
                    "label": null,
                    "work_type": null,
                    "ancestor_session_ids": [],
                    "pending_bg_task_ids": [],
                    "pending_agent_task_ids": [],
                    "pending_permission_agent_ids": [],
                    "read_at": null,
                    "sweep_signaled": false,
                    "engine": "claude"
                }),
            );
        }

        #[test]
        fn concurrent_permission_hooks_preserve_both_agent_mutations() {
            let temp_dir = create_temp_sessions_dir();
            let (capture_started_tx, capture_started_rx) = std::sync::mpsc::channel();
            let (resume_capture_tx, resume_capture_rx) = std::sync::mpsc::channel();
            let resume_capture_rx = std::sync::Arc::new(std::sync::Mutex::new(resume_capture_rx));
            let mut waiting_side_effects = SideEffects::none();
            waiting_side_effects.capture_pr_context = Some(std::sync::Arc::new(move |_| {
                capture_started_tx
                    .send(())
                    .expect("capture should signal the unlocked interval");
                resume_capture_rx
                    .lock()
                    .expect("capture gate should not be poisoned")
                    .recv()
                    .expect("capture gate should be released");
                None
            }));

            let worker_dir = temp_dir.path().to_path_buf();
            let worker = std::thread::spawn(move || {
                let mut input =
                    create_test_input_with_session_and_source("race-session", None, None);
                input.agent_id = Some("waiting-hook".to_string());
                process_hook_event_impl(
                    HookEvent::PermissionRequest,
                    input,
                    &worker_dir,
                    &waiting_side_effects,
                )
                .expect("waiting hook should save its mutation")
            });

            capture_started_rx
                .recv()
                .expect("first hook should reach context capture after releasing its lock");

            let mut competing_input =
                create_test_input_with_session_and_source("race-session", None, None);
            competing_input.agent_id = Some("competing-hook".to_string());
            let competing_result = process_hook_event_impl(
                HookEvent::PermissionRequest,
                competing_input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("competing hook should create the session");
            resume_capture_tx
                .send(())
                .expect("first hook should resume after the competing write");
            let waiting_result = worker.join().expect("first hook should finish");

            let session = store::load_session_from(temp_dir.path(), "race-session")
                .expect("session should load")
                .expect("competing hook should have created the session");
            assert_eq!(
                (
                    competing_result,
                    waiting_result,
                    session.status,
                    session.pending_permission_agent_ids,
                ),
                (
                    ProcessResult::SessionSaved,
                    ProcessResult::SessionSaved,
                    SessionStatus::WaitingInput,
                    BTreeSet::from(["competing-hook".to_string(), "waiting-hook".to_string(),]),
                ),
            );
        }

        #[test]
        fn session_creation_restores_vibe_launch_and_ancestor_env() {
            let temp_dir = create_temp_sessions_dir();

            let actual = temp_env::with_vars(
                [
                    (EnvVars::session_label_name(), None::<&str>),
                    (EnvVars::session_work_type_name(), None::<&str>),
                    (EnvVars::session_vibe_launch_name(), Some("1")),
                    (EnvVars::ancestor_session_ids_name(), Some("root, parent")),
                ],
                || {
                    process_hook_event_impl(
                        HookEvent::SessionStart,
                        create_test_input_with_source(None, Some("resume")),
                        temp_dir.path(),
                        &SideEffects::none(),
                    )
                    .expect("session-start should succeed");

                    let session = store::load_session_from(temp_dir.path(), "test-123")
                        .expect("session should load")
                        .expect("session should exist");
                    let mut actual =
                        serde_json::to_value(session).expect("session should serialize");
                    actual["created_at"] = serde_json::json!("<timestamp>");
                    actual["updated_at"] = serde_json::json!("<timestamp>");
                    actual
                },
            );

            let mut expected = create_test_session(None);
            expected.launched_with_vibe = true;
            expected.ancestor_session_ids = vec!["root".to_string(), "parent".to_string()];
            expected.status = SessionStatus::Stopped;
            let mut expected =
                serde_json::to_value(expected).expect("expected session should serialize");
            expected["created_at"] = serde_json::json!("<timestamp>");
            expected["updated_at"] = serde_json::json!("<timestamp>");

            assert_eq!(actual, expected);
        }

        #[test]
        fn session_creation_persists_child_launch_permission_from_env() {
            let temp_dir = create_temp_sessions_dir();

            let actual = temp_env::with_vars(
                [
                    (EnvVars::session_label_name(), None::<&str>),
                    (EnvVars::session_work_type_name(), None::<&str>),
                    (EnvVars::session_child_launch_name(), Some("deny")),
                    (EnvVars::session_vibe_launch_name(), None::<&str>),
                    (EnvVars::ancestor_session_ids_name(), None::<&str>),
                ],
                || {
                    process_hook_event_impl(
                        HookEvent::SessionStart,
                        create_test_input_with_source(None, Some("resume")),
                        temp_dir.path(),
                        &SideEffects::none(),
                    )
                    .expect("session-start should succeed");

                    let session = store::load_session_from(temp_dir.path(), "test-123")
                        .expect("session should load")
                        .expect("session should exist");
                    let mut actual =
                        serde_json::to_value(session).expect("session should serialize");
                    actual["created_at"] = serde_json::json!("<timestamp>");
                    actual["updated_at"] = serde_json::json!("<timestamp>");
                    actual
                },
            );

            let mut expected = create_test_session(None);
            expected.child_launch = ChildLaunchPermission::Deny;
            expected.status = SessionStatus::Stopped;
            let mut expected =
                serde_json::to_value(expected).expect("expected session should serialize");
            expected["created_at"] = serde_json::json!("<timestamp>");
            expected["updated_at"] = serde_json::json!("<timestamp>");

            assert_eq!(actual, expected);
        }

        #[rstest]
        #[case::claude(Engine::Claude)]
        #[case::codex(Engine::Codex)]
        fn user_prompt_submit_clears_agent_status(
            #[case] engine: Engine,
            #[values(false, true)] clear_pending: bool,
        ) {
            let temp_dir = create_temp_sessions_dir();
            let mut existing = create_test_session(None);
            existing.agent_status = Some(AgentStatus {
                kind: "external_wait".to_string(),
                note: "waiting for CI".to_string(),
                set_at: None,
                wait: None,
            });
            existing.agent_status_clear_pending = clear_pending;
            store::save_session_to(temp_dir.path(), &existing).expect("session should save");
            let mut input = create_test_input(None);
            input.engine = engine;

            temp_env::with_vars([("TMUX_PANE", None::<&str>)], || {
                process_hook_event_impl(
                    HookEvent::UserPromptSubmit,
                    input,
                    temp_dir.path(),
                    &SideEffects::none(),
                )
                .expect("user-prompt-submit should succeed");
            });

            assert_eq!(
                load_agent_status_state(temp_dir.path()),
                (None, false, SessionStatus::Running)
            );
        }

        #[rstest]
        #[case::notified_on_stop(HookEvent::Stop, None, true, false, SessionStatus::Stopped)]
        #[case::notified_on_failed_stop(
            HookEvent::StopFailure,
            None,
            true,
            false,
            SessionStatus::Failed
        )]
        #[case::notified_on_interrupt(
            HookEvent::Interrupt,
            None,
            true,
            false,
            SessionStatus::Stopped
        )]
        #[case::still_waiting_after_interrupt(
            HookEvent::Interrupt,
            None,
            false,
            true,
            SessionStatus::Stopped
        )]
        #[case::still_waiting(HookEvent::Stop, None, false, true, SessionStatus::Stopped)]
        #[case::subagent_stop(
            HookEvent::Stop,
            Some("subagent"),
            true,
            true,
            SessionStatus::Running
        )]
        fn stop_drops_a_status_only_after_its_wait_was_notified(
            #[case] event: HookEvent,
            #[case] agent_id: Option<&str>,
            #[case] notified: bool,
            #[case] kept: bool,
            #[case] session_status: SessionStatus,
        ) {
            let temp_dir = create_temp_sessions_dir();
            let status = AgentStatus {
                kind: "external_wait".to_string(),
                note: "waiting for a pull request".to_string(),
                set_at: None,
                wait: Some(crate::commands::agent::types::AgentWait {
                    targets: vec![crate::commands::agent::types::WaitTarget::TqTask { number: 1 }],
                    observed: Vec::new(),
                    notified,
                }),
            };
            let mut existing = create_test_session(None);
            existing.agent_status = Some(status.clone());
            store::save_session_to(temp_dir.path(), &existing).expect("session should save");

            let mut input = create_test_input(None);
            input.agent_id = agent_id.map(str::to_string);

            process_hook_event_impl(event, input, temp_dir.path(), &SideEffects::none())
                .expect("stop hook should succeed");

            assert_eq!(
                load_agent_status_state(temp_dir.path()),
                (kept.then_some(status), kept, session_status)
            );
        }

        #[rstest]
        #[case::peer_message("Another Claude session sent a message:")]
        #[case::task_notification(
            "<task-notification>background work finished</task-notification>"
        )]
        fn notification_prompt_keeps_status_until_main_thread_tool_use(#[case] prompt: &str) {
            let temp_dir = create_temp_sessions_dir();
            let expected_status = AgentStatus {
                kind: "external_wait".to_string(),
                note: "waiting for CI".to_string(),
                set_at: None,
                wait: None,
            };
            let mut existing = create_test_session(None);
            existing.agent_status = Some(expected_status.clone());
            store::save_session_to(temp_dir.path(), &existing).expect("session should save");

            process_hook_event_impl(
                HookEvent::Stop,
                create_test_input(None),
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("stop hook should succeed");
            let after_stop = load_agent_status_state(temp_dir.path());

            let mut input = create_test_input(None);
            input.prompt = Some(prompt.to_string());
            process_hook_event_impl(
                HookEvent::UserPromptSubmit,
                input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("notification prompt should succeed");
            let after_notification = load_agent_status_state(temp_dir.path());

            process_hook_event_impl(
                HookEvent::Stop,
                create_test_input(None),
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("stop after notification should succeed");
            let after_idle_stop = load_agent_status_state(temp_dir.path());

            process_hook_event_impl(
                HookEvent::PostToolUse,
                create_test_input_with_tool("Bash", None),
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("main-thread tool use should succeed");
            let after_tool_use = load_agent_status_state(temp_dir.path());

            assert_eq!(
                [
                    after_stop,
                    after_notification,
                    after_idle_stop,
                    after_tool_use
                ],
                [
                    (Some(expected_status.clone()), true, SessionStatus::Stopped),
                    (Some(expected_status.clone()), true, SessionStatus::Running),
                    (Some(expected_status), true, SessionStatus::Stopped),
                    (None, false, SessionStatus::Running),
                ]
            );
        }

        #[rstest]
        #[case::main_agent(None)]
        #[case::subagent(Some("agent-a"))]
        fn user_prompt_submit_keeps_unanswered_proposals_open(#[case] agent_id: Option<&str>) {
            let temp_dir = create_temp_sessions_dir();
            let session = create_test_session(None);
            store::save_session_to(temp_dir.path(), &session).expect("session should save");
            store::add_agent_proposal_in(temp_dir.path(), "test-123", "{}")
                .expect("proposal should save");
            store::add_agent_proposal_in(temp_dir.path(), "test-123", "{}")
                .expect("second proposal should save");
            let mut input = create_test_input(None);
            input.agent_id = agent_id.map(str::to_string);

            temp_env::with_vars([("TMUX_PANE", None::<&str>)], || {
                process_hook_event_impl(
                    HookEvent::UserPromptSubmit,
                    input,
                    temp_dir.path(),
                    &SideEffects::none(),
                )
                .expect("user-prompt-submit should succeed");
            });

            let proposals = store::agent_proposals_from(temp_dir.path(), "test-123")
                .expect("proposals should load");
            let unanswered = proposals
                .iter()
                .map(|proposal| (proposal.answer.is_none(), proposal.resolved_at.is_none()))
                .collect::<Vec<_>>();

            assert_eq!(unanswered, vec![(true, true), (true, true)]);
        }

        #[rstest]
        #[case::claude(Engine::Claude)]
        #[case::codex(Engine::Codex)]
        fn stop_keeps_agent_status(#[case] engine: Engine) {
            let temp_dir = create_temp_sessions_dir();
            let expected = AgentStatus {
                kind: "external_wait".to_string(),
                note: "waiting for CI".to_string(),
                set_at: None,
                wait: None,
            };
            let mut existing = create_test_session(None);
            existing.agent_status = Some(expected.clone());
            store::save_session_to(temp_dir.path(), &existing).expect("session should save");
            let mut input = create_test_input(None);
            input.engine = engine;

            temp_env::with_vars([("TMUX_PANE", None::<&str>)], || {
                process_hook_event_without_instruction(
                    HookEvent::Stop,
                    input,
                    temp_dir.path(),
                    &SideEffects::none(),
                )
                .expect("stop hook should succeed");
            });

            let session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load")
                .expect("session should exist");

            assert_eq!(
                (session.agent_status, session.agent_status_clear_pending),
                (Some(expected), true)
            );
        }

        #[rstest]
        #[case::stop(HookEvent::Stop, None, SessionStatus::Ended)]
        #[case::post_tool_use(HookEvent::PostToolUse, None, SessionStatus::Ended)]
        #[case::user_prompt_submit(HookEvent::UserPromptSubmit, None, SessionStatus::Running)]
        #[case::session_resume(HookEvent::SessionStart, Some("resume"), SessionStatus::Stopped)]
        #[case::session_clear(HookEvent::SessionStart, Some("clear"), SessionStatus::Running)]
        #[case::session_compact(HookEvent::SessionStart, Some("compact"), SessionStatus::Ended)]
        #[case::session_fork(HookEvent::SessionStart, Some("fork"), SessionStatus::Running)]
        fn ended_codex_session_reopens_only_after_explicit_activity(
            #[case] event: HookEvent,
            #[case] source: Option<&str>,
            #[case] expected_status: SessionStatus,
        ) {
            let temp_dir = create_temp_sessions_dir();
            let mut existing = create_test_session(None);
            existing.engine = Engine::Codex;
            store::save_session_to(temp_dir.path(), &existing).expect("session should save");
            session_lifecycle::mark_session_ended_after_close_in(
                "test-123",
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("close should end the session");

            let mut input = create_test_input_with_source(None, source);
            input.engine = Engine::Codex;
            temp_env::with_vars([("TMUX_PANE", None::<&str>)], || {
                process_hook_event_without_instruction(
                    event,
                    input,
                    temp_dir.path(),
                    &SideEffects::none(),
                )
                .expect("hook should succeed");
            });

            let session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("session should load")
                .expect("session should exist");
            assert_eq!(session.status, expected_status);
        }

        #[rstest]
        #[case::repeated_stop(HookEvent::Stop, None, None, SessionStatus::Stopped)]
        #[case::idle_prompt(
            HookEvent::Notification,
            Some("idle_prompt"),
            None,
            SessionStatus::Stopped
        )]
        #[case::permission_prompt(
            HookEvent::Notification,
            Some("permission_prompt"),
            None,
            SessionStatus::WaitingInput
        )]
        #[case::session_start_resume(
            HookEvent::SessionStart,
            None,
            Some("resume"),
            SessionStatus::Stopped
        )]
        #[case::pre_compact(HookEvent::PreCompact, None, None, SessionStatus::Stopped)]
        #[case::session_start_compact(
            HookEvent::SessionStart,
            None,
            Some("compact"),
            SessionStatus::Stopped
        )]
        #[case::post_model_switch(HookEvent::PostModelSwitch, None, None, SessionStatus::Stopped)]
        fn activity_clears_agent_status_after_non_activity_event(
            #[case] event: HookEvent,
            #[case] notification_type: Option<&str>,
            #[case] source: Option<&str>,
            #[case] event_status: SessionStatus,
        ) {
            let temp_dir = create_temp_sessions_dir();
            let expected_status = AgentStatus {
                kind: "external_wait".to_string(),
                note: "waiting for CI".to_string(),
                set_at: None,
                wait: None,
            };
            let mut existing = create_test_session(None);
            existing.agent_status = Some(expected_status.clone());
            store::save_session_to(temp_dir.path(), &existing).expect("session should save");

            process_hook_event_impl(
                HookEvent::Stop,
                create_test_input(None),
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("stop hook should succeed");
            let after_stop = load_agent_status_state(temp_dir.path());

            process_hook_event_impl(
                event,
                create_test_input_with_source(notification_type, source),
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("non-activity hook should succeed");
            let after_non_activity = load_agent_status_state(temp_dir.path());

            process_hook_event_impl(
                HookEvent::PostToolUse,
                create_test_input_with_tool("Bash", None),
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("post-tool-use hook should succeed");
            let after_activity = load_agent_status_state(temp_dir.path());

            assert_eq!(
                [after_stop, after_non_activity, after_activity],
                [
                    (Some(expected_status.clone()), true, SessionStatus::Stopped),
                    (Some(expected_status), true, event_status),
                    (None, false, SessionStatus::Running),
                ]
            );
        }

        #[rstest]
        #[case::pre_tool_use(HookEvent::PreToolUse, None)]
        #[case::post_tool_use(HookEvent::PostToolUse, None)]
        #[case::permission_request(HookEvent::PermissionRequest, None)]
        #[case::permission_denied(HookEvent::PermissionDenied, None)]
        #[case::session_start_clear(HookEvent::SessionStart, Some("clear"))]
        fn activity_clears_agent_status_only_after_stop(
            #[case] event: HookEvent,
            #[case] source: Option<&str>,
        ) {
            let temp_dir = create_temp_sessions_dir();
            let expected_status = AgentStatus {
                kind: "external_wait".to_string(),
                note: "waiting for CI".to_string(),
                set_at: None,
                wait: None,
            };
            let mut existing = create_test_session(None);
            existing.agent_status = Some(expected_status.clone());
            store::save_session_to(temp_dir.path(), &existing).expect("session should save");

            let states = [event, HookEvent::Stop, event].map(|event| {
                process_hook_event_impl(
                    event,
                    create_test_input_with_source(None, source),
                    temp_dir.path(),
                    &SideEffects::none(),
                )
                .expect("hook should succeed");
                let (agent_status, clear_pending, _) = load_agent_status_state(temp_dir.path());
                (agent_status, clear_pending)
            });

            assert_eq!(
                states,
                [
                    (Some(expected_status.clone()), false),
                    (Some(expected_status), true),
                    (None, false),
                ]
            );
        }

        #[test]
        fn subagent_activity_does_not_clear_main_thread_agent_status() {
            let temp_dir = create_temp_sessions_dir();
            let expected_status = AgentStatus {
                kind: "external_wait".to_string(),
                note: "waiting for CI".to_string(),
                set_at: None,
                wait: None,
            };
            let mut existing = create_test_session(None);
            existing.agent_status = Some(expected_status.clone());
            store::save_session_to(temp_dir.path(), &existing).expect("session should save");

            process_hook_event_impl(
                HookEvent::Stop,
                create_test_input(None),
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("stop hook should succeed");

            let mut subagent_input = create_test_input_with_tool("Bash", None);
            subagent_input.agent_id = Some("subagent-1".to_string());
            process_hook_event_impl(
                HookEvent::PostToolUse,
                subagent_input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("subagent post-tool-use hook should succeed");
            let after_subagent_activity = load_agent_status_state(temp_dir.path());

            process_hook_event_impl(
                HookEvent::PostToolUse,
                create_test_input_with_tool("Bash", None),
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("main-thread post-tool-use hook should succeed");
            let after_main_thread_activity = load_agent_status_state(temp_dir.path());

            assert_eq!(
                [after_subagent_activity, after_main_thread_activity],
                [
                    (Some(expected_status), true, SessionStatus::Stopped,),
                    (None, false, SessionStatus::Running),
                ]
            );
        }

        #[rstest]
        #[case::claude(Engine::Claude, SessionStatus::Ended)]
        #[case::codex(Engine::Codex, SessionStatus::Stopped)]
        fn session_end_preserves_agent_status_until_activity(
            #[case] engine: Engine,
            #[case] ended_status: SessionStatus,
        ) {
            let temp_dir = create_temp_sessions_dir();
            let expected_status = AgentStatus {
                kind: "external_wait".to_string(),
                note: "waiting for CI".to_string(),
                set_at: None,
                wait: None,
            };
            let mut existing = create_test_session(None);
            existing.agent_status = Some(expected_status.clone());
            existing.engine = engine;
            store::save_session_to(temp_dir.path(), &existing).expect("session should save");

            let mut input = create_test_input(None);
            input.engine = engine;
            process_hook_event_impl(
                HookEvent::Stop,
                input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("stop hook should succeed");
            let after_stop = load_agent_status_state(temp_dir.path());

            let mut input = create_test_input(None);
            input.engine = engine;
            process_hook_event_impl(
                HookEvent::SessionEnd,
                input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("session-end hook should succeed");
            let after_session_end = load_agent_status_state(temp_dir.path());

            let mut input = create_test_input_with_tool("Bash", None);
            input.engine = engine;
            process_hook_event_impl(
                HookEvent::PostToolUse,
                input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("post-tool-use hook should succeed");
            let after_activity = load_agent_status_state(temp_dir.path());

            assert_eq!(
                [after_stop, after_session_end, after_activity],
                [
                    (Some(expected_status.clone()), true, SessionStatus::Stopped),
                    (Some(expected_status), true, ended_status),
                    (None, false, SessionStatus::Running),
                ]
            );
        }

        #[rstest]
        #[case::provided(Some("sample-skill"), Some("sample-skill"))]
        #[case::omitted(None, None)]
        fn user_prompt_submit_uses_initial_work_type_from_env(
            #[case] env_work_type: Option<&str>,
            #[case] expected_work_type: Option<&str>,
        ) {
            let temp_dir = create_temp_sessions_dir();

            temp_env::with_vars([(EnvVars::session_work_type_name(), env_work_type)], || {
                process_hook_event_impl(
                    HookEvent::UserPromptSubmit,
                    create_test_input(None),
                    temp_dir.path(),
                    &SideEffects::none(),
                )
                .expect("user-prompt-submit should succeed");
            });

            let session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("load should succeed")
                .expect("session should exist");
            let mut actual = serde_json::to_value(session).expect("session should serialize");
            actual["created_at"] = serde_json::json!("<timestamp>");
            actual["updated_at"] = serde_json::json!("<timestamp>");
            actual["last_prompted_at"] = serde_json::json!("<timestamp>");
            let mut expected = serde_json::json!({
                "session_id": "test-123",
                "work_type": expected_work_type,
                "cwd": "/tmp/test",
                "transcript_path": null,
                "tty": null,
                "tmux_info": null,
                "status": "running",
                "created_at": "<timestamp>",
                "updated_at": "<timestamp>",
                "last_prompted_at": "<timestamp>",
                "last_message": null,
                "current_tool": null,
                "label": null,
                "ancestor_session_ids": [],
                "pending_bg_task_ids": [],
                "pending_agent_task_ids": [],
                "pending_permission_agent_ids": [],
                "read_at": null,
                "sweep_signaled": false,
                "engine": "claude"
            });
            if expected_work_type.is_some() {
                expected["work_type_pinned"] = serde_json::json!(true);
            }
            assert_eq!(actual, expected);
        }

        #[rstest]
        #[case::restores_previous_role(None, "sample-role", true)]
        #[case::preserves_explicit_role(Some("requested-role"), "requested-role", true)]
        fn resumed_temporary_session_restores_or_preserves_work_type(
            #[case] requested_work_type: Option<&str>,
            #[case] expected_work_type: &str,
            #[case] expected_pinned: bool,
        ) {
            let sessions_dir = create_temp_sessions_dir();
            let transcript_path = PathBuf::from("/fixture/transcripts/session.jsonl");
            let mut previous = create_test_session(None);
            previous.session_id = "previous-session".to_owned();
            previous.status = SessionStatus::Ended;
            previous.transcript_path = Some(transcript_path.clone());
            previous.work_type = Some("sample-role".to_owned());
            previous.work_type_pinned = true;
            store::save_session_to(sessions_dir.path(), &previous)
                .expect("previous session should save");

            let mut input = create_test_input_with_source(None, Some("resume"));
            input.session_id = "resumed-session".to_owned();
            input.transcript_path = Some(transcript_path);
            temp_env::with_vars(
                [(EnvVars::session_work_type_name(), requested_work_type)],
                || {
                    process_hook_event_impl(
                        HookEvent::SessionStart,
                        input,
                        sessions_dir.path(),
                        &SideEffects::none(),
                    )
                },
            )
            .expect("resume hook should succeed");

            let resumed = store::load_session_from(sessions_dir.path(), "resumed-session")
                .expect("resumed session should load")
                .expect("resumed session should exist");

            assert_eq!(
                (resumed.work_type, resumed.work_type_pinned),
                (Some(expected_work_type.to_owned()), expected_pinned),
            );
        }

        #[test]
        fn session_start_clear_does_not_pin_initial_work_type() {
            let temp_dir = create_temp_sessions_dir();

            temp_env::with_vars(
                [(EnvVars::session_work_type_name(), Some("sample-skill"))],
                || {
                    process_hook_event_impl(
                        HookEvent::SessionStart,
                        create_test_input_with_source(None, Some("clear")),
                        temp_dir.path(),
                        &SideEffects::none(),
                    )
                    .expect("session-start clear should succeed");
                },
            );

            let session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("load should succeed")
                .expect("session should exist");
            let mut actual = serde_json::to_value(session).expect("session should serialize");
            actual["created_at"] = serde_json::json!("<timestamp>");
            actual["updated_at"] = serde_json::json!("<timestamp>");
            assert_eq!(
                actual,
                serde_json::json!({
                    "session_id": "test-123",
                    "work_type": "sample-skill",
                    "cwd": "/tmp/test",
                    "transcript_path": null,
                    "tty": null,
                    "tmux_info": null,
                    "status": "running",
                    "created_at": "<timestamp>",
                    "updated_at": "<timestamp>",
                    "last_message": null,
                    "current_tool": null,
                    "label": null,
                    "ancestor_session_ids": [],
                    "pending_bg_task_ids": [],
                    "pending_agent_task_ids": [],
                    "pending_permission_agent_ids": [],
                    "read_at": null,
                    "sweep_signaled": false,
                    "engine": "claude"
                }),
            );
        }

        #[test]
        fn detects_previous_session_in_the_same_pane() {
            let temp_dir = create_temp_sessions_dir();
            let mut previous = create_test_session(Some(TmuxInfo {
                session_name: "main".to_string(),
                window_name: "example".to_string(),
                window_index: 0,
                pane_id: "%1".to_string(),
                socket_path: None,
            }));
            previous.session_id = "previous-session".to_string();
            store::save_session_to(temp_dir.path(), &previous).expect("session should save");

            let actual = [
                pane_binding::has_other_session_on_pane(temp_dir.path(), "new-session", "%1"),
                pane_binding::has_other_session_on_pane(temp_dir.path(), "previous-session", "%1"),
                pane_binding::has_other_session_on_pane(temp_dir.path(), "new-session", "%2"),
            ];

            assert_eq!(actual, [true, false, false]);
        }

        #[test]
        fn archived_session_does_not_block_reused_pane() {
            let temp_dir = create_temp_sessions_dir();
            let mut archived = create_test_session(Some(TmuxInfo {
                session_name: "main".to_string(),
                window_name: "example".to_string(),
                window_index: 0,
                pane_id: "%1".to_string(),
                socket_path: None,
            }));
            archived.session_id = "archived-session".to_string();
            archived.archived_at = Some(Utc::now());
            store::save_session_to(temp_dir.path(), &archived).expect("session should save");

            let actual = [pane_binding::has_other_session_on_pane(
                temp_dir.path(),
                "new-session",
                "%1",
            )];
            assert_eq!(actual, [false]);
        }

        #[test]
        fn new_session_full_flow_startup_then_user_prompt() {
            let temp_dir = create_temp_sessions_dir();

            // Simulate `claude` (without -c): SessionStart(startup) is skipped,
            // then UserPromptSubmit creates the session.
            // This also exercises the code path where UserPromptSubmit sets the
            // pane option (when running inside tmux).
            let startup_input = create_test_input_with_source(None, Some("startup"));
            let startup_result = process_hook_event_impl(
                HookEvent::SessionStart,
                startup_input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("startup should succeed");
            assert_eq!(startup_result, ProcessResult::Skipped);

            // No session record should exist after startup skip
            let session =
                store::load_session_from(temp_dir.path(), "test-123").expect("load should succeed");
            assert!(
                session.is_none(),
                "session should not exist after skipped startup"
            );

            // UserPromptSubmit creates the session
            let prompt_input = create_test_input(None);
            let prompt_result = process_hook_event_impl(
                HookEvent::UserPromptSubmit,
                prompt_input,
                temp_dir.path(),
                &SideEffects::none(),
            )
            .expect("user-prompt-submit should succeed");
            assert_eq!(prompt_result, ProcessResult::SessionSaved);

            // Session should now exist
            let session = store::load_session_from(temp_dir.path(), "test-123")
                .expect("load should succeed")
                .expect("session should exist after user-prompt-submit");
            assert_eq!(session.session_id, "test-123");
            assert_eq!(session.status, SessionStatus::Running);
        }
    }

    mod log_level_tests {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::debug(Some("debug"), LogLevel::Debug)]
        #[case::error(Some("error"), LogLevel::Error)]
        #[case::off(Some("off"), LogLevel::Off)]
        #[case::unknown(Some("unknown"), LogLevel::Error)]
        #[case::empty(Some(""), LogLevel::Error)]
        #[case::not_set(None, LogLevel::Error)]
        fn log_level_from_str(#[case] value: Option<&str>, #[case] expected: LogLevel) {
            assert_eq!(LogLevel::from_str(value), expected);
        }

        #[rstest]
        #[case::debug(LogLevel::Debug, true)]
        #[case::error(LogLevel::Error, true)]
        #[case::off(LogLevel::Off, false)]
        fn should_log_errors(#[case] level: LogLevel, #[case] expected: bool) {
            assert_eq!(level.should_log_errors(), expected);
        }
    }

    mod transcript_retry_tests {
        use super::*;
        use std::cell::Cell;
        use std::time::Duration;

        /// Zero delay for fast tests
        const TEST_DELAY: Duration = Duration::from_millis(0);

        #[test]
        fn returns_immediately_when_no_previous_message() {
            let call_count = Cell::new(0u32);
            let result = get_last_message_with_retry_impl(None, TEST_DELAY, 5, || {
                call_count.set(call_count.get() + 1);
                Some("new message".to_string())
            });

            assert_eq!(result, Some("new message".to_string()));
            assert_eq!(call_count.get(), 1, "should read transcript exactly once");
        }

        #[test]
        fn returns_immediately_when_message_changed() {
            let call_count = Cell::new(0u32);
            let result =
                get_last_message_with_retry_impl(Some("old message"), TEST_DELAY, 5, || {
                    call_count.set(call_count.get() + 1);
                    Some("new message".to_string())
                });

            assert_eq!(result, Some("new message".to_string()));
            assert_eq!(call_count.get(), 1, "should read transcript exactly once");
        }

        #[test]
        fn retries_when_message_unchanged_then_succeeds() {
            let call_count = Cell::new(0u32);
            let result =
                get_last_message_with_retry_impl(Some("old message"), TEST_DELAY, 5, || {
                    call_count.set(call_count.get() + 1);
                    if call_count.get() <= 2 {
                        // First read + first retry: transcript not yet updated
                        Some("old message".to_string())
                    } else {
                        // Second retry: transcript updated
                        Some("new message".to_string())
                    }
                });

            assert_eq!(result, Some("new message".to_string()));
            // 1 initial read + 2 retries (first retry returns old, second returns new)
            assert_eq!(call_count.get(), 3);
        }

        #[test]
        fn returns_old_message_after_max_retries() {
            let call_count = Cell::new(0u32);
            let result =
                get_last_message_with_retry_impl(Some("same message"), TEST_DELAY, 3, || {
                    call_count.set(call_count.get() + 1);
                    Some("same message".to_string())
                });

            assert_eq!(result, Some("same message".to_string()));
            // 1 initial read + 3 retries
            assert_eq!(call_count.get(), 4);
        }

        #[test]
        fn returns_none_when_transcript_empty_and_no_previous() {
            let result = get_last_message_with_retry_impl(None, TEST_DELAY, 5, || None);

            assert!(result.is_none());
        }

        #[test]
        fn returns_none_immediately_when_transcript_becomes_empty() {
            // Previous message existed but transcript now returns None (different from previous)
            let call_count = Cell::new(0u32);
            let result =
                get_last_message_with_retry_impl(Some("old message"), TEST_DELAY, 5, || {
                    call_count.set(call_count.get() + 1);
                    None
                });

            assert!(result.is_none());
            assert_eq!(call_count.get(), 1, "should not retry when result differs");
        }

        #[test]
        fn zero_max_retries_reads_once() {
            let call_count = Cell::new(0u32);
            let result =
                get_last_message_with_retry_impl(Some("old message"), TEST_DELAY, 0, || {
                    call_count.set(call_count.get() + 1);
                    Some("old message".to_string())
                });

            assert_eq!(result, Some("old message".to_string()));
            assert_eq!(
                call_count.get(),
                1,
                "should read exactly once with 0 retries"
            );
        }
    }
}
