//! `a agent internal auto-compact schedule` — the detached worker spawned by the Stop
//! hook.
//!
//! Lifecycle:
//! 1. Stop hook fires `spawn_in_background(session_id)`, which forks a fresh
//!    `a agent internal auto-compact schedule --session <id>` process and returns
//!    immediately so the hook stays well under its budget.
//! 2. Schedule reads `@armyknife-auto-compact-timer-pid` from the session's
//!    tmux pane. If a previous schedule worker is still sleeping for this
//!    pane, it is SIGTERM'd — only the most recent Stop hook should fire a
//!    compaction, otherwise an early one would race ahead with stale state.
//! 3. Schedule writes its own pid into the same option so the next Stop hook
//!    can find and cancel it.
//! 4. Schedule sleeps for `idle_timeout` (cache-friendly default of 4m30s).
//! 5. It captures the current Claude Code TUI input-box text, sleeps for
//!    `idle_timeout`, then re-reads the session, the input box, and the
//!    branch merge state, and asks `decision::decide_compact` what to do.
//!    Input box text differing between arm and wake means the user typed
//!    a follow-up while we were asleep, so we abort. Only `Compact`
//!    triggers side effects; every other variant is logged and the worker
//!    exits cleanly.
//! 6. SIGTERM the live `claude` process (so the next `claude -r` doesn't
//!    collide with a running interactive session) and exec
//!    `claude -r <id> -p "/compact"` to perform the compaction in print
//!    mode. `ARMYKNIFE_SKIP_HOOKS=1` is set on the child so its own Stop hook
//!    doesn't recursively schedule another compaction.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::Utc;
use clap::Args;
use tracing::Instrument;

use super::super::compact_transcript_slim::spawn_compact_resume_with;
use super::decision::{CompactDecision, CompactInputs, decide_compact};
use crate::commands::agent::auto_pause;
use crate::commands::agent::claude_sessions;
use crate::commands::agent::pane;
use crate::commands::agent::session_status;
use crate::commands::agent::signal::{LibcSignalSender, SignalSender};
use crate::commands::agent::store;
#[cfg(test)]
use crate::commands::agent::types::Engine;
use crate::commands::agent::types::{Session, SessionStatus};
use crate::infra::git::{MergeStatus, get_merge_status_for_repo, open_repo_at};
use crate::infra::process::{self, ProcessSnapshot};
use crate::infra::tmux;
use crate::shared::config;
use crate::shared::log::short_run_id;

/// Pane option name where the currently-sleeping schedule worker records its
/// pid so that the next Stop hook can cancel it.
const TIMER_PID_OPTION: &str = "@armyknife-auto-compact-timer-pid";

/// Bound for the descendant walk that resolves the pid of the live `claude`
/// process from a pane_pid. Same value sweep uses; a shell hosting claude has
/// at most a handful of children.
const MAX_DESCENDANT_NODES: usize = 64;

#[derive(Args, Clone, PartialEq, Eq)]
pub struct ScheduleArgs {
    /// Claude Code session_id to compact when the timer fires.
    #[arg(long)]
    pub session: String,
}

/// Spawns a detached `a agent internal auto-compact schedule --session <id>`
/// so the Stop hook can return immediately. Errors are swallowed (logged to
/// stderr) — failing the hook for an opportunistic optimization is the
/// wrong trade.
#[cfg(not(test))]
pub fn spawn_in_background(session_id: &str) {
    process::spawn_self_detached(
        "agent.auto_compact.spawn",
        "agent.auto_compact.spawn_failed",
        session_id,
        &[
            "agent",
            "internal",
            "auto-compact",
            "schedule",
            "--session",
            session_id,
        ],
    );
}

pub async fn run(args: &ScheduleArgs) -> Result<()> {
    let run_id = short_run_id();
    let span = tracing::info_span!("agent.auto_compact.schedule", run_id = %run_id, session = %args.session);
    run_inner(args).instrument(span).await
}

