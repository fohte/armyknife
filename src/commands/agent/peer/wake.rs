//! `a agent peer wake` -- resume a paused Claude Code session from another
//! session's Bash tool, so its `SendMessage` name becomes resolvable.
//!
//! `a agent peer` can point at a session that `a agent sweep` has since paused:
//! its process has exited, so it has no entry in Claude Code's own session
//! registry (see `claude_registry`) and therefore no `SendMessage` name. `a
//! cc watch`'s TUI already knows how to respawn such a session's pane (see
//! `resume::respawn_paused_session`); this command drives the same respawn
//! from a non-interactive caller and waits for the new process to register
//! itself, so the caller gets back a name it can hand straight to
//! `SendMessage`. Unlike the TUI, it does not focus the pane (a resume
//! triggered from another session must not steal the user's tmux focus),
//! and it respawns the pane only when the pane's last-known session ID
//! matches the requested one -- `a agent resume` (which the respawned pane
//! runs) resumes whatever session is recorded on the pane, not necessarily
//! the one this command was asked to wake. Any other pane is left alone and
//! the session resumes in a new window.
//!
//! A Codex session has no `SendMessage` name to wait for, so waking one only
//! respawns the pane and returns no name. `peer::notify` then attempts
//! app-server delivery and returns any delivery failure to its caller.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use clap::Args;

use crate::commands::agent::claude_registry;
use crate::commands::agent::error::CcError;
use crate::commands::agent::pane::process::pane_tree_has_agent_process;
use crate::commands::agent::resume::{RespawnError, respawn_paused_session};
use crate::commands::agent::resurrect::resume_command_for_session;
use crate::commands::agent::store;
use crate::commands::agent::types::{
    Engine, Session, SessionStatus, TMUX_SESSION_OPTION, resolve_session_option,
};
use crate::infra::tmux::{self, layout::ResumeLayoutSpec};
use crate::shared::config::load_config_or_default;

/// How often to poll Claude Code's session registry for the resumed
/// process's name after respawning the pane.
const NAME_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// How long to wait for the resumed process to register its name before
/// giving up.
const NAME_POLL_TIMEOUT: Duration = Duration::from_secs(20);

/// Pane option holding the unix time (seconds) a wake last respawned the
/// pane. The pane keeps reading as an idle shell until the agent's process
/// takes it over (it first runs an interactive login shell, rc files and
/// all, before `a agent resume` execs the agent), so `respawn_paused_session`'s
/// idle check alone cannot tell a pane that was just respawned from one
/// that never was.
const RESPAWNED_AT_OPTION: &str = "@armyknife-wake-respawned-at";

/// How long after a respawn the pane is presumed to still be starting the
/// agent. Matches [`NAME_POLL_TIMEOUT`]: past that, a wake that respawned
/// the pane has given up on it.
const STARTUP_GRACE: Duration = NAME_POLL_TIMEOUT;

#[derive(Args, Clone, PartialEq, Eq)]
pub struct WakeArgs {
    /// Session ID to wake -- the `session_id` from `a agent peer`
    pub session_id: String,
}

/// Runs the wake command: prints the resolved `SendMessage` name to stdout
/// (nothing for a Codex session, which has none).
pub fn run(args: &WakeArgs) -> Result<()> {
    if let Some(name) = wake(&args.session_id)? {
        println!("{name}");
    }
    Ok(())
}

/// Resumes `session_id` if paused and returns its resolved `SendMessage`
/// name, or `None` for a Codex session. `pub(super)` so `peer::notify` can
/// drive the same resume flow before delivering a message to a paused
/// session.
pub(super) fn wake(session_id: &str) -> Result<Option<String>> {
    wake_with(&System, session_id)
}

/// The one place the engines differ in how a session is woken. [`wake_with`]
/// is the shared flow (load -> pane check -> lock -> respawn); each hook
/// below is where that flow asks "what does this engine do here?".
trait EnginePolicy {
    /// Result for a session that is not `Paused`, so there is nothing to
    /// respawn.
    fn not_paused(&self, host: &dyn Host, session: &Session) -> Result<Option<String>>;

    /// Checked under the lock, before respawning: the name of a session that
    /// is already awake, if the engine has a way to tell.
    fn already_awake(&self, host: &dyn Host, session_id: &str) -> Option<String>;

    /// Whether this pane command identifies an already-running session.
    fn is_awake_pane_command(
        &self,
        host: &dyn Host,
        session: &Session,
        command: &str,
    ) -> Result<bool>;

    /// After the respawn, outside the lock: what to wait for, and what to
    /// hand back to the caller.
    fn await_awake(&self, host: &dyn Host, session_id: &str) -> Result<Option<String>>;
}

fn policy_for(engine: Engine) -> &'static dyn EnginePolicy {
    match engine {
        Engine::Claude => &ClaudePolicy,
        Engine::Codex => &CodexPolicy,
    }
}

struct ClaudePolicy;