async fn run_inner(args: &ScheduleArgs) -> Result<()> {
    tracing::info!(
        event = "agent.auto_compact.schedule.start",
        session = %args.session,
    );
    let cfg = config::load_config_or_default();
    if !cfg.agent.auto_compact.enabled {
        // Hook may still spawn us if config was edited mid-flight; bail out
        // so we don't waste a sleep.
        tracing::info!(
            event = "agent.auto_compact.schedule.exit",
            session = %args.session,
            reason = "disabled",
        );
        return Ok(());
    }

    let idle_timeout = auto_pause::parse_duration(&cfg.agent.auto_compact.idle_timeout)
        .with_context(|| {
            format!(
                "invalid agent.auto_compact.idle_timeout `{}`",
                cfg.agent.auto_compact.idle_timeout
            )
        })?;

    let session = match session_status::load_session_with_bg_run_status(&args.session)? {
        Some(s) => s,
        None => {
            tracing::info!(
                event = "agent.auto_compact.schedule.exit",
                session = %args.session,
                reason = "session_missing_at_arm",
            );
            return Ok(());
        }
    };

    // Cancel any previously-armed worker for this pane, then advertise
    // ourselves so the next Stop hook can cancel us in turn. Both ops are
    // best-effort — losing a race here just means an extra worker exits.
    let pane_id = session.tmux_info.as_ref().map(|t| t.pane_id.clone());
    if let Some(ref pane_id) = pane_id {
        cancel_previous_timer(pane_id, &LibcSignalSender);
        let pid = std::process::id().to_string();
        let _ = tmux::set_pane_option(pane_id, TIMER_PID_OPTION, &pid);
    }

    // Snapshot the input box before sleeping. TUI layout redraws do not
    // change its text, so a later difference indicates a user edit.
    let arm_input = pane_id
        .as_deref()
        .and_then(pane::input::get_pane_input_text);

    // Anchor the elapsed-time gate to wall-clock time captured here, not to
    // session.updated_at. Hook events unrelated to user activity (notably
    // Notification(idle_prompt), which Claude Code fires internally when the
    // user idles) bump updated_at during the sleep, and using that as the
    // basis would prevent the timer from ever firing on idle sessions.
    let armed_at = Utc::now();
    let armed_prompt_id = session.prompt_id.clone();

    tracing::info!(
        event = "agent.auto_compact.schedule.armed",
        session = %session.session_id,
        pane_id = pane_id.as_deref().unwrap_or(""),
        idle_timeout_secs = idle_timeout.as_secs(),
        status = ?session.status,
        arm_input_present = arm_input.is_some(),
        armed_at = %armed_at,
    );

    tokio::time::sleep(idle_timeout).await;

    // Re-check the pane option: a later Stop hook may have replaced our pid
    // with the next worker's. SIGTERM from `cancel_previous_timer` is
    // asynchronous, so without this barrier our wake-up can race past the
    // signal and double-fire `/compact` together with the new worker.
    if let Some(ref pane_id) = pane_id
        && !is_current_timer(pane_id)
    {
        tracing::info!(
            event = "agent.auto_compact.schedule.exit",
            session = %args.session,
            reason = "preempted",
        );
        return Ok(());
    }

    // Reload the session: it may have moved out of Stopped (user resumed,
    // sweep paused it, …) while we slept.
    let session = match session_status::load_session_with_bg_run_status(&args.session)? {
        Some(s) => s,
        None => {
            tracing::info!(
                event = "agent.auto_compact.schedule.exit",
                session = %args.session,
                reason = "session_missing_at_wake",
            );
            return Ok(());
        }
    };

    let wake_input = wake_input_for(&session);
    let branch_merged = branch_merged_for(&session).await;
    let context_tokens =
        claude_sessions::get_last_context_tokens(&session.cwd, &session.session_id);

    tracing::info!(
        event = "agent.auto_compact.schedule.inputs",
        session = %session.session_id,
        status = ?session.status,
        wake_input_present = wake_input.is_some(),
        branch_merged = ?branch_merged,
        context_tokens = ?context_tokens,
        min_context_tokens = cfg.agent.auto_compact.min_context_tokens,
    );

    let decision = decide_compact(CompactInputs {
        session: &session,
        now: Utc::now(),
        armed_at,
        armed_prompt_id,
        idle_timeout,
        arm_input,
        wake_input,
        branch_merged,
        context_tokens,
        min_context_tokens: cfg.agent.auto_compact.min_context_tokens,
    });

    tracing::info!(
        event = "agent.auto_compact.schedule.decision",
        session = %session.session_id,
        decision = ?decision,
    );

    if decision == CompactDecision::Compact {
        execute_compaction(&session, &LibcSignalSender).await?;
    }
    Ok(())
}