impl EnginePolicy for ClaudePolicy {
    fn not_paused(&self, host: &dyn Host, session: &Session) -> Result<Option<String>> {
        host.registered_name(&session.session_id)
            .map(Some)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "No SendMessage name available for session {} (status: {})",
                    session.session_id,
                    session.status.display_name()
                )
            })
    }

    fn already_awake(&self, host: &dyn Host, session_id: &str) -> Option<String> {
        host.registered_name(session_id)
    }

    fn is_awake_pane_command(
        &self,
        _host: &dyn Host,
        _session: &Session,
        command: &str,
    ) -> Result<bool> {
        Ok(command == Engine::Claude.process_name())
    }

    /// An unrelated process that happens to be named `claude` in the pane
    /// (see `respawn_unless_awake`) makes this time out rather than
    /// silently succeed.
    fn await_awake(&self, host: &dyn Host, session_id: &str) -> Result<Option<String>> {
        wait_for_name(host, session_id).map(Some)
    }
}

struct CodexPolicy;

impl EnginePolicy for CodexPolicy {
    /// No registry to check liveness against, so only the status armyknife
    /// itself tracks can be refused.
    fn not_paused(&self, _host: &dyn Host, session: &Session) -> Result<Option<String>> {
        if session.status == SessionStatus::Ended {
            bail!("Session {} has ended; not waking it", session.session_id)
        }
        Ok(None)
    }

    /// No registry to consult, so there is no name to find. A duplicate wake
    /// is only caught by the pane-level checks in `respawn_unless_awake`.
    fn already_awake(&self, _host: &dyn Host, _session_id: &str) -> Option<String> {
        None
    }

    /// `a` can remain the foreground command while Codex runs as its child,
    /// so confirm the pane process tree before treating it as awake.
    fn is_awake_pane_command(
        &self,
        host: &dyn Host,
        session: &Session,
        command: &str,
    ) -> Result<bool> {
        if command == Engine::Codex.process_name() {
            return Ok(true);
        }
        if command == "a" {
            return host.pane_has_agent_process(session);
        }
        Ok(false)
    }

    /// Nothing to wait for: there is no `SendMessage` name to resolve. A busy
    /// pane named `codex` is therefore trusted as-is.
    fn await_awake(&self, _host: &dyn Host, _session_id: &str) -> Result<Option<String>> {
        Ok(None)
    }
}

fn wake_with(host: &dyn Host, session_id: &str) -> Result<Option<String>> {
    let sessions_dir = host.sessions_dir()?;
    let current_session_id = store::resolve_current_session_id_from(&sessions_dir, session_id)?;
    let session = store::load_session_from(&sessions_dir, &current_session_id)?
        .ok_or_else(|| CcError::SessionNotFound(current_session_id.clone()))?;
    let policy = policy_for(session.engine);

    let archived = session.archived_at.is_some();
    if session.status != SessionStatus::Paused && !archived {
        return policy.not_paused(host, &session);
    }
    if session.status == SessionStatus::Ended {
        return Err(CcError::SessionEnded(current_session_id).into());
    }

    let tmux_info = session
        .tmux_info
        .as_ref()
        .ok_or_else(|| CcError::NoTmuxInfo(current_session_id.clone()))?;
    if !host.pane_exists(tmux_info.socket_path.as_deref(), &tmux_info.pane_id)
        || (archived && session.status != SessionStatus::Paused)
        || !pane_is_bound_to(host, tmux_info, &current_session_id)
    {
        return resume_in_new_window(host, policy, &sessions_dir, &current_session_id);
    }

    if let Some(name) = respawn_unless_awake(host, policy, &sessions_dir, &session, tmux_info)? {
        return Ok(Some(name));
    }
    policy.await_awake(host, &current_session_id)
}