/// Reads the prior worker's pid from the pane option and SIGTERMs it.
///
/// Tests inject a `SignalSender`; production uses `LibcSignalSender`. The
/// pane option is cleared as a side effect of the next `set_pane_option`
/// call, so we don't bother unsetting it here.
fn cancel_previous_timer<S: SignalSender>(pane_id: &str, sender: &S) {
    let Some(prev) = tmux::get_pane_option(pane_id, TIMER_PID_OPTION) else {
        return;
    };
    let Some(target) = parse_cancellable_pid(&prev, std::process::id()) else {
        return;
    };
    if !is_armyknife_process(target) {
        // Pid was recycled by the OS into an unrelated process after the
        // earlier worker died without clearing the pane option. Skipping
        // is the safe move: SIGTERMing a stranger because we recognized a
        // pid number is much worse than missing a cancellation.
        return;
    }
    match sender.send(target, libc::SIGTERM) {
        Ok(()) => {
            tracing::info!(
                event = "agent.auto_compact.schedule.cancelled_prev",
                target_pid = target
            );
        }
        Err(e) if e.raw_os_error() == Some(libc::ESRCH) => {
            // Prior worker was already gone — likely self-exited. Recording
            // this as a separate flag rather than a `cancel_prev_failed`
            // because nothing actually failed; we just had no one to signal.
            tracing::info!(
                event = "agent.auto_compact.schedule.cancelled_prev",
                target_pid = target,
                already_gone = true,
            );
        }
        Err(e) => {
            tracing::warn!(
                event = "agent.auto_compact.schedule.cancel_prev_failed",
                target_pid = target,
                error = %e,
            );
        }
    }
}

/// Returns the pid that should be SIGTERM'd when cancelling the prior timer,
/// or `None` if the recorded value is unparseable or refers to our own
/// process.
///
/// "Refers to our own process" matters because a previous run that crashed
/// mid-sleep without clearing the pane option could leave its pid behind; if
/// the OS has since recycled that pid into our own, sending SIGTERM would
/// kill us.
fn parse_cancellable_pid(recorded: &str, self_pid: u32) -> Option<u32> {
    let pid: u32 = recorded.trim().parse().ok()?;
    (pid != self_pid).then_some(pid)
}

/// Returns true if `pid` currently belongs to an armyknife binary
/// (`a`). Used as a PID-recycle guard before SIGTERMing a value we read out
/// of a pane option.
fn is_armyknife_process(pid: u32) -> bool {
    let Some(snapshot) = ProcessSnapshot::capture() else {
        // Capture failed — falling back to "trust the pid" would re-open
        // the recycle hole we're trying to close, so refuse.
        return false;
    };
    snapshot.comm_basename(pid) == Some("a")
}

/// Returns true if the pane option still records our pid as the active
/// timer. Used after `tokio::time::sleep` so a worker whose cancellation
/// SIGTERM was queued but not yet delivered exits instead of double-firing
/// `/compact` alongside the worker that replaced it.
fn is_current_timer(pane_id: &str) -> bool {
    let Some(recorded) = tmux::get_pane_option(pane_id, TIMER_PID_OPTION) else {
        // Option missing means either tmux is unavailable or the worker
        // was launched without one. Both cases predate any "we got
        // replaced" signal, so behave as if we're still current.
        return true;
    };
    recorded.trim().parse::<u32>().ok() == Some(std::process::id())
}

/// Reads the current input-box text for the session's pane. Returns
/// `None` when the session has no tmux info, the pane is in a non-input
/// mode (permission prompt, mode picker), or capture-pane fails.
fn wake_input_for(session: &Session) -> Option<String> {
    let pane_id = &session.tmux_info.as_ref()?.pane_id;
    pane::input::get_pane_input_text(pane_id)
}