fn resume_in_new_window(
    host: &dyn Host,
    policy: &dyn EnginePolicy,
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Option<String>> {
    {
        let _lock = store::lock_session_for_wake(sessions_dir, session_id)?;
        let session = store::load_session_from(sessions_dir, session_id)?
            .ok_or_else(|| CcError::SessionNotFound(session_id.to_string()))?;
        if session.status == SessionStatus::Ended {
            return Err(CcError::SessionEnded(session_id.to_string()).into());
        }
        if let Some(name) = policy.already_awake(host, session_id) {
            return Ok(Some(name));
        }
        let tmux_info = session
            .tmux_info
            .as_ref()
            .ok_or_else(|| CcError::NoTmuxInfo(session_id.to_string()))?;
        let socket_path = tmux_info.socket_path.as_deref();
        // A pane another session now owns carries that session's respawn marker.
        let respawned_at = pane_is_bound_to(host, tmux_info, session_id)
            .then(|| host.pane_option(socket_path, &tmux_info.pane_id, RESPAWNED_AT_OPTION))
            .flatten();
        if !respawned_recently(respawned_at.as_deref(), host.now_unix_secs()) {
            let pane_id = host
                .open_resume_layout(&session)?
                .ok_or_else(|| anyhow::anyhow!("failed to resolve resumed session pane"))?;
            host.set_pane_option(
                socket_path,
                &pane_id,
                RESPAWNED_AT_OPTION,
                &host.now_unix_secs().to_string(),
            )?;
            record_resume_pane(sessions_dir, session_id, &tmux_info.pane_id, &pane_id)?;
        }
    }
    policy.await_awake(host, session_id)
}

fn record_resume_pane(
    sessions_dir: &Path,
    session_id: &str,
    previous_pane_id: &str,
    resumed_pane_id: &str,
) -> Result<()> {
    let session_lock = store::lock_session_for_update(sessions_dir, session_id)?;
    let Some(mut session) = session_lock.load()? else {
        return Err(CcError::SessionNotFound(session_id.to_string()).into());
    };
    let Some(tmux_info) = session.tmux_info.as_mut() else {
        return Err(CcError::NoTmuxInfo(session_id.to_string()).into());
    };
    if tmux_info.pane_id == previous_pane_id {
        tmux_info.pane_id = resumed_pane_id.to_string();
        session_lock.save(&session)?;
    }
    Ok(())
}

/// Respawns the paused session's pane unless the session turns out to be
/// awake already. Returns the awake session's name in that case, so the
/// caller has nothing left to await.
///
/// Concurrent wakes of the same paused session are serialized -- e.g.
/// several delegated children reporting back to the same paused parent at
/// once (the scenario `a agent new`'s envelope steers callers into).
/// Without this, two callers can both observe the pane still idle and both
/// respawn it, the second one killing the first one's freshly started
/// agent. The lock is released as soon as the pane is respawned (the
/// respawned `a agent resume` needs the session store's lock itself), so a
/// wake that follows straight after is held back by [`RESPAWNED_AT_OPTION`]
/// rather than by the pane's state.
fn respawn_unless_awake(
    host: &dyn Host,
    policy: &dyn EnginePolicy,
    sessions_dir: &Path,
    session: &Session,
    tmux_info: &crate::commands::agent::types::TmuxInfo,
) -> Result<Option<String>> {
    let _lock = store::lock_session_for_wake(sessions_dir, &session.session_id)?;
    if let Some(name) = policy.already_awake(host, &session.session_id) {
        return Ok(Some(name));
    }
    let socket_path = tmux_info.socket_path.as_deref();
    let pane_id = &tmux_info.pane_id;
    let respawned_at = host.pane_option(socket_path, pane_id, RESPAWNED_AT_OPTION);
    if respawned_recently(respawned_at.as_deref(), host.now_unix_secs()) {
        return Ok(None);
    }
    match host.respawn(session) {
        Ok(_pane_id) => {
            // Best effort: the pane is already respawned, so failing to mark
            // it must not fail the wake.
            let _ = host.set_pane_option(
                socket_path,
                pane_id,
                RESPAWNED_AT_OPTION,
                &host.now_unix_secs().to_string(),
            );
        }
        // Another wake or the user may have resumed the session while we
        // waited for the lock. Let the engine decide whether the pane is live.
        Err(RespawnError::PaneBusy(cmd)) => {
            if !policy.is_awake_pane_command(host, session, &cmd)? {
                return Err(RespawnError::PaneBusy(cmd))
                    .context("failed to resume the session's tmux pane");
            }
        }
        Err(e) => return Err(e).context("failed to resume the session's tmux pane"),
    }
    Ok(None)
}

/// Whether [`RESPAWNED_AT_OPTION`]'s value is within [`STARTUP_GRACE`] of
/// `now`. An unparsable value, or one from the future (clock stepped back),
/// counts as not recent so a bad marker can never block a wake for good.
fn respawned_recently(respawned_at: Option<&str>, now: i64) -> bool {
    respawned_at
        .and_then(|s| s.parse::<i64>().ok())
        .and_then(|at| u64::try_from(now - at).ok())
        .is_some_and(|age| age < STARTUP_GRACE.as_secs())
}

/// tmux reuses pane IDs after a server restart, so the pane a session was
/// recorded in may since have become someone else's.
fn pane_is_bound_to(
    host: &dyn Host,
    tmux_info: &crate::commands::agent::types::TmuxInfo,
    session_id: &str,
) -> bool {
    let recorded = resolve_session_option(|option| {
        host.pane_option(tmux_info.socket_path.as_deref(), &tmux_info.pane_id, option)
    });
    recorded.as_deref() == Some(session_id)
}

fn find_resumed_pane_id(output: &str, session_id: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let (pane_id, recorded_session_id) = line.split_once('\t')?;
        (recorded_session_id == session_id).then(|| pane_id.to_string())
    })
}

/// The outside world `wake` acts on, so tests can drive the flow (in
/// particular a race between two wakes) without tmux or Claude Code.
trait Host {
    fn sessions_dir(&self) -> Result<PathBuf>;
    fn pane_exists(&self, socket_path: Option<&str>, pane_id: &str) -> bool;
    fn pane_option(&self, socket_path: Option<&str>, pane_id: &str, option: &str)
    -> Option<String>;
    fn set_pane_option(
        &self,
        socket_path: Option<&str>,
        pane_id: &str,
        option: &str,
        value: &str,
    ) -> Result<()>;
    fn respawn(&self, session: &Session) -> Result<String, RespawnError>;
    fn open_resume_layout(&self, session: &Session) -> Result<Option<String>>;
    fn pane_has_agent_process(&self, session: &Session) -> Result<bool>;
    fn registered_name(&self, session_id: &str) -> Option<String>;
    fn now_unix_secs(&self) -> i64;
}

struct System;

impl Host for System {
    fn sessions_dir(&self) -> Result<PathBuf> {
        store::sessions_dir()
    }