/// Returns Some(true) if the session's branch has a merged PR, Some(false)
/// for any other determinable state (open / closed / no PR), or None when we
/// could not determine it (cwd is not a git repo, GitHub call failed).
async fn branch_merged_for(session: &Session) -> Option<bool> {
    let repo = open_repo_at(&session.cwd).ok()?;
    let branch = repo.current_branch().ok()?;
    // Detached HEAD: `current_branch` reports "HEAD" — there is no branch to
    // associate with a PR, so treat as "not merged" and let auto-compact run.
    if branch == "HEAD" {
        return Some(false);
    }
    let status = get_merge_status_for_repo(&repo, &branch).await;
    Some(matches!(status, MergeStatus::Merged { .. }))
}

/// SIGTERMs the live `claude` process (so we don't collide with the
/// foreground session) and runs `claude -r <id> -p "/compact"` so the
/// compaction itself reuses the still-warm prompt cache.
async fn execute_compaction<S: SignalSender>(session: &Session, sender: &S) -> Result<()> {
    if let Some(pid) = resolve_claude_pid(session)? {
        if let Err(e) = sender.send(pid, libc::SIGTERM)
            && e.raw_os_error() != Some(libc::ESRCH)
        {
            tracing::warn!(
                event = "agent.auto_compact.schedule.sigterm_failed",
                session = %session.session_id,
                target_pid = pid,
                error = %e,
            );
        }
        // SIGTERM is asynchronous; give claude a beat to finish flushing
        // pending writes before we re-launch it on the same session_id.
        // Use tokio's sleep so we don't block the executor thread.
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    spawn_compact_resume(session)?;
    mark_paused(session)?;
    tracing::info!(
        event = "agent.auto_compact.schedule.compact_executed",
        session = %session.session_id,
    );
    Ok(())
}

fn resolve_claude_pid(session: &Session) -> Result<Option<u32>> {
    resolve_claude_pid_with(session, tmux::get_pane_pid_for_socket)
}

fn resolve_claude_pid_with(
    session: &Session,
    get_pane_pid: impl FnOnce(Option<&str>, &str) -> tmux::Result<Option<u32>>,
) -> Result<Option<u32>> {
    let Some(tmux_info) = session.tmux_info.as_ref() else {
        return Ok(None);
    };
    let Some(pane_pid) = get_pane_pid(tmux_info.socket_path.as_deref(), &tmux_info.pane_id)? else {
        return Ok(None);
    };
    let Some(snapshot) = ProcessSnapshot::capture() else {
        return Ok(None);
    };
    Ok(snapshot.find_self_or_descendant_by_command(pane_pid, "claude", MAX_DESCENDANT_NODES))
}

fn spawn_compact_resume(session: &Session) -> Result<()> {
    // ARMYKNIFE_SKIP_HOOKS=1 makes the child's own Stop hook bail out at the
    // top of `agent hook run`, so the compaction itself doesn't recursively
    // schedule another auto-compact. A separate marker lets compact
    // SessionStart schedule transcript slimming without enabling other hooks.
    let result = spawn_compact_resume_with(
        &session.session_id,
        &session.cwd,
        |program, args, cwd, env| process::spawn_detached(program, args, cwd, env),
    );
    if let Err(e) = result {
        tracing::warn!(
            event = "agent.auto_compact.schedule.compact_spawn_failed",
            session = %session.session_id,
            error = %e,
        );
        return Err(e).context("spawn claude -r");
    }
    Ok(())
}

fn mark_paused(session: &Session) -> Result<()> {
    let dir = store::sessions_dir()?;
    mark_paused_in(&dir, session)
}

fn mark_paused_in(sessions_dir: &Path, session: &Session) -> Result<()> {
    let Some(mut stored) = store::load_session_from(sessions_dir, &session.session_id)? else {
        return Ok(());
    };
    stored.status = SessionStatus::Paused;
    if let Some(persistent_skill) = stored.persistent_skill.as_mut() {
        persistent_skill.version_in_context = None;
        persistent_skill.context_skill_name = None;
        persistent_skill.delivery = None;
    }
    stored.updated_at = Utc::now();
    store::save_session_to(sessions_dir, &stored)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::{
        PersistentSkillDelivery, PersistentSkillState, SessionStatus,
    };
    use chrono::Utc;
    use rstest::rstest;
    use std::path::PathBuf;
    use tempfile::TempDir;

    #[rstest]
    #[case::valid_pid("4242", 1, Some(4242))]
    #[case::trims_whitespace("  4242\n", 1, Some(4242))]
    #[case::self_pid_returns_none("4242", 4242, None)]
    #[case::not_a_number("abc", 1, None)]
    #[case::empty_string("", 1, None)]
    fn parse_cancellable_pid_cases(
        #[case] recorded: &str,
        #[case] self_pid: u32,
        #[case] expected: Option<u32>,
    ) {
        assert_eq!(parse_cancellable_pid(recorded, self_pid), expected);
    }

    fn make_session(id: &str, status: SessionStatus) -> Session {
        let now = Utc::now();
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: id.to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/tmp"),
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
            pending_bg_task_ids: std::collections::BTreeSet::new(),
            pending_agent_task_ids: std::collections::BTreeSet::new(),
            pending_permission_agent_ids: std::collections::BTreeSet::new(),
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

    #[test]
    fn mark_paused_flips_status() {
        let dir = TempDir::new().expect("temp dir");
        let mut session = make_session("sess", SessionStatus::Stopped);
        session.persistent_skill = Some(PersistentSkillState {
            skill_name: "sample-role".to_owned(),
            skill_path: Some(PathBuf::from("/fixture/skills/sample-role/SKILL.md")),
            version_in_context: Some("fixture-version".to_owned()),
            context_skill_name: Some("sample-role".to_owned()),
            injected_at: None,
            delivery: Some(PersistentSkillDelivery {
                version: "fixture-version".to_owned(),
                budget: 9_000,
                next_part: 1,
                parts: 2,
            }),
            last_error: Some("fixture error".to_owned()),
        });
        store::save_session_to(dir.path(), &session).expect("save");

        mark_paused_in(dir.path(), &session).expect("mark paused");

        let reloaded = store::load_session_from(dir.path(), "sess")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            (reloaded.status, reloaded.persistent_skill),
            (
                SessionStatus::Paused,
                Some(PersistentSkillState {
                    skill_name: "sample-role".to_owned(),
                    skill_path: Some(PathBuf::from("/fixture/skills/sample-role/SKILL.md")),
                    version_in_context: None,
                    context_skill_name: None,
                    injected_at: None,
                    delivery: None,
                    last_error: Some("fixture error".to_owned()),
                }),
            ),
        );
    }

    #[test]
    fn mark_paused_is_noop_for_missing_session() {
        // A schedule worker may wake up after the session record has been
        // garbage-collected (very long sleep, manual cleanup). The mark step
        // must not error in that case.
        let dir = TempDir::new().expect("temp dir");
        let session = make_session("ghost", SessionStatus::Stopped);
        mark_paused_in(dir.path(), &session).expect("noop");
        // No file should be created.
        assert!(
            store::load_session_from(dir.path(), "ghost")
                .expect("load")
                .is_none()
        );
    }

    #[test]
    fn resolve_claude_pid_propagates_tmux_server_errors() {
        let mut session = make_session("sess", SessionStatus::Stopped);
        session.tmux_info = Some(crate::commands::agent::types::TmuxInfo {
            session_name: "main".to_string(),
            window_name: "editor".to_string(),
            window_index: 0,
            pane_id: "%0".to_string(),
            socket_path: Some("/tmp/armyknife-test/server.sock".to_string()),
        });

        let result = resolve_claude_pid_with(&session, |socket_path, pane_id| {
            assert_eq!(
                (socket_path, pane_id),
                (Some("/tmp/armyknife-test/server.sock"), "%0")
            );
            Err(crate::infra::tmux::TmuxError::Internal(
                "tmux query failed".to_string(),
            ))
        });

        assert_eq!(
            result.map_err(|error| error.to_string()),
            Err("tmux query failed".to_string())
        );
    }
}