    fn pane_exists(&self, socket_path: Option<&str>, pane_id: &str) -> bool {
        tmux::get_pane_current_command_for_socket(socket_path, pane_id).is_some()
    }

    fn pane_option(
        &self,
        socket_path: Option<&str>,
        pane_id: &str,
        option: &str,
    ) -> Option<String> {
        tmux::get_pane_option_for_socket(socket_path, pane_id, option)
    }

    fn set_pane_option(
        &self,
        socket_path: Option<&str>,
        pane_id: &str,
        option: &str,
        value: &str,
    ) -> Result<()> {
        Ok(tmux::set_pane_option_for_socket(
            socket_path,
            pane_id,
            option,
            value,
        )?)
    }

    fn respawn(&self, session: &Session) -> Result<String, RespawnError> {
        respawn_paused_session(session)
    }

    fn open_resume_layout(&self, session: &Session) -> Result<Option<String>> {
        if !session.cwd.is_dir() {
            bail!(
                "session working directory does not exist: {}",
                session.cwd.display()
            );
        }
        let tmux_info = session
            .tmux_info
            .as_ref()
            .ok_or_else(|| CcError::NoTmuxInfo(session.session_id.clone()))?;
        let config = load_config_or_default();
        let command = resume_command_for_session(session);
        let cwd = session.cwd.to_string_lossy();
        let pane_id = tmux::layout::build_resume_layout(ResumeLayoutSpec {
            session: &tmux_info.session_name,
            agent_session_id: &session.session_id,
            cwd: cwd.as_ref(),
            window_name: &tmux_info.window_name,
            layout: &config.agent.worktree.layout,
            engine: session.engine,
            agent_command: &command,
            socket_path: tmux_info.socket_path.as_deref(),
        })?;
        if pane_id.is_some() {
            return Ok(pane_id);
        }

        let format = format!("#{{pane_id}}\t#{{{TMUX_SESSION_OPTION}}}");
        let output = tmux::run_tmux_output_for_socket(
            tmux_info.socket_path.as_deref(),
            &["list-panes", "-a", "-F", &format],
        )?;
        Ok(find_resumed_pane_id(&output, &session.session_id))
    }

    fn pane_has_agent_process(&self, session: &Session) -> Result<bool> {
        let Some(tmux_info) = session.tmux_info.as_ref() else {
            return Ok(false);
        };
        let Some(pane_pid) =
            tmux::get_pane_pid_for_socket(tmux_info.socket_path.as_deref(), &tmux_info.pane_id)?
        else {
            return Ok(false);
        };
        Ok(pane_tree_has_agent_process(pane_pid, session.engine))
    }

    fn registered_name(&self, session_id: &str) -> Option<String> {
        claude_registry::load_name_map().remove(session_id)
    }

    fn now_unix_secs(&self) -> i64 {
        Utc::now().timestamp()
    }
}

fn wait_for_name(host: &dyn Host, session_id: &str) -> Result<String> {
    let deadline = Instant::now() + NAME_POLL_TIMEOUT;
    loop {
        if let Some(name) = host.registered_name(session_id) {
            return Ok(name);
        }
        if Instant::now() >= deadline {
            bail!("Timed out waiting for session {session_id} to reappear after resume");
        }
        // This polls session registration; a directory watcher can detect the resumed process's JSON entry.
        // ast-grep-ignore: no-polling-timer
        thread::sleep(NAME_POLL_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};

    use chrono::Utc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::types::TmuxInfo;

    const SESSION_ID: &str = "s1";
    const PANE_ID: &str = "%0";
    const NAME: &str = "agent-1";

    type PaneOptionCall = (Option<String>, String, String);
    type SetPaneOptionCall = (Option<String>, String, String, String);

    #[test]
    fn pane_lookup_reconciles_a_created_resume_window_by_its_session_marker() {
        let output = indoc::indoc! {"
            %1\tother-session
            %2\ts1
        "};

        assert_eq!(
            find_resumed_pane_id(output, SESSION_ID),
            Some("%2".to_string())
        );
    }

    fn session(engine: Engine, status: SessionStatus) -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: SESSION_ID.to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/tmp/test"),
            transcript_path: None,
            tty: None,
            tmux_info: Some(TmuxInfo {
                session_name: "main".to_string(),
                window_name: "editor".to_string(),
                window_index: 0,
                pane_id: PANE_ID.to_string(),
                socket_path: None,
            }),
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
            engine,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    /// In-memory stand-in for tmux and Claude Code's registry, backed by a
    /// real (temporary) session store so the wake lock is the real one.
    ///
    /// `respawn` mirrors `resume::respawn_paused_session`: it refuses a pane
    /// that is not at a shell prompt, and the check and the respawn are
    /// separate steps (two tmux round-trips in the real one), which is the
    /// window the wake lock exists to close.
    struct FakeHost {
        dir: TempDir,
        pane_cmd: Mutex<&'static str>,
        /// Keyed by `(pane_id, option)`.
        pane_options: Mutex<HashMap<(String, String), String>>,
        pane_option_calls: Mutex<Vec<PaneOptionCall>>,
        set_pane_option_calls: Mutex<Vec<SetPaneOptionCall>>,
        registered: Mutex<Option<String>>,
        respawns: AtomicUsize,
        now: AtomicI64,
        live_agent_in_pane: bool,
        pane_agent_query_error: bool,
        /// Makes the next respawn fail inside tmux.
        fail_next_respawn: AtomicBool,
        pane_exists: bool,
        layout_opens: Mutex<Vec<String>>,
        /// Whether the agent is up as soon as the pane is respawned. A real
        /// respawn is not: the pane runs an interactive login shell (rc
        /// files and all) before `a agent resume` execs the agent, and
        /// until then `pane_current_command` still reads as a shell prompt.
        agent_up_on_respawn: bool,
    }

    impl FakeHost {
        fn new(engine: Engine, status: SessionStatus) -> Self {
            let dir = TempDir::new().expect("temp dir creation should succeed");
            store::save_session_to(dir.path(), &session(engine, status))
                .expect("saving the session should succeed");
            Self {
                agent_up_on_respawn: true,
                dir,
                pane_cmd: Mutex::new("zsh"),
                pane_options: Mutex::new(HashMap::from([(
                    (PANE_ID.to_string(), TMUX_SESSION_OPTION.to_string()),
                    SESSION_ID.to_string(),
                )])),
                pane_option_calls: Mutex::new(Vec::new()),
                set_pane_option_calls: Mutex::new(Vec::new()),
                registered: Mutex::new(None),
                respawns: AtomicUsize::new(0),
                now: AtomicI64::new(1_000_000),
                live_agent_in_pane: false,
                pane_agent_query_error: false,
                fail_next_respawn: AtomicBool::new(false),
                pane_exists: true,
                layout_opens: Mutex::new(Vec::new()),
            }
        }

        fn slow_startup(mut self) -> Self {
            self.agent_up_on_respawn = false;
            self
        }

        fn with_missing_pane(mut self) -> Self {
            self.pane_exists = false;
            self
        }

        fn insert_pane_option(&self, pane_id: &str, option: &str, value: &str) {
            self.pane_options
                .lock()
                .expect("pane options lock")
                .insert((pane_id.to_string(), option.to_string()), value.to_string());
        }

        fn with_recycled_pane_id(self) -> Self {
            self.insert_pane_option(PANE_ID, TMUX_SESSION_OPTION, "other-session");
            self
        }

        fn with_unbound_pane(self) -> Self {
            self.pane_options
                .lock()
                .expect("pane options lock")
                .remove(&(PANE_ID.to_string(), TMUX_SESSION_OPTION.to_string()));
            self
        }

        fn with_recent_respawn_marker(self) -> Self {
            self.insert_pane_option(PANE_ID, RESPAWNED_AT_OPTION, "1000000");
            self
        }

        fn with_archived_session(self) -> Self {
            let mut session = store::load_session_from(self.dir.path(), SESSION_ID)
                .expect("session load should succeed")
                .expect("session should exist");
            session.archived_at = Some(Utc::now());
            store::save_session_to(self.dir.path(), &session).expect("session save should succeed");
            self
        }

        fn with_socket_path(self, socket_path: &str) -> Self {
            let mut session = store::load_session_from(self.dir.path(), SESSION_ID)
                .expect("session load should succeed")
                .expect("session should exist");
            session
                .tmux_info
                .as_mut()
                .expect("session should have tmux info")
                .socket_path = Some(socket_path.to_string());
            store::save_session_to(self.dir.path(), &session).expect("session save should succeed");
            self
        }

        fn with_pane_cmd(self, cmd: &'static str) -> Self {
            *self.pane_cmd.lock().expect("pane lock") = cmd;
            self
        }

        fn with_live_agent_in_pane(mut self) -> Self {
            self.live_agent_in_pane = true;
            self
        }

        fn with_pane_agent_query_error(mut self) -> Self {
            self.pane_agent_query_error = true;
            self
        }

        fn with_failing_respawn(self) -> Self {
            self.fail_next_respawn.store(true, Ordering::SeqCst);
            self
        }

        fn advance_clock(&self, secs: i64) {
            self.now.fetch_add(secs, Ordering::SeqCst);
        }

        fn respawns(&self) -> usize {
            self.respawns.load(Ordering::SeqCst)
        }
    }

    impl Host for FakeHost {
        fn sessions_dir(&self) -> Result<PathBuf> {
            Ok(self.dir.path().to_path_buf())
        }

        fn pane_exists(&self, _socket_path: Option<&str>, _pane_id: &str) -> bool {
            self.pane_exists
        }

        fn pane_option(
            &self,
            socket_path: Option<&str>,
            pane_id: &str,
            option: &str,
        ) -> Option<String> {
            self.pane_option_calls.lock().ok()?.push((
                socket_path.map(str::to_string),
                pane_id.to_string(),
                option.to_string(),
            ));
            self.pane_options
                .lock()
                .ok()?
                .get(&(pane_id.to_string(), option.to_string()))
                .cloned()
        }

        fn set_pane_option(
            &self,
            socket_path: Option<&str>,
            pane_id: &str,
            option: &str,
            value: &str,
        ) -> Result<()> {
            self.set_pane_option_calls
                .lock()
                .expect("pane option calls lock")
                .push((
                    socket_path.map(str::to_string),
                    pane_id.to_string(),
                    option.to_string(),
                    value.to_string(),
                ));
            self.insert_pane_option(pane_id, option, value);
            Ok(())
        }

        fn respawn(&self, session: &Session) -> Result<String, RespawnError> {
            let cmd = *self.pane_cmd.lock().expect("pane lock");
            if cmd != "zsh" {
                return Err(RespawnError::PaneBusy(cmd.to_string()));
            }
            if self.fail_next_respawn.swap(false, Ordering::SeqCst) {
                return Err(RespawnError::RespawnFailed("fork failed".to_string()));
            }
            std::thread::sleep(Duration::from_millis(20));
            self.respawns.fetch_add(1, Ordering::SeqCst);
            if self.agent_up_on_respawn {
                *self.pane_cmd.lock().expect("pane lock") = session.engine.process_name();
                *self.registered.lock().expect("registry lock") = Some(NAME.to_string());
            }
            Ok(PANE_ID.to_string())
        }

        fn open_resume_layout(&self, session: &Session) -> Result<Option<String>> {
            self.layout_opens
                .lock()
                .expect("layout opens lock")
                .push(session.session_id.clone());
            if session.engine == Engine::Claude {
                *self.registered.lock().expect("registry lock") = Some(NAME.to_string());
            }
            // The real layout records the session on the pane it creates.
            self.insert_pane_option("%18", TMUX_SESSION_OPTION, &session.session_id);
            Ok(Some("%18".to_string()))
        }

        fn pane_has_agent_process(&self, _session: &Session) -> Result<bool> {
            if self.pane_agent_query_error {
                bail!("tmux query failed");
            }
            Ok(self.live_agent_in_pane)
        }

        fn registered_name(&self, _session_id: &str) -> Option<String> {
            self.registered.lock().ok()?.clone()
        }

        fn now_unix_secs(&self) -> i64 {
            self.now.load(Ordering::SeqCst)
        }
    }

    #[fixture]
    fn claude_paused() -> FakeHost {
        FakeHost::new(Engine::Claude, SessionStatus::Paused)
    }

    #[fixture]
    fn codex_paused() -> FakeHost {
        FakeHost::new(Engine::Codex, SessionStatus::Paused)
    }

    fn wake_result(host: &FakeHost) -> std::result::Result<Option<String>, String> {
        wake_with(host, SESSION_ID).map_err(|e| e.to_string())
    }

    #[test]
    fn wake_uses_the_recorded_socket_for_pane_options() {
        let socket_path = "/tmp/armyknife-test/private.sock";
        let host =
            FakeHost::new(Engine::Codex, SessionStatus::Paused).with_socket_path(socket_path);

        let result = wake_result(&host);
        let pane_option_calls = host
            .pane_option_calls
            .lock()
            .expect("pane option calls lock")
            .clone();
        let set_pane_option_calls = host
            .set_pane_option_calls
            .lock()
            .expect("pane option calls lock")
            .clone();

        assert_eq!(
            (result, pane_option_calls, set_pane_option_calls),
            (
                Ok(None),
                vec![
                    (
                        Some(socket_path.to_string()),
                        PANE_ID.to_string(),
                        TMUX_SESSION_OPTION.to_string(),
                    ),
                    (
                        Some(socket_path.to_string()),
                        PANE_ID.to_string(),
                        RESPAWNED_AT_OPTION.to_string(),
                    ),
                ],
                vec![(
                    Some(socket_path.to_string()),
                    PANE_ID.to_string(),
                    RESPAWNED_AT_OPTION.to_string(),
                    "1000000".to_string(),
                )],
            ),
        );
    }

    #[test]
    fn archived_session_without_its_recorded_pane_resumes_in_a_new_window() {
        let host = FakeHost::new(Engine::Claude, SessionStatus::Stopped)
            .with_archived_session()
            .with_missing_pane();
        let sessions_dir = host.dir.path().to_path_buf();

        let actual = (
            wake_result(&host),
            host.respawns(),
            host.layout_opens.lock().expect("layout opens lock").clone(),
            store::load_session_from(&sessions_dir, SESSION_ID)
                .expect("session load should succeed")
                .and_then(|session| session.tmux_info.map(|tmux_info| tmux_info.pane_id)),
        );

        assert_eq!(
            actual,
            (
                Ok(Some(NAME.to_string())),
                0,
                vec![SESSION_ID.to_string()],
                Some("%18".to_string()),
            ),
        );
    }

    #[test]
    fn archived_non_paused_session_with_a_pane_resumes_in_a_new_window() {
        let host = FakeHost::new(Engine::Claude, SessionStatus::Stopped).with_archived_session();

        let actual = (
            wake_result(&host),
            host.respawns(),
            host.layout_opens.lock().expect("layout opens lock").clone(),
        );

        assert_eq!(
            actual,
            (Ok(Some(NAME.to_string())), 0, vec![SESSION_ID.to_string()]),
        );
    }

    #[rstest]
    #[case::recycled_pane_id(claude_paused().with_recycled_pane_id())]
    #[case::unbound_pane(claude_paused().with_unbound_pane())]
    #[case::archived_with_a_recycled_pane_id(
        claude_paused().with_archived_session().with_recycled_pane_id()
    )]
    #[case::new_owner_was_just_respawned(
        claude_paused().with_recycled_pane_id().with_recent_respawn_marker()
    )]
    fn paused_session_that_lost_its_pane_resumes_in_a_new_window(#[case] host: FakeHost) {
        let actual = (
            wake_result(&host),
            host.respawns(),
            host.layout_opens.lock().expect("layout opens lock").clone(),
            host.set_pane_option_calls
                .lock()
                .expect("pane option calls lock")
                .clone(),
        );

        assert_eq!(
            actual,
            (
                Ok(Some(NAME.to_string())),
                0,
                vec![SESSION_ID.to_string()],
                // Only the new pane is written to.
                vec![(
                    None,
                    "%18".to_string(),
                    RESPAWNED_AT_OPTION.to_string(),
                    "1000000".to_string(),
                )],
            ),
        );
    }

    #[rstest]
    #[case::archived_without_a_pane(
        FakeHost::new(Engine::Codex, SessionStatus::Stopped)
            .with_archived_session()
            .with_missing_pane()
    )]
    #[case::recycled_pane_id(codex_paused().with_recycled_pane_id())]
    fn concurrent_wakes_open_only_one_resume_window(#[case] host: FakeHost) {
        let mut results = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..2).map(|_| scope.spawn(|| wake_result(&host))).collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("wake thread should finish"))
                .collect::<Vec<_>>()
        });
        results.sort_by_key(|result| result.is_err());
        let layout_opens = host.layout_opens.lock().expect("layout opens lock").clone();

        assert_eq!(
            (results, layout_opens, host.respawns()),
            (vec![Ok(None), Ok(None)], vec![SESSION_ID.to_string()], 0),
        );
    }

    #[rstest]
    #[case::missing_pane(
        FakeHost::new(Engine::Claude, SessionStatus::Ended)
            .with_archived_session()
            .with_missing_pane()
    )]
    #[case::recycled_pane_id(
        FakeHost::new(Engine::Claude, SessionStatus::Ended)
            .with_archived_session()
            .with_recycled_pane_id()
    )]
    fn ended_archived_session_is_not_resumed(#[case] host: FakeHost) {
        let actual = (
            wake_result(&host),
            host.layout_opens.lock().expect("layout opens lock").clone(),
        );

        assert_eq!(
            actual,
            (
                Err(
                    "Session 's1' has ended; refusing to notify (the user ended it intentionally)"
                        .to_string()
                ),
                Vec::new(),
            ),
        );
    }

    /// The locked respawn step of one wake, without the wait that follows it
    /// -- a wake of a Claude session whose agent never registers would
    /// otherwise block until `NAME_POLL_TIMEOUT`.
    fn respawn_once(
        host: &FakeHost,
        engine: Engine,
    ) -> std::result::Result<Option<String>, String> {
        let session = session(engine, SessionStatus::Paused);
        let tmux_info = session
            .tmux_info
            .as_ref()
            .expect("test session has tmux info");
        respawn_unless_awake(
            host,
            policy_for(engine),
            host.dir.path(),
            &session,
            tmux_info,
        )
        .map_err(|e| e.to_string())
    }

    #[rstest]
    #[case::claude_registered(
        Engine::Claude,
        SessionStatus::Stopped,
        Some(NAME),
        Ok(Some(NAME.to_string()))
    )]
    #[case::claude_unregistered(
        Engine::Claude,
        SessionStatus::Stopped,
        None,
        Err("No SendMessage name available for session s1 (status: stopped)".to_string())
    )]
    #[case::claude_ended(
        Engine::Claude,
        SessionStatus::Ended,
        None,
        Err("No SendMessage name available for session s1 (status: ended)".to_string())
    )]
    #[case::codex_running(Engine::Codex, SessionStatus::Running, None, Ok(None))]
    #[case::codex_stopped(Engine::Codex, SessionStatus::Stopped, None, Ok(None))]
    #[case::codex_ended(
        Engine::Codex,
        SessionStatus::Ended,
        None,
        Err("Session s1 has ended; not waking it".to_string())
    )]
    fn not_paused_never_respawns(
        #[case] engine: Engine,
        #[case] status: SessionStatus,
        #[case] registered: Option<&str>,
        #[case] expected: std::result::Result<Option<String>, String>,
    ) {
        let host = FakeHost::new(engine, status);
        *host.registered.lock().expect("registry lock") = registered.map(str::to_string);

        assert_eq!(
            (wake_result(&host), host.respawns()),
            (expected, 0),
            "engine={engine:?} status={status:?}"
        );
    }

    #[rstest]
    #[case::claude(claude_paused(), Some(NAME.to_string()))]
    #[case::codex(codex_paused(), None)]
    fn concurrent_wakes_respawn_once(#[case] host: FakeHost, #[case] expected: Option<String>) {
        let results: Vec<_> = thread::scope(|scope| {
            let handles: Vec<_> = (0..2).map(|_| scope.spawn(|| wake_result(&host))).collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("wake thread should not panic"))
                .collect()
        });

        assert_eq!(
            (results, host.respawns()),
            (vec![Ok(expected.clone()), Ok(expected)], 1)
        );
    }

    // The second wake takes the lock as soon as the first releases it,
    // while the first one's agent is still starting and the pane still
    // reads as an idle shell.
    #[rstest]
    #[case::claude(Engine::Claude)]
    #[case::codex(Engine::Codex)]
    fn wake_right_after_a_respawn_does_not_respawn_again(#[case] engine: Engine) {
        let host = FakeHost::new(engine, SessionStatus::Paused).slow_startup();

        let results = [respawn_once(&host, engine), respawn_once(&host, engine)];

        assert_eq!((results, host.respawns()), ([Ok(None), Ok(None)], 1));
    }

    // A respawn whose agent never came up (e.g. `claude` not on PATH) must
    // not lock the session out of being woken again.
    #[rstest]
    #[case::claude(Engine::Claude)]
    #[case::codex(Engine::Codex)]
    fn wake_after_the_startup_grace_respawns_again(#[case] engine: Engine) {
        let host = FakeHost::new(engine, SessionStatus::Paused).slow_startup();

        let first = respawn_once(&host, engine);
        host.advance_clock(i64::try_from(STARTUP_GRACE.as_secs()).expect("grace fits in i64"));
        let second = respawn_once(&host, engine);

        assert_eq!(
            ([first, second], host.respawns()),
            ([Ok(None), Ok(None)], 2)
        );
    }

    #[rstest]
    #[case::claude(claude_paused(), Some(NAME.to_string()))]
    #[case::codex(codex_paused(), None)]
    fn failed_respawn_is_retried_on_the_same_pane(
        #[case] host: FakeHost,
        #[case] woken: Option<String>,
    ) {
        let host = host.with_failing_respawn();

        let first = wake_result(&host);
        let marks_after_failure = host
            .set_pane_option_calls
            .lock()
            .expect("calls lock")
            .clone();
        let second = wake_result(&host);
        let marks = host
            .set_pane_option_calls
            .lock()
            .expect("calls lock")
            .clone();
        let layout_opens = host.layout_opens.lock().expect("layout lock").clone();

        assert_eq!(
            (
                first,
                marks_after_failure,
                second,
                marks,
                layout_opens,
                host.respawns()
            ),
            (
                Err("failed to resume the session's tmux pane".to_string()),
                Vec::new(),
                Ok(woken),
                vec![(
                    None,
                    PANE_ID.to_string(),
                    RESPAWNED_AT_OPTION.to_string(),
                    "1000000".to_string()
                )],
                Vec::new(),
                1
            ),
        );
    }

    #[rstest]
    #[case::claude_own_agent(Engine::Claude, "claude", false, Ok(None), 0)]
    #[case::codex_own_agent(Engine::Codex, "codex", false, Ok(None), 0)]
    #[case::codex_resume_launcher(Engine::Codex, "a", true, Ok(None), 0)]
    #[case::codex_other_armyknife_command(
        Engine::Codex,
        "a",
        false,
        Err("failed to resume the session's tmux pane".to_string()),
        0
    )]
    #[case::claude_other_armyknife_command(
        Engine::Claude,
        "a",
        false,
        Err("failed to resume the session's tmux pane".to_string()),
        0
    )]
    #[case::claude_other_program(
        Engine::Claude,
        "nvim",
        false,
        Err("failed to resume the session's tmux pane".to_string()),
        0
    )]
    #[case::codex_other_program(
        Engine::Codex,
        "nvim",
        false,
        Err("failed to resume the session's tmux pane".to_string()),
        0
    )]
    // Codex's process is not `claude`, and vice versa.
    #[case::claude_pane_runs_codex(
        Engine::Claude,
        "codex",
        false,
        Err("failed to resume the session's tmux pane".to_string()),
        0
    )]
    fn busy_pane_is_left_alone(
        #[case] engine: Engine,
        #[case] pane_cmd: &'static str,
        #[case] live_agent_in_pane: bool,
        #[case] expected: std::result::Result<Option<String>, String>,
        #[case] expected_respawns: usize,
    ) {
        let mut host = FakeHost::new(engine, SessionStatus::Paused).with_pane_cmd(pane_cmd);
        if live_agent_in_pane {
            host = host.with_live_agent_in_pane();
        }

        assert_eq!(
            (respawn_once(&host, engine), host.respawns()),
            (expected, expected_respawns)
        );
    }

    #[test]
    fn codex_busy_pane_query_error_is_returned() {
        let host = FakeHost::new(Engine::Codex, SessionStatus::Paused)
            .with_pane_cmd("a")
            .with_pane_agent_query_error();

        assert_eq!(
            (respawn_once(&host, Engine::Codex), host.respawns()),
            (Err("tmux query failed".to_string()), 0)
        );
    }

    #[rstest]
    #[case::unset(None, false)]
    #[case::not_a_number(Some("yesterday"), false)]
    #[case::just_now(Some("1000000"), true)]
    #[case::last_second_of_grace(Some("999981"), true)]
    #[case::grace_elapsed(Some("999980"), false)]
    #[case::from_the_future(Some("1000005"), false)]
    fn respawned_recently_cases(#[case] respawned_at: Option<&str>, #[case] expected: bool) {
        assert_eq!(respawned_recently(respawned_at, 1_000_000), expected);
    }
}
