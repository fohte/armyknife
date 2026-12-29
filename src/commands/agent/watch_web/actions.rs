use std::future::Future;
use std::path::Path;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post};
#[cfg(test)]
use chrono::Utc;

use super::super::store;
#[cfg(test)]
use super::super::types::Engine;
use super::super::types::Session;
use super::super::types::SessionStatus;
use super::messages::RouteLoaders;
use super::session_enrichment::SessionEnrichmentCache;
#[cfg(test)]
use crate::infra::process::SHELL_COMMANDS;
use crate::shared::config::{self, Config};

mod action_events;
mod answer_question;
mod api_error;
mod bang_commands;
mod close;
mod close_checks;
mod codex_rush;
mod delivery_record;
mod held_prompts;
mod interrupt;
mod interrupt_locks;
mod keyed_mutex_registry;
pub(super) mod later_until_done;
mod launch_sessions;
mod lost_prompts;
mod merge_pull_request;
mod messages;
mod pane;
mod permission_denied;
mod permission_denied_locks;
mod proposal_answer_locks;
mod proposals;
mod queued_prompts;
pub(super) mod request_fields;
mod restart;
mod restart_all;
pub(super) mod restart_when_idle;
pub(super) mod resume;
pub(super) mod rewind;
mod runtime;
mod session_controls;
mod session_task;
mod shell_commands;
mod support;
mod title;
mod todos;
mod until_done;
mod vibe;
mod work_type;

pub(super) use api_error::ApiError;
#[cfg(test)]
pub(super) use bang_commands::CommandControl;
pub(super) use bang_commands::{
    CommandRuns, RunningCommand, finished_runs_path, is_command_result_message, running_runs_path,
};
use interrupt_locks::InterruptLocks;
use keyed_mutex_registry::KeyedMutexRegistry;
pub(super) type SessionActionLocks = KeyedMutexRegistry<String>;
#[cfg(test)]
pub(super) use codex_rush::CodexDeliveries;
pub(super) use lost_prompts::spawn_settle_lost_prompts;
pub(super) use messages::lock_session_action;
use permission_denied_locks::PermissionDeniedLocks;
use proposal_answer_locks::ProposalAnswerLocks;
pub(in crate::commands::agent::watch_web) use restart_when_idle::RestartWhenIdleRetryScheduler;
pub(super) use restart_when_idle::spawn_restart_when_idle;
pub(super) use resume::PendingSessionResumes;
pub(super) use runtime::{ActionRuntime, LiveActionRuntime};
use support::{
    Success, load_session, load_session_start_generation, require_tmux, resolve_current_session_id,
    resolve_sessions_dir, run_blocking,
};
pub(super) use until_done::{UntilDoneContinuation, continue_until_done};

pub(super) fn live_until_done_runtime() -> Arc<dyn ActionRuntime> {
    Arc::new(LiveActionRuntime)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Keep the restart worker dependencies explicit when building the router"
)]
pub(in crate::commands::agent::watch_web) fn router_with_restart_dependencies(
    read_store: store::WatchWebReadStore,
    message_loaders: RouteLoaders,
    resume_pending: PendingSessionResumes,
    pull_request_cache: SessionEnrichmentCache,
    session_action_locks: SessionActionLocks,
    command_runs: CommandRuns,
    restart_retries: RestartWhenIdleRetryScheduler,
    restart_shutdown: Option<tokio::sync::watch::Receiver<bool>>,
) -> Router {
    let close_checks_read_store = read_store.clone();
    router_with_state(ActionState {
        read_store,
        sessions_dir: None,
        read_store,
        attachment_dir: None,
        runtime: Arc::new(LiveActionRuntime),
        pull_request_cache,
        vibe_config: Arc::new(config::load_config_or_default),
        repo_identity: Arc::new(crate::commands::agent::vibe::repo_identity_for_path),
        proposal_answer_locks: ProposalAnswerLocks::default(),
        permission_denied_locks: PermissionDeniedLocks::default(),
        command_runs,
        interrupt_locks: InterruptLocks::default(),
        resume_locks: KeyedMutexRegistry::default(),
        session_action_locks,
        session_tasks: session_task::SessionTaskState::default(),
        resume_pending,
        restart_retries,
        restart_shutdown,
        process_is_alive: Arc::new(crate::infra::process::is_process_alive),
        current_peer_pid: Arc::new(|session_id| {
            crate::commands::agent::claude_registry::load_peer_connection(session_id)
                .map(|connection| connection.pid)
        }),
        restart_all_liveness: restart_all::default_inspector(),
        restart_all_when_idle_lock: Arc::new(tokio::sync::Mutex::new(())),
        message_loaders,
        close_checks_inspector: Arc::new(move |request| {
            let read_store = close_checks_read_store.clone();
            Box::pin(async move {
                let descendants = crate::commands::agent::close::watch_web_children::plan_watch_web_children_to_close(
                        &request.session,
                        request.close_children,
                        || {
                            read_store.list_all_sessions().map(|sessions| {
                                sessions
                                    .iter()
                                    .map(|session| session.as_ref().clone())
                                    .collect()
                            })
                        },
                    )
                    .unwrap_or_else(|error| {
                        tracing::warn!(
                            event = "agent.watch_web.close_checks_descendant_plan_failed",
                            session = %request.session.session_id,
                            error = %error,
                        );
                        Vec::new()
                    });
                close_checks::CloseChecks::inspect(
                    &request.session,
                    &descendants,
                    request.filter_stopped_agent,
                    request.keep_worktree,
                )
                .await
            })
        }),
    })
}

fn router_with_state(state: ActionState) -> Router {
    bang_commands::resume_adopted(&state);
    Router::new()
        .route("/sessions/{id}/actions", get(session_controls::actions))
        .route("/sessions/{id}/pane", get(pane::get_pane_snapshot))
        .route("/sessions/{id}/resume", post(resume::resume_session))
        .route("/sessions/{id}/resume/retry", post(resume::retry_resume))
        .route("/sessions/{id}/restart", post(restart::restart_session))
        .route(
            "/sessions/{id}/restart/cancel",
            post(restart::cancel_restart_when_idle),
        )
        .merge(restart_all::router())
        .route("/sessions/{id}/vibe", post(vibe::set_vibe))
        .route(
            "/sessions/{id}/work-type",
            get(work_type::get_work_type).post(work_type::set_work_type),
        )
        .route(
            "/sessions/{id}/messages",
            post(messages::send_message)
                .layer(DefaultBodyLimit::max(messages::MAX_MESSAGE_BODY_BYTES)),
        )
        .route(
            "/sessions/{id}/queued-prompts/{message_id}/discard",
            post(queued_prompts::discard),
        )
        .route(
            "/sessions/{id}/queued-prompts/{message_id}/resend",
            post(queued_prompts::resend),
        )
        .route(
            "/sessions/{id}/queued-prompts/{message_id}/send-now",
            post(held_prompts::send_now),
        )
        .route(
            "/sessions/{id}/queued-prompts/{message_id}/cancel",
            post(held_prompts::cancel),
        )
        .route("/sessions/{id}/rewind", post(rewind::rewind))
        .route("/shell-commands", get(shell_commands::list))
        .route(
            "/sessions/{id}/commands/preview",
            post(bang_commands::preview),
        )
        .route(
            "/sessions/{id}/commands/execute",
            post(bang_commands::execute),
        )
        .route(
            "/sessions/{id}/commands/output/events",
            get(bang_commands::output_events),
        )
        .route(
            "/sessions/{id}/commands/runs/{runId}",
            get(bang_commands::run_status),
        )
        .route(
            "/sessions/{id}/commands/runs/{runId}/cancel",
            post(bang_commands::cancel),
        )
        .route(
            "/sessions/{id}/proposals/{seq}/answer",
            post(proposals::answer_proposal)
                .layer(DefaultBodyLimit::max(messages::MAX_MESSAGE_BODY_BYTES)),
        )
        .route(
            "/sessions/{id}/permission-denials/{seq}/retry",
            post(permission_denied::retry_permission_denied),
        )
        .route(
            "/sessions/{id}/permission-denials/{seq}/dismiss",
            post(permission_denied::dismiss_permission_denied),
        )
        .route(
            "/sessions/{id}/todos/{seq}/resolve",
            post(todos::resolve_todo)
                .layer(DefaultBodyLimit::max(messages::MAX_MESSAGE_BODY_BYTES)),
        )
        .route("/sessions/{id}/title", post(title::set_title))
        .route(
            "/sessions/{id}/answer",
            post(answer_question::answer_question),
        )
        .route(
            "/sessions/{id}/permission/approve",
            post(session_controls::approve_permission),
        )
        .route(
            "/sessions/{id}/permission/reject",
            post(session_controls::reject_permission),
        )
        .route(
            "/sessions/{id}/interrupt",
            post(session_controls::interrupt),
        )
        .route("/sessions/{id}/focus", post(session_controls::focus))
        .route("/sessions/{id}/read", post(session_controls::mark_read))
        .route(
            "/sessions/{id}/primary-task",
            post(session_controls::set_primary_task),
        )
        .route("/sessions/{id}/task", post(session_task::set_session_task))
        .route("/sessions/{id}/close", post(close::close))
        .route(
            "/sessions/{id}/pull-requests/{number}/merge",
            post(merge_pull_request::merge_pull_request),
        )
        .with_state(state)
        .merge(launch_sessions::router())
}

#[derive(Clone)]
struct ActionState {
    read_store: store::WatchWebReadStore,
    sessions_dir: Option<PathBuf>,
    read_store: store::WatchWebReadStore,
    attachment_dir: Option<PathBuf>,
    runtime: Arc<dyn ActionRuntime>,
    pull_request_cache: SessionEnrichmentCache,
    close_checks_inspector: CloseChecksInspector,
    vibe_config: VibeConfigLoader,
    repo_identity: RepoIdentityResolver,
    message_loaders: RouteLoaders,
    // Delivery precedes persistence, so repeated answers for one proposal must serialize.
    proposal_answer_locks: ProposalAnswerLocks,
    permission_denied_locks: PermissionDeniedLocks,
    command_runs: CommandRuns,
    interrupt_locks: InterruptLocks,
    resume_locks: KeyedMutexRegistry<String>,
    session_action_locks: SessionActionLocks,
    session_tasks: session_task::SessionTaskState,
    resume_pending: resume::PendingSessionResumes,
    restart_retries: RestartWhenIdleRetryScheduler,
    restart_shutdown: Option<tokio::sync::watch::Receiver<bool>>,
    process_is_alive: ProcessLiveness,
    current_peer_pid: CurrentPeerPidResolver,
    restart_all_liveness: restart_all::RestartLivenessInspector,
    // Cancel-all must wait for a bulk request to finish adding reservations.
    restart_all_when_idle_lock: Arc<tokio::sync::Mutex<()>>,
}

type ProcessLiveness = Arc<dyn Fn(u32) -> bool + Send + Sync>;
type CurrentPeerPidResolver = Arc<dyn Fn(&str) -> Option<u32> + Send + Sync>;

type RepoIdentityResolver = Arc<dyn Fn(&Path) -> Option<(String, String)> + Send + Sync>;
type VibeConfigLoader = Arc<dyn Fn() -> Config + Send + Sync>;
type CloseChecksInspector = Arc<
    dyn Fn(CloseChecksRequest) -> Pin<Box<dyn Future<Output = close_checks::CloseChecks> + Send>>
        + Send
        + Sync,
>;

struct CloseChecksRequest {
    session: Session,
    filter_stopped_agent: bool,
    close_children: Option<bool>,
    keep_worktree: bool,
}

#[derive(Clone)]
pub(super) struct CommandResult {
    pub(super) exit_code: i32,
    pub(super) output: String,
    pub(super) timed_out: bool,
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use std::sync::Mutex;

    use axum::body::{Body, to_bytes};
    use axum::http::{Request, Response, StatusCode};
    use chrono::TimeZone;
    use rstest::{fixture, rstest};
    use serde_json::{Value, json};
    use tempfile::TempDir;
    use tower::ServiceExt;

    use super::close_checks::CloseChecks;
    use super::*;
    use crate::commands::agent::claude_registry::TurnStatus;
    use crate::commands::agent::types::{MAIN_THREAD_AGENT_KEY, TmuxInfo};

    fn normalize_permission_request_timestamp(
        request: Option<store::PermissionRequestData>,
    ) -> Option<store::PermissionRequestData> {
        request.map(|mut data| {
            data.requested_at = data.requested_at.map(|_| Utc.timestamp_opt(0, 0).unwrap());
            data
        })
    }

    fn test_close_checks_inspector() -> CloseChecksInspector {
        Arc::new(|request| {
            Box::pin(async move {
                let worktree_path = PathBuf::from("/fictional/worktree");
                let process_inspection = close_checks::check_process_guard_for_close(
                    &worktree_path,
                    &request.session,
                    request.filter_stopped_agent,
                    |session| (session.session_id == "sample-session").then_some(12345),
                    |_| {
                        Some(vec![
                            crate::infra::process::ProcessInPath {
                                pid: 12345,
                                comm: "fictional-agent".to_string(),
                            },
                            crate::infra::process::ProcessInPath {
                                pid: 23456,
                                comm: "fictional-worker".to_string(),
                            },
                        ])
                    },
                );
                CloseChecks::from_observations(
                    worktree_path,
                    vec![crate::shared::worktree::UncommittedChange {
                        status: "M".to_string(),
                        path: "src/fictional.rs".to_string(),
                    }],
                    Vec::new(),
                    false,
                    Some("feature/fictional".to_string()),
                    Some(crate::shared::worktree_delete::classify_merge_guard_status(
                        "feature/fictional".to_string(),
                        crate::infra::git::MergeStatus::NotMerged {
                            reason: "pull request is open".to_string(),
                        },
                    )),
                    Some(process_inspection),
                )
            })
        })
    }

    #[path = "held_prompts.rs"]
    mod held_prompts;

    #[path = "queued_delivery.rs"]
    mod queued_delivery;

    #[path = "other_screens.rs"]
    mod other_screens;

    #[path = "lost_prompts.rs"]
    mod lost_prompts;

    #[path = "send_message.rs"]
    mod send_message;

    #[path = "queued_prompts.rs"]
    mod queued_prompts;

    #[path = "vibe.rs"]
    mod vibe;

    #[path = "bang_commands.rs"]
    mod bang_commands;

    #[path = "shell_commands.rs"]
    mod shell_commands;

    #[path = "proposals.rs"]
    mod proposals;

    #[path = "permission_denied.rs"]
    mod permission_denied;

    #[path = "resume.rs"]
    mod resume;

    #[path = "restart.rs"]
    mod restart;

    #[path = "restart_all.rs"]
    mod restart_all;

    #[path = "todos.rs"]
    mod todos;

    #[path = "title.rs"]
    mod title;

    #[path = "work_type.rs"]
    mod work_type;

    #[path = "pane.rs"]
    mod pane;

    #[path = "merge_pull_request.rs"]
    mod merge_pull_request;

    #[path = "interrupt.rs"]
    mod interrupt;

    #[path = "session_task.rs"]
    mod session_task;

    #[derive(Clone)]
    enum FakeCloseFailure {
        DirtyWorktree,
        ActiveProcesses,
        UnmergedWorktree,
        DiscardMismatch,
        Operation(String),
    }

    pub(super) struct FakeRuntime {
        pub(super) calls: Mutex<Vec<Value>>,
        pub(super) codex_idle: Mutex<bool>,
        pub(super) pending_status_checks: tokio::sync::Notify,
        pub(super) include_pending_permission_request: Mutex<bool>,
        // Reads `a agent bg run` state from this registry when set.
        pub(super) tasks_root: Mutex<Option<PathBuf>>,
        pub(super) restart_notifications: tokio::sync::Notify,
        message_error: Mutex<Option<String>>,
        codex_deliveries: CodexDeliveries,
        // Consumed one per question; no turn is running once empty.
        pub(super) codex_turns:
            Mutex<std::collections::VecDeque<crate::commands::agent::codex_steer::RunningTurn>>,
        // Consumed one per message, before `message_error`.
        pub(super) codex_failures:
            Mutex<std::collections::VecDeque<crate::commands::agent::codex_steer::DeliveryError>>,
        pub(super) codex_interrupt_error: Mutex<Option<String>>,
        restart_error: Mutex<Option<String>>,
        restart_errors_by_session: Mutex<std::collections::HashMap<String, String>>,
        restart_agent_not_running: Mutex<bool>,
        rewind_not_available: Mutex<bool>,
        after_message: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        message_gate: Mutex<
            Option<(
                tokio::sync::oneshot::Sender<()>,
                tokio::sync::oneshot::Receiver<()>,
            )>,
        >,
        command_gate: Mutex<
            Option<(
                tokio::sync::oneshot::Sender<()>,
                tokio::sync::oneshot::Receiver<()>,
            )>,
        >,
        // Runs commands with a real `sh`, for what depends on the process.
        pub(super) real_shell: Mutex<bool>,
        pane_command: Mutex<Option<String>>,
        retry_resume_matches_pane: Mutex<bool>,
        retry_resume_before_generation_check: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        pane_snapshot: Mutex<Option<String>>,
        pane_snapshot_error: Mutex<Option<String>>,
        pane_location: Mutex<Option<String>>,
        pane_has_agent_process: Mutex<bool>,
        pane_command_matches: Mutex<bool>,
        close_error: Mutex<Option<FakeCloseFailure>>,
        sessions_dir: Mutex<Option<PathBuf>>,
        command_result: Mutex<Option<CommandResult>>,
        merge_error: Mutex<Option<String>>,
        merge_result: Mutex<crate::commands::gh::WatchWebPrMergeResult>,
        interrupt_gate: Mutex<
            Option<(
                tokio::sync::oneshot::Sender<()>,
                tokio::sync::oneshot::Receiver<()>,
            )>,
        >,
        // Indexed by the number of Escapes sent; the last one repeats.
        pub(super) turn_statuses: Mutex<Vec<Option<TurnStatus>>>,
        pub(super) escape_times: Mutex<Vec<tokio::time::Instant>>,
        // Runs once, after the first Escape.
        pub(super) after_escape: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    }

    impl Default for FakeRuntime {
        fn default() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                codex_idle: Mutex::new(false),
                pending_status_checks: tokio::sync::Notify::new(),
                include_pending_permission_request: Mutex::new(false),
                tasks_root: Mutex::new(None),
                restart_notifications: tokio::sync::Notify::new(),
                message_error: Mutex::new(None),
                codex_deliveries: CodexDeliveries::default(),
                codex_turns: Mutex::default(),
                codex_failures: Mutex::default(),
                codex_interrupt_error: Mutex::new(None),
                restart_error: Mutex::new(None),
                restart_errors_by_session: Mutex::new(std::collections::HashMap::new()),
                restart_agent_not_running: Mutex::new(false),
                rewind_not_available: Mutex::new(false),
                after_message: Mutex::new(None),
                message_gate: Mutex::new(None),
                command_gate: Mutex::new(None),
                real_shell: Mutex::new(false),
                pane_command: Mutex::new(Some("claude".to_string())),
                retry_resume_matches_pane: Mutex::new(true),
                retry_resume_before_generation_check: Mutex::new(None),
                pane_snapshot: Mutex::new(None),
                pane_snapshot_error: Mutex::new(None),
                pane_location: Mutex::new(None),
                pane_has_agent_process: Mutex::new(true),
                pane_command_matches: Mutex::new(true),
                close_error: Mutex::new(None),
                sessions_dir: Mutex::new(None),
                command_result: Mutex::new(None),
                merge_error: Mutex::new(None),
                merge_result: Mutex::new(crate::commands::gh::WatchWebPrMergeResult::Merged),
                interrupt_gate: Mutex::new(None),
                turn_statuses: Mutex::new(vec![
                    Some(TurnStatus::Busy { since: 1 }),
                    Some(TurnStatus::Idle),
                ]),
                escape_times: Mutex::new(Vec::new()),
                after_escape: Mutex::new(None),
            }
        }
    }

    impl FakeRuntime {
        fn finish_status_check(&self, session: &mut Session) {
            if *self.include_pending_permission_request.lock().unwrap() {
                session
                    .pending_permission_agent_ids
                    .insert("fixture-permission".to_string());
            }
            self.pending_status_checks.notify_one();
        }
    }

    impl ActionRuntime for FakeRuntime {
        fn include_pending_status(&self, session: &mut Session) {
            if let Some(tasks_root) = self.tasks_root.lock().unwrap().as_deref() {
                crate::commands::agent::session_status::include_pending_status_in_with_cleanup(
                    session, tasks_root, true,
                );
            }
            self.finish_status_check(session);
        }

        fn include_restart_blocking_status(&self, session: &mut Session) {
            if let Some(tasks_root) = self.tasks_root.lock().unwrap().as_deref() {
                crate::commands::agent::session_status::include_restart_blocking_status_in(
                    session, tasks_root,
                );
            }
            self.finish_status_check(session);
        }

        fn codex_thread_is_idle(&self, _session_id: &str) -> bool {
            *self.codex_idle.lock().unwrap()
        }

        fn codex_running_turn(
            &self,
            _thread_id: &str,
        ) -> crate::commands::agent::codex_steer::RunningTurn {
            self.codex_turns
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(crate::commands::agent::codex_steer::RunningTurn::Idle)
        }

        fn resume_session(&self, session: &Session) -> Result<Option<String>> {
            self.calls.lock().unwrap().push(json!({
                "kind": "resume",
                "sessionId": session.session_id,
                "status": session.status,
            }));
            Ok((session.status == SessionStatus::Ended).then(|| "%18".to_string()))
        }

        fn retry_resume(
            &self,
            session: &Session,
            check_generation: &mut dyn FnMut() -> std::result::Result<
                bool,
                super::resume::RetryResumeError,
            >,
        ) -> std::result::Result<super::resume::RetryResumeOutcome, super::resume::RetryResumeError>
        {
            if !*self.retry_resume_matches_pane.lock().unwrap() {
                return Ok(super::resume::RetryResumeOutcome::PaneMismatch);
            }
            let before_generation_check = self
                .retry_resume_before_generation_check
                .lock()
                .unwrap()
                .take();
            if let Some(before_generation_check) = before_generation_check {
                before_generation_check();
            }
            if !check_generation()? {
                return Ok(super::resume::RetryResumeOutcome::StartupChanged);
            }
            self.calls.lock().unwrap().push(json!({
                "kind": "retry-resume",
                "sessionId": session.session_id,
                "status": session.status,
            }));
            Ok(super::resume::RetryResumeOutcome::Retried)
        }

        fn send_message(&self, session: &Session, content: &str) -> Result<Option<u32>> {
            self.calls.lock().unwrap().push(json!({
                "kind": "message",
                "sessionId": session.session_id,
                "content": content,
            }));
            if let Some(after_message) = self.after_message.lock().unwrap().take() {
                after_message();
            }
            if let Some((started, release)) = self.message_gate.lock().unwrap().take() {
                let _ = started.send(());
                let _ = release.blocking_recv();
            }
            if let Some(error) = self.codex_failures.lock().unwrap().pop_front() {
                return Err(error.into());
            }
            if let Some(message) = self.message_error.lock().unwrap().clone() {
                return Err(anyhow::anyhow!(message));
            }
            if let Some(sessions_dir) = self.sessions_dir.lock().unwrap().clone()
                && let Err(error) =
                    store::update_session_in(&sessions_dir, &session.session_id, |stored_session| {
                        stored_session.updated_at = Utc::now();
                        true
                    })
            {
                tracing::warn!(
                    session_id = %session.session_id,
                    error = %error,
                    "fake peer delivery could not update the session timestamp"
                );
            }
            Ok((session.engine == Engine::Claude).then_some(4242))
        }

        fn execute_command(
            &self,
            cwd: &std::path::Path,
            command: &str,
            timeout: Option<std::time::Duration>,
            control: &std::sync::Arc<super::CommandControl>,
        ) -> Result<CommandResult> {
            if *self.real_shell.lock().unwrap() {
                let mut process = std::process::Command::new("sh");
                process.args(["-c", command]).current_dir(cwd);
                return super::bang_commands::run_command(process, timeout, control);
            }
            self.calls.lock().unwrap().push(json!({
                "kind": "execute-command",
                "cwd": cwd,
                "command": command,
                "timeoutSeconds": timeout.map(|timeout| timeout.as_secs()),
            }));
            // Taken on its own line so that another command can run while this one is held.
            let gate = self.command_gate.lock().unwrap().take();
            if let Some((started, release)) = gate {
                let _ = started.send(());
                let _ = release.blocking_recv();
            }
            Ok(self
                .command_result
                .lock()
                .unwrap()
                .clone()
                .unwrap_or(CommandResult {
                    exit_code: 0,
                    output: "fixture output".to_string(),
                    timed_out: false,
                }))
        }

        fn rewind_session(
            &self,
            _sessions_dir: &Path,
            session: &Session,
            message_id: &str,
            mode: super::super::rewind::RewindMode,
        ) -> Result<String> {
            self.calls.lock().unwrap().push(json!({
                "kind": "rewind",
                "sessionId": session.session_id,
                "messageId": message_id,
                "mode": format!("{mode:?}"),
            }));
            if *self.rewind_not_available.lock().unwrap() {
                return Err(super::super::rewind::SessionNotRewindableError.into());
            }
            Ok("fixture-fork-session".to_string())
        }

        fn restart_session(&self, _sessions_dir: &Path, session: &Session) -> Result<()> {
            self.calls.lock().unwrap().push(json!({
                "kind": "restart",
                "sessionId": session.session_id,
                "engine": session.engine,
            }));
            self.restart_notifications.notify_one();
            if *self.restart_agent_not_running.lock().unwrap() {
                return Err(super::super::session_restart::AgentNotRunningError.into());
            }
            let session_error = self
                .restart_errors_by_session
                .lock()
                .unwrap()
                .get(&session.session_id)
                .cloned();
            if let Some(error) =
                session_error.or_else(|| self.restart_error.lock().unwrap().clone())
            {
                if let Some(sessions_dir) = self.sessions_dir.lock().unwrap().clone() {
                    store::update_session_in(&sessions_dir, &session.session_id, |stored| {
                        stored.status = SessionStatus::Paused;
                        true
                    })?;
                }
                return Err(anyhow::anyhow!(error));
            }
            Ok(())
        }

        fn restart_session_when_idle(
            &self,
            sessions_dir: &Path,
            session: &Session,
        ) -> Result<bool> {
            let mut effective_session = session.clone();
            self.include_restart_blocking_status(&mut effective_session);
            let codex_idle = effective_session.status == SessionStatus::Paused
                || effective_session.engine != Engine::Codex
                || self.codex_thread_is_idle(&effective_session.session_id);
            if !super::restart_when_idle::should_restart_when_idle(&effective_session, codex_idle) {
                return Ok(false);
            }
            self.restart_session(sessions_dir, &effective_session)?;
            Ok(true)
        }

        fn pane_current_command(&self, tmux_info: &TmuxInfo) -> Option<String> {
            self.calls.lock().unwrap().push(json!({
                "kind": "pane-command",
                "paneId": tmux_info.pane_id,
                "socketPath": tmux_info.socket_path,
            }));
            self.pane_command.lock().unwrap().clone()
        }

        fn capture_pane(&self, tmux_info: &TmuxInfo) -> Result<String> {
            self.calls.lock().unwrap().push(json!({
                "kind": "pane-snapshot",
                "paneId": tmux_info.pane_id,
                "socketPath": tmux_info.socket_path,
            }));
            if let Some(error) = self.pane_snapshot_error.lock().unwrap().clone() {
                return Err(anyhow::anyhow!(error));
            }
            self.pane_snapshot
                .lock()
                .unwrap()
                .clone()
                .ok_or_else(|| anyhow::anyhow!("pane snapshot is not configured"))
        }

        fn pane_location(&self, tmux_info: &TmuxInfo) -> Option<String> {
            self.calls.lock().unwrap().push(json!({
                "kind": "pane-location",
                "paneId": tmux_info.pane_id,
                "socketPath": tmux_info.socket_path,
            }));
            self.pane_location.lock().unwrap().clone()
        }

        fn send_claude_escape_if_agent_is_running(
            &self,
            tmux_info: &TmuxInfo,
            current_command: &str,
        ) -> Result<bool> {
            let keys = ["Escape"];
            let pane_has_agent_process = *self.pane_has_agent_process.lock().unwrap();
            let pane_command_matches = *self.pane_command_matches.lock().unwrap();
            self.calls.lock().unwrap().push(json!({
                "kind": "guarded-keys",
                "paneId": tmux_info.pane_id,
                "engine": Engine::Claude,
                "currentCommand": current_command,
                "keys": &keys,
                "paneHasAgentProcess": pane_has_agent_process,
                "paneCommandMatches": pane_command_matches,
            }));
            if !pane_has_agent_process || !pane_command_matches {
                return Ok(false);
            }
            self.calls.lock().unwrap().push(json!({
                "kind": "keys",
                "paneId": tmux_info.pane_id,
                "socketPath": tmux_info.socket_path,
                "keys": keys,
            }));
            self.escape_times
                .lock()
                .unwrap()
                .push(tokio::time::Instant::now());
            if let Some(after_escape) = self.after_escape.lock().unwrap().take() {
                after_escape();
            }
            if let Some((started, release)) = self.interrupt_gate.lock().unwrap().take() {
                let _ = started.send(());
                let _ = release.blocking_recv();
            }
            Ok(true)
        }

        fn claude_turn_status(&self, _session_id: &str) -> Option<TurnStatus> {
            let sent = self.escape_times.lock().unwrap().len();
            let statuses = self.turn_statuses.lock().unwrap();
            statuses.get(sent).or(statuses.last()).copied().flatten()
        }

        fn interrupt_codex(&self, thread_id: &str) -> Result<()> {
            self.calls.lock().unwrap().push(json!({
                "kind": "codex-interrupt",
                "threadId": thread_id,
            }));
            if let Some(message) = self.codex_interrupt_error.lock().unwrap().clone() {
                return Err(anyhow::anyhow!(message));
            }
            Ok(())
        }

        fn codex_deliveries(&self) -> &CodexDeliveries {
            &self.codex_deliveries
        }

        fn focus(&self, tmux_info: &TmuxInfo) -> Result<()> {
            self.calls.lock().unwrap().push(json!({
                "kind": "focus",
                "paneId": tmux_info.pane_id,
                "socketPath": tmux_info.socket_path,
            }));
            Ok(())
        }

        fn sync_read_status(&self, pane_id: &str, _sessions_dir: &Path) {
            self.calls.lock().unwrap().push(json!({
                "kind": "sync-read-status",
                "paneId": pane_id,
            }));
        }

        fn close_session<'a>(
            &'a self,
            session: &'a Session,
            keep_worktree: bool,
            stop_and_close: bool,
            close_children: Option<bool>,
            discard: Option<crate::shared::worktree_delete::discard::ConfirmedDiscards>,
        ) -> Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
            let close_error = self.close_error.lock().unwrap().clone();
            let sessions_dir = self.sessions_dir.lock().unwrap().clone();
            let session_id = session.session_id.clone();
            let mut call = json!({
                "kind": "close",
                "sessionId": session.session_id,
                "keepWorktree": keep_worktree,
                "stopAndClose": stop_and_close,
            });
            if let Some(close_children) = close_children {
                call["closeChildren"] = json!(close_children);
            }
            if let Some(discard) = discard {
                call["discard"] = serde_json::to_value(discard).unwrap();
            }
            self.calls.lock().unwrap().push(call);
            Box::pin(async move {
                if let Some(error) = close_error {
                    return Err(match error {
                        FakeCloseFailure::DirtyWorktree => {
                            anyhow::Error::new(crate::shared::worktree::DirtyWorktreeError::new(
                                PathBuf::from("/fictional/worktree"),
                            ))
                        }
                        FakeCloseFailure::ActiveProcesses => anyhow::Error::new(
                            crate::shared::cleanup::WorktreeProcessGuardError::ActiveProcesses {
                                worktree_path: PathBuf::from("/fictional/worktree"),
                                process_list: "23456 (fictional-worker)".to_string(),
                                processes: vec![crate::infra::process::ProcessInPath {
                                    pid: 23456,
                                    comm: "fictional-worker".to_string(),
                                }],
                            },
                        ),
                        FakeCloseFailure::UnmergedWorktree => anyhow::Error::new(
                            crate::shared::worktree_delete::UnmergedWorktreeError::new(
                                "sample-branch",
                                "not merged",
                            ),
                        ),
                        FakeCloseFailure::DiscardMismatch => anyhow::Error::new(
                            crate::shared::worktree_delete::discard::DiscardMismatchError::new(
                                crate::shared::worktree_delete::discard::DiscardVerificationError::TargetChanged,
                            ),
                        ),
                        FakeCloseFailure::Operation(error) => anyhow::anyhow!(error),
                    });
                }
                if let Some(sessions_dir) = sessions_dir {
                    store::update_session_in(&sessions_dir, &session_id, |stored| {
                        stored.status = SessionStatus::Ended;
                        true
                    })?;
                }
                Ok(())
            })
        }

        fn merge_pull_request<'a>(
            &'a self,
            owner: &'a str,
            repo: &'a str,
            pr_number: u64,
            expected_head_sha: &'a str,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<crate::commands::gh::WatchWebPrMergeResult>> + Send + 'a,
            >,
        > {
            self.calls.lock().unwrap().push(json!({
                "kind": "merge-pull-request",
                "owner": owner,
                "repo": repo,
                "number": pr_number,
                "expectedHeadSha": expected_head_sha,
            }));
            let error = self.merge_error.lock().unwrap().clone();
            let result = self.merge_result.lock().unwrap().clone();
            Box::pin(async move {
                if let Some(error) = error {
                    return Err(anyhow::anyhow!(error));
                }
                Ok(result)
            })
        }
    }

    pub(super) struct ActionContext {
        pub(super) temp_dir: TempDir,
        pub(super) runtime: Arc<FakeRuntime>,
        pub(super) resume_updates: super::super::EnrichmentUpdates,
        process_is_alive: Arc<Mutex<bool>>,
        current_peer_pid: Arc<Mutex<Option<u32>>>,
        pub(super) session_action_locks: SessionActionLocks,
        pub(super) session_tasks: super::session_task::SessionTaskState,
        pub(super) repo_identity: Option<(String, String)>,
        pub(super) command_runs: CommandRuns,
        pub(super) restart_shutdown: Option<tokio::sync::watch::Receiver<bool>>,
        pub(super) restart_all_liveness_values:
            Arc<Mutex<std::collections::HashMap<String, super::restart_all::AgentLiveness>>>,
    }

    impl ActionContext {
        fn process_resolvers(&self) -> (ProcessLiveness, CurrentPeerPidResolver) {
            let is_alive = self.process_is_alive.clone();
            let current_peer_pid = self.current_peer_pid.clone();
            (
                Arc::new(move |_| *is_alive.lock().unwrap()),
                Arc::new(move |_| *current_peer_pid.lock().unwrap()),
            )
        }

        fn router(&self) -> Router {
            self.router_with_pull_request_cache(SessionEnrichmentCache::new(
                self.resume_updates.clone(),
            ))
        }

        fn router_with_pull_request_cache(
            &self,
            pull_request_cache: SessionEnrichmentCache,
        ) -> Router {
            self.router_with_loaders_and_cache(empty_message_loaders(), pull_request_cache)
                .0
        }

        fn router_with_proposal_answer_locks(&self) -> (Router, ProposalAnswerLocks) {
            self.router_with_loaders_and_proposal_answer_locks(empty_message_loaders())
        }

        fn router_with_vibe_config(
            &self,
            vibe_config: impl Fn() -> Config + Send + Sync + 'static,
        ) -> Router {
            self.router_with_vibe_context(vibe_config, |_| {
                Some(("fixture-owner".to_string(), "fixture-repo".to_string()))
            })
        }

        fn router_with_vibe_context(
            &self,
            vibe_config: impl Fn() -> Config + Send + Sync + 'static,
            repo_identity: impl Fn(&Path) -> Option<(String, String)> + Send + Sync + 'static,
        ) -> Router {
            let (process_is_alive, current_peer_pid) = self.process_resolvers();
            router_with_state(ActionState {
                read_store: store::WatchWebReadStore::open(&self.temp_dir.path().join("sessions")),
                sessions_dir: Some(self.temp_dir.path().join("sessions")),
                read_store: store::WatchWebReadStore::open(&self.temp_dir.path().join("sessions")),
                attachment_dir: Some(self.temp_dir.path().join("attachments")),
                runtime: self.runtime.clone(),
                pull_request_cache: SessionEnrichmentCache::new(self.resume_updates.clone()),
                close_checks_inspector: test_close_checks_inspector(),
                vibe_config: Arc::new(vibe_config),
                repo_identity: Arc::new(repo_identity),
                proposal_answer_locks: ProposalAnswerLocks::default(),
                permission_denied_locks: PermissionDeniedLocks::default(),
                command_runs: self.command_runs.clone(),
                interrupt_locks: InterruptLocks::default(),
                resume_locks: KeyedMutexRegistry::default(),
                session_action_locks: self.session_action_locks.clone(),
                session_tasks: self.session_tasks.clone(),
                resume_pending: super::resume::PendingSessionResumes::new(
                    self.resume_updates.clone(),
                ),
                restart_retries: RestartWhenIdleRetryScheduler::default(),
                restart_shutdown: self.restart_shutdown.clone(),
                process_is_alive,
                current_peer_pid,
                restart_all_liveness: super::restart_all::fake_inspector(
                    self.restart_all_liveness_values.clone(),
                ),
                restart_all_when_idle_lock: Arc::new(tokio::sync::Mutex::new(())),
                message_loaders: empty_message_loaders(),
            })
        }

        fn router_with_permission_denied_locks(&self) -> (Router, PermissionDeniedLocks) {
            let permission_denied_locks = PermissionDeniedLocks::default();
            let (process_is_alive, current_peer_pid) = self.process_resolvers();
            let router = router_with_state(ActionState {
                read_store: store::WatchWebReadStore::open(&self.temp_dir.path().join("sessions")),
                sessions_dir: Some(self.temp_dir.path().join("sessions")),
                read_store: store::WatchWebReadStore::open(&self.temp_dir.path().join("sessions")),
                attachment_dir: Some(self.temp_dir.path().join("attachments")),
                runtime: self.runtime.clone(),
                pull_request_cache: SessionEnrichmentCache::new(self.resume_updates.clone()),
                close_checks_inspector: test_close_checks_inspector(),
                vibe_config: Arc::new(Config::default),
                repo_identity: Arc::new(|_| None),
                proposal_answer_locks: ProposalAnswerLocks::default(),
                permission_denied_locks: permission_denied_locks.clone(),
                command_runs: self.command_runs.clone(),
                interrupt_locks: InterruptLocks::default(),
                resume_locks: KeyedMutexRegistry::default(),
                session_action_locks: self.session_action_locks.clone(),
                session_tasks: self.session_tasks.clone(),
                resume_pending: super::resume::PendingSessionResumes::new(
                    self.resume_updates.clone(),
                ),
                restart_retries: RestartWhenIdleRetryScheduler::default(),
                restart_shutdown: self.restart_shutdown.clone(),
                process_is_alive,
                current_peer_pid,
                restart_all_liveness: super::restart_all::fake_inspector(
                    self.restart_all_liveness_values.clone(),
                ),
                restart_all_when_idle_lock: Arc::new(tokio::sync::Mutex::new(())),
                message_loaders: empty_message_loaders(),
            });
            (router, permission_denied_locks)
        }

        fn router_with_loaders_and_proposal_answer_locks(
            &self,
            message_loaders: super::super::messages::RouteLoaders,
        ) -> (Router, ProposalAnswerLocks) {
            self.router_with_loaders_and_cache(
                message_loaders,
                SessionEnrichmentCache::new(self.resume_updates.clone()),
            )
        }

        fn router_with_loaders_and_cache(
            &self,
            message_loaders: super::super::messages::RouteLoaders,
            pull_request_cache: SessionEnrichmentCache,
        ) -> (Router, ProposalAnswerLocks) {
            let proposal_answer_locks = ProposalAnswerLocks::default();
            let repo_identity = self.repo_identity.clone();
            let (process_is_alive, current_peer_pid) = self.process_resolvers();
            let router = router_with_state(ActionState {
                read_store: store::WatchWebReadStore::open(&self.temp_dir.path().join("sessions")),
                sessions_dir: Some(self.temp_dir.path().join("sessions")),
                read_store: store::WatchWebReadStore::open(&self.temp_dir.path().join("sessions")),
                attachment_dir: Some(self.temp_dir.path().join("attachments")),
                runtime: self.runtime.clone(),
                pull_request_cache,
                close_checks_inspector: test_close_checks_inspector(),
                vibe_config: Arc::new(Config::default),
                repo_identity: Arc::new(move |_| repo_identity.clone()),
                proposal_answer_locks: proposal_answer_locks.clone(),
                permission_denied_locks: PermissionDeniedLocks::default(),
                command_runs: self.command_runs.clone(),
                interrupt_locks: InterruptLocks::default(),
                resume_locks: KeyedMutexRegistry::default(),
                session_action_locks: self.session_action_locks.clone(),
                session_tasks: self.session_tasks.clone(),
                resume_pending: super::resume::PendingSessionResumes::new(
                    self.resume_updates.clone(),
                ),
                restart_retries: RestartWhenIdleRetryScheduler::default(),
                restart_shutdown: self.restart_shutdown.clone(),
                process_is_alive,
                current_peer_pid,
                restart_all_liveness: super::restart_all::fake_inspector(
                    self.restart_all_liveness_values.clone(),
                ),
                restart_all_when_idle_lock: Arc::new(tokio::sync::Mutex::new(())),
                message_loaders,
            });
            (router, proposal_answer_locks)
        }

        pub(super) fn save_session(&self, session: &Session) {
            store::save_session_to(&self.temp_dir.path().join("sessions"), session).unwrap();
        }

        fn record_session_start(&self, session: &Session) {
            let sessions_dir = self.temp_dir.path().join("sessions");
            let lock = store::lock_session_for_update(&sessions_dir, &session.session_id).unwrap();
            lock.record_watch_web_session_start(true).unwrap();
            lock.save(session).unwrap();
        }

        fn save_pending_permission_request(
            &self,
            session: &mut Session,
            agent_key: &str,
            request_id: &str,
            tool_name: &str,
        ) {
            self.save_pending_permission_request_with_input(
                session,
                agent_key,
                request_id,
                tool_name,
                &json!({}),
            );
        }

        pub(super) fn save_pending_permission_request_with_input(
            &self,
            session: &mut Session,
            agent_key: &str,
            request_id: &str,
            tool_name: &str,
            tool_input: &Value,
        ) {
            session
                .pending_permission_agent_ids
                .insert(agent_key.to_string());
            session
                .pending_permission_request_ids
                .insert(agent_key.to_string(), request_id.to_string());
            let sessions_dir = self.temp_dir.path().join("sessions");
            let lock = store::lock_session_for_update(&sessions_dir, &session.session_id).unwrap();
            lock.register_permission_request(agent_key, request_id, Some(tool_name), tool_input)
                .unwrap();
            lock.save(session).unwrap();
        }

        pub(super) fn load_session(&self, session_id: &str) -> Session {
            store::load_session_from(&self.temp_dir.path().join("sessions"), session_id)
                .unwrap()
                .unwrap()
        }

        fn set_pane_command(&self, command: Option<&str>) {
            *self.runtime.pane_command.lock().unwrap() = command.map(str::to_string);
        }

        fn set_pane_snapshot(&self, snapshot: &str) {
            *self.runtime.pane_snapshot.lock().unwrap() = Some(snapshot.to_string());
        }

        fn set_pane_location(&self, location: &str) {
            *self.runtime.pane_location.lock().unwrap() = Some(location.to_string());
        }

        fn set_pane_snapshot_error(&self, error: &str) {
            *self.runtime.pane_snapshot_error.lock().unwrap() = Some(error.to_string());
        }

        fn set_pane_has_agent_process(&self, has_agent_process: bool) {
            *self.runtime.pane_has_agent_process.lock().unwrap() = has_agent_process;
        }

        fn set_pane_command_matches(&self, matches: bool) {
            *self.runtime.pane_command_matches.lock().unwrap() = matches;
        }

        pub(super) fn set_message_error(&self, message: &str) {
            *self.runtime.message_error.lock().unwrap() = Some(message.to_string());
        }

        fn set_command_result(&self, result: CommandResult) {
            *self.runtime.command_result.lock().unwrap() = Some(result);
        }

        fn set_rewind_not_available(&self) {
            *self.runtime.rewind_not_available.lock().unwrap() = true;
        }

        fn set_close_unmerged_worktree(&self, value: bool) {
            if value {
                *self.runtime.close_error.lock().unwrap() =
                    Some(FakeCloseFailure::UnmergedWorktree);
            }
        }

        fn set_close_error(&self, error: impl Into<String>) {
            *self.runtime.close_error.lock().unwrap() =
                Some(FakeCloseFailure::Operation(error.into()));
        }

        fn set_close_guard_error(&self, error: FakeCloseFailure) {
            *self.runtime.close_error.lock().unwrap() = Some(error);
        }

        pub(super) fn set_after_message(&self, callback: impl FnOnce() + Send + 'static) {
            *self.runtime.after_message.lock().unwrap() = Some(Box::new(callback));
        }

        fn block_next_message(
            &self,
        ) -> (
            tokio::sync::oneshot::Receiver<()>,
            tokio::sync::oneshot::Sender<()>,
        ) {
            let (started, started_receiver) = tokio::sync::oneshot::channel();
            let (release, release_receiver) = tokio::sync::oneshot::channel();
            *self.runtime.message_gate.lock().unwrap() = Some((started, release_receiver));
            (started_receiver, release)
        }

        fn block_next_command(
            &self,
        ) -> (
            tokio::sync::oneshot::Receiver<()>,
            tokio::sync::oneshot::Sender<()>,
        ) {
            let (started, started_receiver) = tokio::sync::oneshot::channel();
            let (release, release_receiver) = tokio::sync::oneshot::channel();
            *self.runtime.command_gate.lock().unwrap() = Some((started, release_receiver));
            (started_receiver, release)
        }

        fn block_next_interrupt(
            &self,
        ) -> (
            tokio::sync::oneshot::Receiver<()>,
            tokio::sync::oneshot::Sender<()>,
        ) {
            let (started, started_receiver) = tokio::sync::oneshot::channel();
            let (release, release_receiver) = tokio::sync::oneshot::channel();
            *self.runtime.interrupt_gate.lock().unwrap() = Some((started, release_receiver));
            (started_receiver, release)
        }
    }

    #[fixture]
    pub(super) fn action_context() -> ActionContext {
        let temp_dir = TempDir::new().unwrap();
        let runtime = Arc::new(FakeRuntime::default());
        *runtime.sessions_dir.lock().unwrap() = Some(temp_dir.path().join("sessions"));
        ActionContext {
            temp_dir,
            runtime,
            resume_updates: super::super::EnrichmentUpdates::new(),
            process_is_alive: Arc::new(Mutex::new(false)),
            current_peer_pid: Arc::new(Mutex::new(None)),
            session_action_locks: SessionActionLocks::default(),
            session_tasks: Default::default(),
            repo_identity: None,
            command_runs: CommandRuns::default(),
            restart_shutdown: None,
            restart_all_liveness_values: Arc::new(Mutex::new(std::collections::HashMap::new())),
        }
    }

    fn empty_message_loaders() -> super::super::messages::RouteLoaders {
        super::super::messages::RouteLoaders::new(
            |_| Ok(Vec::new()),
            |_| Ok(Vec::new()),
            |_, _| Ok(()),
            |_| Ok(Vec::new()),
        )
    }

    pub(super) fn session(session_id: &str) -> Session {
        Session {
            launch_id: None,
            session_id: session_id.to_string(),
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: BTreeSet::new(),
            cwd: PathBuf::from("."),
            transcript_path: None,
            tty: None,
            tmux_info: Some(TmuxInfo {
                session_name: "fixture".to_string(),
                window_name: "fixture".to_string(),
                window_index: 0,
                pane_id: "%4".to_string(),
                socket_path: Some("/tmp/example-tmux.sock".to_string()),
            }),
            status: SessionStatus::WaitingInput,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
            status_after_permission: None,
            pending_permission_request_ids: BTreeMap::new(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    async fn response_snapshot(response: Response<Body>, context: &ActionContext) -> Value {
        response_snapshot_with_startup_at(response, context).await.0
    }

    async fn response_snapshot_with_startup_at(
        response: Response<Body>,
        context: &ActionContext,
    ) -> (Value, Option<String>) {
        let status = response.status().as_u16();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let mut calls = context.runtime.calls.lock().unwrap().clone();
        for call in &mut calls {
            let Some(content) = call.get("content").and_then(Value::as_str) else {
                continue;
            };
            let content =
                if let Some(marker_start) = content.rfind("<!-- armyknife-queued-prompt-id:") {
                    content[..marker_start]
                        .strip_suffix('\n')
                        .unwrap_or(&content[..marker_start])
                } else {
                    content
                };
            let Some((marker, _)) = content.split_once('\n') else {
                call["content"] = Value::String(content.to_owned());
                continue;
            };
            if marker.starts_with("⟦armyknife-user:")
                && marker.ends_with('⟧')
                && let Some(body) =
                    crate::commands::agent::watch_web_user_marker::strip_message(marker, content)
            {
                call["content"] = Value::String(body.to_owned());
            } else {
                call["content"] = Value::String(content.to_owned());
            }
        }
        let mut body = serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null);
        let startup_at = body
            .get("startupAt")
            .and_then(Value::as_str)
            .map(|timestamp| {
                chrono::DateTime::parse_from_rfc3339(timestamp).expect("startupAt uses RFC 3339");
                timestamp.to_string()
            });
        if let Some(queued_prompt_id) = body.get_mut("queuedPromptId") {
            *queued_prompt_id = Value::String("<message-id>".to_string());
        }
        if let Some(startup_at) = body.get_mut("startupAt") {
            *startup_at = Value::String("<startup-at>".to_string());
        }
        (
            json!({
                "status": status,
                "body": body,
                "calls": calls,
            }),
            startup_at,
        )
    }

    fn normalized_queued_prompts(
        context: &ActionContext,
        session_id: &str,
        attachment_path: Option<&str>,
    ) -> Value {
        let sessions_dir = context.temp_dir.path().join("sessions");
        let prompts = store::watch_web_queued_prompts_from(&sessions_dir, session_id).unwrap();
        Value::Array(
            prompts
                .into_iter()
                .map(|prompt| {
                    let content = attachment_path.map_or(prompt.content.clone(), |path| {
                        prompt.content.replace(path, "<attachment-path>")
                    });
                    json!({
                        "id": "<prompt-id>",
                        "content": content,
                        "sentAt": "<sent-at>",
                    })
                })
                .collect(),
        )
    }

    fn post(uri: &str, body: Value) -> Request<Body> {
        Request::builder()
            .method("POST")
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&body).unwrap()))
            .unwrap()
    }

    fn post_empty(uri: &str) -> Request<Body> {
        Request::builder()
            .method("POST")
            .uri(uri)
            .body(Body::empty())
            .unwrap()
    }

    fn normalize_session(mut session: Session) -> Value {
        let timestamp = Utc.timestamp_opt(1, 0).single().unwrap();
        if session.read_at.is_some() {
            session.read_at = Some(timestamp);
        }
        if session.archived_at.is_some() {
            session.archived_at = Some(timestamp);
        }
        serde_json::to_value(session).unwrap()
    }

    fn question_request_input() -> Value {
        json!({
            "questions": [
                {
                    "question": "Which formats?",
                    "header": "Format",
                    "multiSelect": true,
                    "options": [{ "label": "Markdown" }, { "label": "Plain text" }],
                },
                {
                    "question": "Include examples?",
                    "header": "Examples",
                    "multiSelect": false,
                    "options": [{ "label": "Yes" }, { "label": "No" }],
                },
            ],
        })
    }

    fn question_answers() -> Value {
        json!({
            "Which formats?": "Markdown, Plain text",
            "Include examples?": "Yes",
        })
    }

    #[rstest]
    #[case::stopped(SessionStatus::Stopped)]
    #[case::paused(SessionStatus::Paused)]
    #[tokio::test]
    async fn rewind_dispatches_the_selected_user_message(
        #[case] status: SessionStatus,
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        session.status = status;
        action_context.save_session(&session);

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/rewind",
                json!({
                    "messageId": "fixture-user-message",
                    "mode": "conversation"
                }),
            ))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "sessionId": "fixture-fork-session" },
                "calls": [{
                    "kind": "rewind",
                    "sessionId": "sample-session",
                    "messageId": "fixture-user-message",
                    "mode": "Conversation",
                }],
            }),
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running, false, false)]
    #[case::waiting_input(SessionStatus::WaitingInput, false, false)]
    #[case::ended(SessionStatus::Ended, false, false)]
    #[case::stopped_during_sweep(SessionStatus::Stopped, true, false)]
    #[case::stopped_with_pending_task(SessionStatus::Stopped, false, true)]
    #[tokio::test]
    async fn rewind_rejects_a_non_rewindable_session(
        #[case] status: SessionStatus,
        #[case] sweep_signaled: bool,
        #[case] has_pending_bg_task: bool,
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        session.status = status;
        session.sweep_signaled = sweep_signaled;
        if has_pending_bg_task {
            session
                .pending_bg_task_ids
                .insert("fixture-task".to_string());
        }
        action_context.save_session(&session);

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/rewind",
                json!({
                    "messageId": "fixture-user-message",
                    "mode": "conversation"
                }),
            ))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": { "error": "session cannot be rewound" },
                "calls": [],
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn rewind_returns_conflict_when_session_becomes_unavailable(
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        session.status = SessionStatus::Stopped;
        action_context.save_session(&session);
        action_context.set_rewind_not_available();

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/rewind",
                json!({
                    "messageId": "fixture-user-message",
                    "mode": "conversation"
                }),
            ))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": { "error": "session cannot be rewound" },
                "calls": [{
                    "kind": "rewind",
                    "sessionId": "sample-session",
                    "messageId": "fixture-user-message",
                    "mode": "Conversation",
                }],
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn codex_rewind_rejects_code_modes(action_context: ActionContext) {
        let mut session = session("sample-session");
        session.engine = Engine::Codex;
        session.status = SessionStatus::Stopped;
        action_context.save_session(&session);

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/rewind",
                json!({
                    "messageId": "fixture-turn-id",
                    "mode": "code"
                }),
            ))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": { "error": "Codex only supports conversation rewind" },
                "calls": [],
            }),
        );
    }

    #[rstest]
    #[case::main_thread("main", "question-request-main")]
    #[case::subagent("fixture-agent-id", "question-request-subagent")]
    #[tokio::test]
    async fn answer_question_writes_all_answers_for_the_matching_request(
        #[case] agent_key: &str,
        #[case] request_id: &str,
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        action_context.save_pending_permission_request_with_input(
            &mut session,
            agent_key,
            request_id,
            "AskUserQuestion",
            &question_request_input(),
        );

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/answer",
                json!({ "requestId": request_id, "answers": question_answers() }),
            ))
            .await
            .unwrap();
        let mut waiter =
            store::PermissionRequestWaiter::open(&action_context.temp_dir.path().join("sessions"))
                .unwrap();

        assert_eq!(
            (
                response_snapshot(response, &action_context).await,
                waiter
                    .poll("sample-session", agent_key, request_id)
                    .unwrap(),
            ),
            (
                json!({
                    "status": StatusCode::OK.as_u16(),
                    "body": { "ok": true },
                    "calls": [],
                }),
                store::PermissionRequestWait::Decision {
                    tool_name: Some("AskUserQuestion".to_string()),
                    decision: store::PermissionRequestDecision::Allow,
                    tool_input: question_request_input(),
                    answers: Some(question_answers()),
                },
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn answer_question_accepts_freeform_answers(action_context: ActionContext) {
        let mut session = session("sample-session");
        action_context.save_pending_permission_request_with_input(
            &mut session,
            MAIN_THREAD_AGENT_KEY,
            "question-request-main",
            "AskUserQuestion",
            &question_request_input(),
        );
        let answers = json!({
            "Which formats?": "Use a compact format, with a fictional label",
            "Include examples?": "Give one example per section",
        });

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/answer",
                json!({ "requestId": "question-request-main", "answers": answers }),
            ))
            .await
            .unwrap();
        let mut waiter =
            store::PermissionRequestWaiter::open(&action_context.temp_dir.path().join("sessions"))
                .unwrap();

        assert_eq!(
            (
                response_snapshot(response, &action_context).await,
                waiter
                    .poll(
                        "sample-session",
                        MAIN_THREAD_AGENT_KEY,
                        "question-request-main"
                    )
                    .unwrap(),
            ),
            (
                json!({
                    "status": StatusCode::OK.as_u16(),
                    "body": { "ok": true },
                    "calls": [],
                }),
                store::PermissionRequestWait::Decision {
                    tool_name: Some("AskUserQuestion".to_string()),
                    decision: store::PermissionRequestDecision::Allow,
                    tool_input: question_request_input(),
                    answers: Some(answers),
                },
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn answer_question_accepts_duplicate_question_texts(action_context: ActionContext) {
        let mut session = session("sample-session");
        let request_id = "question-request-duplicate-text";
        let tool_input = json!({
            "questions": [
                {
                    "question": "Which sections should be included?",
                    "options": [{ "label": "Overview" }, { "label": "Details" }],
                },
                {
                    "question": "Which sections should be included?",
                    "options": [{ "label": "Overview" }, { "label": "Details" }],
                },
            ],
        });
        let answers = json!({
            "Which sections should be included?": "Overview, Details",
        });
        action_context.save_pending_permission_request_with_input(
            &mut session,
            MAIN_THREAD_AGENT_KEY,
            request_id,
            "AskUserQuestion",
            &tool_input,
        );

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/answer",
                json!({ "requestId": request_id, "answers": answers }),
            ))
            .await
            .unwrap();
        let mut waiter =
            store::PermissionRequestWaiter::open(&action_context.temp_dir.path().join("sessions"))
                .unwrap();

        assert_eq!(
            (
                response_snapshot(response, &action_context).await,
                waiter
                    .poll("sample-session", MAIN_THREAD_AGENT_KEY, request_id)
                    .unwrap(),
            ),
            (
                json!({
                    "status": StatusCode::OK.as_u16(),
                    "body": { "ok": true },
                    "calls": [],
                }),
                store::PermissionRequestWait::Decision {
                    tool_name: Some("AskUserQuestion".to_string()),
                    decision: store::PermissionRequestDecision::Allow,
                    tool_input,
                    answers: Some(answers),
                },
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn skipping_a_question_denies_without_interrupting_the_turn(
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        action_context.save_pending_permission_request_with_input(
            &mut session,
            MAIN_THREAD_AGENT_KEY,
            "question-request-main",
            "AskUserQuestion",
            &question_request_input(),
        );

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/answer",
                json!({ "requestId": "question-request-main", "skip": true }),
            ))
            .await
            .unwrap();
        let mut waiter =
            store::PermissionRequestWaiter::open(&action_context.temp_dir.path().join("sessions"))
                .unwrap();

        assert_eq!(
            (
                response_snapshot(response, &action_context).await,
                waiter
                    .poll(
                        "sample-session",
                        MAIN_THREAD_AGENT_KEY,
                        "question-request-main"
                    )
                    .unwrap(),
            ),
            (
                json!({
                    "status": StatusCode::OK.as_u16(),
                    "body": { "ok": true },
                    "calls": [],
                }),
                store::PermissionRequestWait::Decision {
                    tool_name: Some("AskUserQuestion".to_string()),
                    decision: store::PermissionRequestDecision::Deny {
                        message: "The user skipped this question in watch-web.".to_string(),
                        interrupt: false,
                    },
                    tool_input: question_request_input(),
                    answers: None,
                },
            ),
        );
    }

    #[rstest]
    #[case::request_id_missing(json!({}), "requestId is required")]
    #[case::answers_missing(
        json!({ "requestId": "question-request-main" }),
        "answers are required unless skipping",
    )]
    #[case::skip_with_answers(
        json!({ "requestId": "question-request-main", "skip": true, "answers": {} }),
        "answers cannot be provided when skipping a question",
    )]
    #[case::incomplete_answers(
        json!({ "requestId": "question-request-main", "answers": { "Which formats?": "Markdown" } }),
        "an answer is required for every question",
    )]
    #[tokio::test]
    async fn answer_question_rejects_incomplete_requests(
        #[case] payload: Value,
        #[case] error: &str,
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        action_context.save_pending_permission_request_with_input(
            &mut session,
            MAIN_THREAD_AGENT_KEY,
            "question-request-main",
            "AskUserQuestion",
            &question_request_input(),
        );

        let response = action_context
            .router()
            .oneshot(post("/sessions/sample-session/answer", payload))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::BAD_REQUEST.as_u16(),
                "body": { "error": error },
                "calls": [],
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn terminal_resolved_question_request_returns_a_terminal_fallback_conflict(
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        action_context.save_pending_permission_request_with_input(
            &mut session,
            MAIN_THREAD_AGENT_KEY,
            "question-request-main",
            "AskUserQuestion",
            &question_request_input(),
        );
        session.pending_permission_agent_ids.clear();
        session.pending_permission_request_ids.clear();
        action_context.save_session(&session);

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/answer",
                json!({ "requestId": "question-request-main", "answers": question_answers() }),
            ))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": { "error": "question request is no longer pending; answer it in the terminal" },
                "calls": [],
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn expired_question_request_returns_a_terminal_fallback_conflict(
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        session
            .pending_permission_agent_ids
            .insert(MAIN_THREAD_AGENT_KEY.to_string());
        session.pending_permission_request_ids.insert(
            MAIN_THREAD_AGENT_KEY.to_string(),
            "question-request-main".to_string(),
        );
        action_context.save_session(&session);

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/answer",
                json!({ "requestId": "question-request-main", "answers": question_answers() }),
            ))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": { "error": "question request is no longer pending; answer it in the terminal" },
                "calls": [],
            }),
        );
    }

    #[rstest]
    #[case::approve(true, store::PermissionRequestDecision::Allow)]
    #[case::reject(
        false,
        store::PermissionRequestDecision::Deny {
            message: "Rejected from watch-web.".to_string(),
            interrupt: false,
        }
    )]
    #[tokio::test]
    async fn permission_actions_write_the_hook_decision(
        #[case] approved: bool,
        #[case] expected_decision: store::PermissionRequestDecision,
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        action_context.save_pending_permission_request(
            &mut session,
            "main",
            "permission-request-main",
            "Bash",
        );
        let action = if approved { "approve" } else { "reject" };

        let response = action_context
            .router()
            .oneshot(post(
                &format!("/sessions/sample-session/permission/{action}"),
                json!({ "requestId": "permission-request-main" }),
            ))
            .await
            .unwrap();
        let mut waiter =
            store::PermissionRequestWaiter::open(&action_context.temp_dir.path().join("sessions"))
                .unwrap();

        assert_eq!(
            (
                response_snapshot(response, &action_context).await,
                waiter
                    .poll("sample-session", "main", "permission-request-main")
                    .unwrap(),
            ),
            (
                json!({
                    "status": StatusCode::OK.as_u16(),
                    "body": { "ok": true },
                    "calls": [],
                }),
                store::PermissionRequestWait::Decision {
                    tool_name: Some("Bash".to_string()),
                    decision: expected_decision,
                    tool_input: json!({}),
                    answers: None,
                },
            ),
        );
    }

    #[rstest]
    #[case::approve_without_body("approve", None)]
    #[case::approve_without_request_id("approve", Some(json!({})))]
    #[case::approve_with_empty_request_id(
        "approve",
        Some(json!({ "requestId": "" })),
    )]
    #[case::approve_with_whitespace_request_id(
        "approve",
        Some(json!({ "requestId": "   " })),
    )]
    #[case::reject_without_body("reject", None)]
    #[case::reject_without_request_id("reject", Some(json!({})))]
    #[case::reject_with_empty_request_id("reject", Some(json!({ "requestId": "" })))]
    #[case::reject_with_whitespace_request_id("reject", Some(json!({ "requestId": "   " })))]
    #[tokio::test]
    async fn permission_actions_require_a_request_id(
        #[case] action: &str,
        #[case] payload: Option<Value>,
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        action_context.save_pending_permission_request(
            &mut session,
            MAIN_THREAD_AGENT_KEY,
            "permission-request-main",
            "Bash",
        );

        let uri = format!("/sessions/sample-session/permission/{action}");
        let request = payload.map_or_else(|| post_empty(&uri), |payload| post(&uri, payload));
        let response = action_context.router().oneshot(request).await.unwrap();
        let mut waiter =
            store::PermissionRequestWaiter::open(&action_context.temp_dir.path().join("sessions"))
                .unwrap();

        assert_eq!(
            (
                response_snapshot(response, &action_context).await,
                waiter
                    .poll(
                        "sample-session",
                        MAIN_THREAD_AGENT_KEY,
                        "permission-request-main",
                    )
                    .unwrap(),
            ),
            (
                json!({
                    "status": StatusCode::BAD_REQUEST.as_u16(),
                    "body": { "error": "requestId is required" },
                    "calls": [],
                }),
                store::PermissionRequestWait::Pending,
            ),
        );
    }

    #[tokio::test]
    async fn permission_capability_is_enabled_for_a_subagent_only_request() {
        let action_context = action_context();
        let mut session = session("sample-session");
        session.tmux_info = None;
        action_context.save_pending_permission_request_with_input(
            &mut session,
            "agent-fixture",
            "permission-request-subagent",
            "AskUserQuestion",
            &question_request_input(),
        );

        let response = action_context
            .router()
            .oneshot(
                Request::builder()
                    .uri("/sessions/sample-session/actions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "message": true,
                    "answerQuestion": true,
                    "resume": false,
                    "permission": { "approve": true, "reject": true },
                    "interrupt": false,
                    "openInTerminal": false,
                    "rewind": false,
                },
                "calls": [],
            }),
        );
    }

    #[tokio::test]
    async fn permission_action_resolves_only_the_requested_subagent() {
        let action_context = action_context();
        let mut session = session("sample-session");
        action_context.save_pending_permission_request(
            &mut session,
            "main",
            "permission-request-main",
            "Bash",
        );
        action_context.save_pending_permission_request(
            &mut session,
            "agent-fixture-a",
            "permission-request-a",
            "Write",
        );
        action_context.save_pending_permission_request(
            &mut session,
            "agent-fixture-b",
            "permission-request-b",
            "Bash",
        );

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/permission/reject",
                json!({ "requestId": "permission-request-b" }),
            ))
            .await
            .unwrap();
        let sessions_dir = action_context.temp_dir.path().join("sessions");
        let mut waiter = store::PermissionRequestWaiter::open(&sessions_dir).unwrap();

        assert_eq!(
            (
                response_snapshot(response, &action_context).await,
                waiter
                    .poll("sample-session", "agent-fixture-b", "permission-request-b")
                    .unwrap(),
                normalize_permission_request_timestamp(
                    store::permission_request_data(
                        &sessions_dir,
                        "sample-session",
                        "permission-request-main",
                    )
                    .unwrap()
                ),
                normalize_permission_request_timestamp(
                    store::permission_request_data(
                        &sessions_dir,
                        "sample-session",
                        "permission-request-a",
                    )
                    .unwrap()
                ),
            ),
            (
                json!({
                    "status": StatusCode::OK.as_u16(),
                    "body": { "ok": true },
                    "calls": [],
                }),
                store::PermissionRequestWait::Decision {
                    tool_name: Some("Bash".to_string()),
                    decision: store::PermissionRequestDecision::Deny {
                        message: "Rejected from watch-web.".to_string(),
                        interrupt: false,
                    },
                    tool_input: json!({}),
                    answers: None,
                },
                Some(store::PermissionRequestData {
                    tool_name: Some("Bash".to_string()),
                    tool_input: json!({}),
                    pending: true,
                    requested_at: Some(Utc.timestamp_opt(0, 0).unwrap()),
                }),
                Some(store::PermissionRequestData {
                    tool_name: Some("Write".to_string()),
                    tool_input: json!({}),
                    pending: true,
                    requested_at: Some(Utc.timestamp_opt(0, 0).unwrap()),
                }),
            ),
        );
    }

    #[tokio::test]
    async fn permission_action_after_hook_auto_deny_returns_conflict() {
        let action_context = action_context();
        let mut session = session("sample-session");
        action_context.save_pending_permission_request(
            &mut session,
            "main",
            "permission-request-main",
            "Bash",
        );
        let mut waiter =
            store::PermissionRequestWaiter::open(&action_context.temp_dir.path().join("sessions"))
                .unwrap();
        waiter
            .expire_with_deny(
                "sample-session",
                "main",
                "permission-request-main",
                "automatic denial fixture",
            )
            .unwrap();

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/permission/approve",
                json!({ "requestId": "permission-request-main" }),
            ))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": {
                    "error": "permission request is no longer pending; answer it in the terminal"
                },
                "calls": [],
            }),
        );
    }

    #[rstest]
    #[case::approve("approve", store::PermissionRequestDecision::Allow)]
    #[case::reject(
        "reject",
        store::PermissionRequestDecision::Deny {
            message: "Rejected from watch-web.".to_string(),
            interrupt: false,
        }
    )]
    #[tokio::test]
    async fn codex_permission_capability_allows_web_decisions(
        #[case] action: &str,
        #[case] expected_decision: store::PermissionRequestDecision,
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        session.engine = Engine::Codex;
        action_context.save_pending_permission_request(
            &mut session,
            MAIN_THREAD_AGENT_KEY,
            "permission-request-main",
            "Bash",
        );
        let app = action_context.router();

        let capabilities = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/sessions/sample-session/actions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let decision = app
            .oneshot(post(
                &format!("/sessions/sample-session/permission/{action}"),
                json!({ "requestId": "permission-request-main" }),
            ))
            .await
            .unwrap();
        let mut waiter =
            store::PermissionRequestWaiter::open(&action_context.temp_dir.path().join("sessions"))
                .unwrap();

        assert_eq!(
            (
                response_snapshot(capabilities, &action_context).await,
                response_snapshot(decision, &action_context).await,
                waiter
                    .poll(
                        "sample-session",
                        MAIN_THREAD_AGENT_KEY,
                        "permission-request-main",
                    )
                    .unwrap(),
            ),
            (
                json!({
                    "status": StatusCode::OK.as_u16(),
                    "body": {
                        "message": true,
                        "answerQuestion": false,
                        "resume": false,
                        "permission": { "approve": true, "reject": true },
                        "interrupt": false,
                        "openInTerminal": true,
                        "rewind": false,
                        "restart": true,
                    },
                    "calls": [],
                }),
                json!({
                    "status": StatusCode::OK.as_u16(),
                    "body": { "ok": true },
                    "calls": [],
                }),
                store::PermissionRequestWait::Decision {
                    tool_name: Some("Bash".to_string()),
                    decision: expected_decision,
                    tool_input: json!({}),
                    answers: None,
                },
            ),
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running, true)]
    #[case::waiting_input(SessionStatus::WaitingInput, false)]
    #[case::stopped(SessionStatus::Stopped, false)]
    #[tokio::test]
    async fn interrupt_capability_is_available_only_while_running(
        #[case] status: SessionStatus,
        #[case] enabled: bool,
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        session.status = status;
        action_context.save_session(&session);

        let response = action_context
            .router()
            .oneshot(
                Request::builder()
                    .uri("/sessions/sample-session/actions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "message": true,
                    "answerQuestion": false,
                    "resume": false,
                    "interrupt": enabled,
                    "openInTerminal": true,
                    "rewind": matches!(status, SessionStatus::Stopped | SessionStatus::Paused),
                    "restart": true,
                },
                "calls": [],
            }),
        );
    }

    #[rstest]
    #[case::running_with_pane(SessionStatus::Running, true, false, false, false)]
    #[case::waiting_input_with_pane(SessionStatus::WaitingInput, true, false, false, false)]
    #[case::stopped_with_pane(SessionStatus::Stopped, true, true, false, false)]
    #[case::paused_with_pane(SessionStatus::Paused, true, true, false, false)]
    #[case::ended_with_pane(SessionStatus::Ended, true, false, false, false)]
    #[case::stopped_without_pane(SessionStatus::Stopped, false, false, false, false)]
    #[case::paused_without_pane(SessionStatus::Paused, false, false, false, false)]
    #[case::waiting_input_without_pane(SessionStatus::WaitingInput, false, false, false, false)]
    #[case::stopped_with_pending_task(SessionStatus::Stopped, true, false, true, false)]
    #[case::stopped_during_sweep(SessionStatus::Stopped, true, false, false, true)]
    #[tokio::test]
    async fn rewind_capability_requires_a_stopped_or_paused_session_with_a_pane(
        #[case] status: SessionStatus,
        #[case] has_pane: bool,
        #[case] rewind_available: bool,
        #[case] has_pending_bg_task: bool,
        #[case] sweep_signaled: bool,
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        session.status = status;
        if has_pending_bg_task {
            session
                .pending_bg_task_ids
                .insert("fixture-task".to_string());
        }
        session.sweep_signaled = sweep_signaled;
        if !has_pane {
            session.tmux_info = None;
        }
        action_context.save_session(&session);

        let response = action_context
            .router()
            .oneshot(
                Request::builder()
                    .uri("/sessions/sample-session/actions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        let can_restart = !matches!(status, SessionStatus::Ended | SessionStatus::Paused)
            && has_pane
            && !sweep_signaled;
        let mut expected = json!({
            "status": StatusCode::OK.as_u16(),
            "body": {
                "message": status != SessionStatus::Ended,
                "answerQuestion": false,
                "resume": matches!(status, SessionStatus::Ended | SessionStatus::Paused)
                    && has_pane,
                "interrupt": status == SessionStatus::Running,
                "openInTerminal": has_pane,
                "rewind": rewind_available,
            },
            "calls": [],
        });
        if can_restart {
            expected["body"]["restart"] = json!(true);
        }
        if status == SessionStatus::Paused && !has_pane {
            expected["body"]["resumeDisabledReason"] = json!("noTmux");
        }
        assert_eq!(response_snapshot(response, &action_context).await, expected);
    }

    #[rstest]
    #[case::working_directory_is_available(true, true, true, None)]
    #[case::working_directory_is_missing(true, false, false, Some("workingDirectoryMissing"))]
    #[case::tmux_is_missing(false, true, false, Some("noTmux"))]
    #[case::tmux_and_working_directory_are_missing(false, false, false, Some("noTmux"))]
    #[tokio::test]
    async fn resume_capability_requires_tmux_and_an_existing_working_directory(
        #[case] has_tmux: bool,
        #[case] has_working_directory: bool,
        #[case] expected_resume: bool,
        #[case] expected_disabled_reason: Option<&str>,
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        session.status = SessionStatus::Ended;
        session.cwd = if has_working_directory {
            action_context.temp_dir.path().to_path_buf()
        } else {
            action_context
                .temp_dir
                .path()
                .join("missing-working-directory")
        };
        if !has_tmux {
            session.tmux_info = None;
        }
        action_context.save_session(&session);

        let response = action_context
            .router()
            .oneshot(
                Request::builder()
                    .uri("/sessions/sample-session/actions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        let mut expected = json!({
            "status": StatusCode::OK.as_u16(),
            "body": {
                "message": false,
                "answerQuestion": false,
                "resume": expected_resume,
                "interrupt": false,
                "openInTerminal": has_tmux,
                "rewind": false,
            },
            "calls": [],
        });
        if let Some(reason) = expected_disabled_reason {
            expected["body"]["resumeDisabledReason"] = json!(reason);
        }
        assert_eq!(response_snapshot(response, &action_context).await, expected);
    }

    #[rstest]
    #[tokio::test]
    async fn mark_read_persists_read_at_for_a_stopped_session(action_context: ActionContext) {
        let mut session = session("sample-session");
        session.status = SessionStatus::Stopped;
        session.tmux_info = None;
        action_context.save_session(&session);

        let response = action_context
            .router()
            .oneshot(post_empty("/sessions/sample-session/read"))
            .await
            .unwrap();
        let stored = action_context.load_session("sample-session");
        let mut expected = session;
        expected.read_at = Some(Utc::now());

        assert_eq!(
            json!({
                "response": response_snapshot(response, &action_context).await,
                "session": normalize_session(stored),
            }),
            json!({
                "response": {
                    "status": StatusCode::OK.as_u16(),
                    "body": { "ok": true },
                    "calls": [],
                },
                "session": normalize_session(expected),
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn mark_read_persists_read_at_for_a_waiting_session(action_context: ActionContext) {
        let mut session = session("sample-session");
        session.status = SessionStatus::WaitingInput;
        action_context.save_session(&session);

        let response = action_context
            .router()
            .oneshot(post_empty("/sessions/sample-session/read"))
            .await
            .unwrap();
        let stored = action_context.load_session("sample-session");
        let mut expected = session;
        expected.read_at = Some(Utc::now());

        assert_eq!(
            json!({
                "response": response_snapshot(response, &action_context).await,
                "session": normalize_session(stored),
            }),
            json!({
                "response": {
                    "status": StatusCode::OK.as_u16(),
                    "body": { "ok": true },
                    "calls": [{ "kind": "sync-read-status", "paneId": "%4" }],
                },
                "session": normalize_session(expected),
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn primary_task_selection_is_persisted_and_publishes_a_revision(
        action_context: ActionContext,
    ) {
        let session = session("sample-session");
        action_context.save_session(&session);
        let sessions_dir = action_context.temp_dir.path().join("sessions");
        let before_revision = store::session_store_revision_from(&sessions_dir).unwrap();

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/primary-task",
                json!({ "taskId": "sample-task" }),
            ))
            .await
            .unwrap();

        assert_eq!(
            (
                response_snapshot(response, &action_context).await,
                store::watch_web_session_states_from(&sessions_dir).unwrap(),
                store::session_store_revision_from(&sessions_dir).unwrap(),
            ),
            (
                json!({
                    "status": StatusCode::OK.as_u16(),
                    "body": { "ok": true },
                    "calls": [],
                }),
                vec![store::WatchWebSessionState {
                    session_id: "sample-session".to_string(),
                    later_until: None,
                    activity_snapshot: None,
                    until_activity: false,
                    blocker_later_disabled: false,
                    until_done_task_id: None,
                    until_done_targets: None,
                    until_done_registered_at: None,
                    is_today: false,
                    is_compacting: false,
                    restart_when_idle: false,
                    primary_task_id: Some("sample-task".to_string()),
                }],
                before_revision + 1,
            ),
        );
    }

    #[rstest]
    #[case::empty("")]
    #[case::whitespace("  ")]
    #[tokio::test]
    async fn primary_task_selection_rejects_empty_task_ids(
        #[case] task_id: &str,
        action_context: ActionContext,
    ) {
        action_context.save_session(&session("sample-session"));

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/primary-task",
                json!({ "taskId": task_id }),
            ))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::BAD_REQUEST.as_u16(),
                "body": { "error": "taskId cannot be empty" },
                "calls": [],
            }),
        );
    }

    #[rstest]
    #[case::claude(Engine::Claude, "claude")]
    #[case::codex(Engine::Codex, "a")]
    #[tokio::test]
    async fn interrupt_uses_engine_specific_strategy(
        #[case] engine: Engine,
        #[case] current_command: &str,
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        session.engine = engine;
        session.status = SessionStatus::Running;
        action_context.save_session(&session);
        let expected_calls = match engine {
            Engine::Claude => {
                action_context.set_pane_command(Some(current_command));
                json!([{
                    "kind": "pane-command",
                    "paneId": "%4",
                    "socketPath": "/tmp/example-tmux.sock",
                }, {
                    "kind": "guarded-keys",
                    "paneId": "%4",
                    "engine": "claude",
                    "currentCommand": current_command,
                    "keys": ["Escape"],
                    "paneHasAgentProcess": true,
                    "paneCommandMatches": true,
                }, {
                    "kind": "keys",
                    "paneId": "%4",
                    "socketPath": "/tmp/example-tmux.sock",
                    "keys": ["Escape"],
                }])
            }
            Engine::Codex => json!([{
                "kind": "codex-interrupt",
                "threadId": "sample-session",
            }]),
        };

        let response = action_context
            .router()
            .oneshot(post_empty("/sessions/sample-session/interrupt"))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true },
                "calls": expected_calls,
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn focus_uses_the_session_pane_and_recorded_socket(action_context: ActionContext) {
        action_context.save_session(&session("sample-session"));

        let response = action_context
            .router()
            .oneshot(post_empty("/sessions/sample-session/focus"))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true },
                "calls": [{
                    "kind": "focus",
                    "paneId": "%4",
                    "socketPath": "/tmp/example-tmux.sock",
                }],
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn close_ends_the_session_without_archiving_it(action_context: ActionContext) {
        let mut session = session("sample-session");
        session.status = SessionStatus::Stopped;
        action_context.save_session(&session);

        let closed = action_context
            .router()
            .oneshot(post_empty("/sessions/sample-session/close"))
            .await
            .unwrap();
        session.status = SessionStatus::Ended;
        assert_eq!(
            (
                response_snapshot(closed, &action_context).await,
                normalize_session(action_context.load_session("sample-session")),
            ),
            (
                json!({ "status": StatusCode::OK.as_u16(), "body": { "ok": true }, "calls": [{
                    "kind": "close",
                    "sessionId": "sample-session",
                    "keepWorktree": false,
                    "stopAndClose": false,
                }] }),
                normalize_session(session),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn close_forwards_an_unselected_choice_to_the_runtime(action_context: ActionContext) {
        action_context.save_session(&session("sample-session"));
        let mut child = session("sample-child");
        child.ancestor_session_ids = vec!["sample-session".to_string()];
        action_context.save_session(&child);

        let response = action_context
            .router()
            .oneshot(post_empty("/sessions/sample-session/close"))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true },
                "calls": [{
                    "kind": "close",
                    "sessionId": "sample-session",
                    "keepWorktree": false,
                    "stopAndClose": false,
                }],
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn close_forwards_an_explicit_keep_children_choice(action_context: ActionContext) {
        action_context.save_session(&session("sample-session"));
        let mut child = session("sample-child");
        child.ancestor_session_ids = vec!["sample-session".to_string()];
        action_context.save_session(&child);

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/close",
                json!({ "closeChildren": false }),
            ))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true },
                "calls": [{
                    "kind": "close",
                    "sessionId": "sample-session",
                    "keepWorktree": false,
                    "stopAndClose": false,
                    "closeChildren": false,
                }],
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn close_resolves_replaced_session_before_locking_and_closing(
        action_context: ActionContext,
    ) {
        let mut replaced = session("replaced-session");
        replaced.status = SessionStatus::Ended;
        let mut current = session("current-session");
        current.status = SessionStatus::Stopped;
        store::save_rewind_sessions(
            &action_context.temp_dir.path().join("sessions"),
            &replaced,
            &current,
        )
        .unwrap();

        let response = action_context
            .router()
            .oneshot(post_empty("/sessions/replaced-session/close"))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true },
                "calls": [{
                    "kind": "close",
                    "sessionId": "current-session",
                    "keepWorktree": false,
                    "stopAndClose": false,
                }],
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn close_forwards_the_confirmed_stop_and_close_choice(action_context: ActionContext) {
        let mut session = session("sample-session");
        session.status = SessionStatus::Running;
        action_context.save_session(&session);
        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/close",
                json!({ "stopAndClose": true, "closeChildren": true }),
            ))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true },
                "calls": [{
                    "kind": "close",
                    "sessionId": "sample-session",
                    "keepWorktree": false,
                    "stopAndClose": true,
                    "closeChildren": true,
                }],
            }),
        );
    }

    #[rstest]
    #[case::missing_pane_command(None, true, true)]
    #[case::shell(Some("fish"), true, true)]
    #[case::other_program(Some("nvim"), false, true)]
    #[case::command_changed(Some("claude"), true, false)]
    #[tokio::test]
    async fn running_claude_interrupt_rejects_unavailable_or_idle_panes(
        #[case] pane_command: Option<&str>,
        #[case] pane_has_agent_process: bool,
        #[case] pane_command_matches: bool,
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        session.status = SessionStatus::Running;
        action_context.save_session(&session);
        action_context.set_pane_command(pane_command);
        action_context.set_pane_has_agent_process(pane_has_agent_process);
        action_context.set_pane_command_matches(pane_command_matches);

        let response = action_context
            .router()
            .oneshot(post_empty("/sessions/sample-session/interrupt"))
            .await
            .unwrap();

        let mut expected_calls = vec![json!({
            "kind": "pane-command",
            "paneId": "%4",
            "socketPath": "/tmp/example-tmux.sock",
        })];
        if pane_command.is_some_and(|command| !SHELL_COMMANDS.contains(&command)) {
            expected_calls.push(json!({
                "kind": "guarded-keys",
                "paneId": "%4",
                "engine": "claude",
                "currentCommand": pane_command,
                "keys": ["Escape"],
                "paneHasAgentProcess": pane_has_agent_process,
                "paneCommandMatches": pane_command_matches,
            }));
            if pane_has_agent_process && pane_command_matches {
                expected_calls.push(json!({
                    "kind": "keys",
                    "paneId": "%4",
                    "socketPath": "/tmp/example-tmux.sock",
                    "keys": ["Escape"],
                }));
            }
        }

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": { "error": "session pane is idle or unavailable" },
                "calls": expected_calls,
            }),
        );
    }

    #[rstest]
    #[case::claude_waiting_input(Engine::Claude, SessionStatus::WaitingInput)]
    #[case::codex_waiting_input(Engine::Codex, SessionStatus::WaitingInput)]
    #[case::claude_stopped(Engine::Claude, SessionStatus::Stopped)]
    #[tokio::test]
    async fn interrupt_rejects_sessions_that_are_not_running(
        #[case] engine: Engine,
        #[case] status: SessionStatus,
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        session.engine = engine;
        session.status = status;
        action_context.save_session(&session);

        let response = action_context
            .router()
            .oneshot(post_empty("/sessions/sample-session/interrupt"))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": { "error": "session is not running" },
                "calls": [],
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn concurrent_interrupt_is_rejected_while_the_first_is_in_flight(
        action_context: ActionContext,
    ) {
        let mut session = session("sample-session");
        session.engine = Engine::Claude;
        session.status = SessionStatus::Running;
        action_context.save_session(&session);
        let (started, release) = action_context.block_next_interrupt();
        let app = action_context.router();
        let first_app = app.clone();
        let first = tokio::spawn(async move {
            first_app
                .oneshot(post_empty("/sessions/sample-session/interrupt"))
                .await
                .unwrap()
        });
        started.await.unwrap();

        let second = app
            .oneshot(post_empty("/sessions/sample-session/interrupt"))
            .await
            .unwrap();
        let second_snapshot = response_snapshot(second, &action_context).await;
        let _ = release.send(());
        let first_snapshot = response_snapshot(first.await.unwrap(), &action_context).await;

        let expected = json!({
            "status": StatusCode::OK.as_u16(),
            "body": { "ok": true },
            "calls": [{
                "kind": "pane-command",
                "paneId": "%4",
                "socketPath": "/tmp/example-tmux.sock",
            }, {
                "kind": "guarded-keys",
                "paneId": "%4",
                "engine": "claude",
                "currentCommand": "claude",
                "keys": ["Escape"],
                "paneHasAgentProcess": true,
                "paneCommandMatches": true,
            }, {
                "kind": "keys",
                "paneId": "%4",
                "socketPath": "/tmp/example-tmux.sock",
                "keys": ["Escape"],
            }],
        });
        assert_eq!(
            (first_snapshot, second_snapshot),
            (
                expected.clone(),
                json!({
                    "status": StatusCode::CONFLICT.as_u16(),
                    "body": { "error": "interrupt is already in progress" },
                    "calls": expected["calls"],
                }),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn ended_sessions_hide_and_reject_key_actions(action_context: ActionContext) {
        let mut session = session("sample-session");
        session.status = SessionStatus::Ended;
        session.current_tool = Some("AskUserQuestion".to_string());
        session.current_tool_name = Some("AskUserQuestion".to_string());
        session
            .pending_permission_agent_ids
            .insert("main".to_string());
        action_context.save_session(&session);
        let app = action_context.router();

        let capabilities = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/sessions/sample-session/actions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let answer = app
            .clone()
            .oneshot(post(
                "/sessions/sample-session/answer",
                json!({ "requestId": "question-request-main", "skip": true }),
            ))
            .await
            .unwrap();
        let permission = app
            .clone()
            .oneshot(post(
                "/sessions/sample-session/permission/approve",
                json!({ "requestId": "permission-request-main" }),
            ))
            .await
            .unwrap();
        let interrupt = app
            .clone()
            .oneshot(post_empty("/sessions/sample-session/interrupt"))
            .await
            .unwrap();
        let message = app
            .oneshot(post(
                "/sessions/sample-session/messages",
                json!({ "content": "continue the investigation" }),
            ))
            .await
            .unwrap();

        assert_eq!(
            (
                response_snapshot(capabilities, &action_context).await,
                response_snapshot(answer, &action_context).await,
                response_snapshot(permission, &action_context).await,
                response_snapshot(interrupt, &action_context).await,
                response_snapshot(message, &action_context).await,
            ),
            (
                json!({
                    "status": StatusCode::OK.as_u16(),
                    "body": {
                        "message": false,
                        "answerQuestion": false,
                        "resume": true,
                        "interrupt": false,
                        "openInTerminal": true,
                        "rewind": false,
                    },
                    "calls": [],
                }),
                json!({
                    "status": StatusCode::CONFLICT.as_u16(),
                    "body": { "error": "session has ended" },
                    "calls": [],
                }),
                json!({
                    "status": StatusCode::CONFLICT.as_u16(),
                    "body": { "error": "session has ended" },
                    "calls": [],
                }),
                json!({
                    "status": StatusCode::CONFLICT.as_u16(),
                    "body": { "error": "session has ended" },
                    "calls": [],
                }),
                json!({
                    "status": StatusCode::CONFLICT.as_u16(),
                    "body": { "error": "session has ended" },
                    "calls": [],
                }),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn close_forwards_keep_worktree_choice_to_common_close(action_context: ActionContext) {
        let mut session = session("sample-session");
        session.status = SessionStatus::Stopped;
        action_context.save_session(&session);
        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/close",
                json!({ "keepWorktree": true }),
            ))
            .await
            .unwrap();

        let response = response_snapshot(response, &action_context).await;
        session.status = SessionStatus::Ended;
        assert_eq!(
            json!({
                "response": response,
                "session": normalize_session(action_context.load_session("sample-session")),
            }),
            json!({
                "response": {
                    "status": StatusCode::OK.as_u16(),
                    "body": { "ok": true },
                    "calls": [{
                        "kind": "close",
                        "sessionId": "sample-session",
                        "keepWorktree": true,
                        "stopAndClose": false,
                    }],
                },
                "session": normalize_session(session),
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn close_forwards_confirmed_discard_to_common_close(action_context: ActionContext) {
        action_context.save_session(&session("sample-session"));
        let discard = json!({
            "sample-session": {
                "path": "/fictional/worktree",
                "branch": "feature/fictional",
                "changes": [{ "status": "M", "path": "src/fictional.rs" }],
                "commits": ["sha-a"],
            },
        });
        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/close",
                json!({ "discard": discard }),
            ))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true },
                "calls": [{
                    "kind": "close",
                    "sessionId": "sample-session",
                    "keepWorktree": false,
                    "stopAndClose": false,
                    "discard": {
                        "sample-session": {
                            "path": "/fictional/worktree",
                            "branch": "feature/fictional",
                            "changes": [{ "status": "M", "path": "src/fictional.rs" }],
                            "commits": ["sha-a"],
                        },
                    },
                }],
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn close_rejects_keep_worktree_with_discard(action_context: ActionContext) {
        action_context.save_session(&session("sample-session"));
        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/close",
                json!({
                    "keepWorktree": true,
                    "discard": {
                        "sample-session": {
                            "path": "/fictional/worktree",
                            "branch": "feature/fictional",
                            "changes": [],
                            "commits": [],
                        },
                    },
                }),
            ))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::BAD_REQUEST.as_u16(),
                "body": { "error": "keepWorktree cannot be combined with discarding the target worktree" },
                "calls": [],
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn close_returns_unmerged_worktree_choice_with_the_reason(action_context: ActionContext) {
        action_context.save_session(&session("sample-session"));
        action_context.set_close_unmerged_worktree(true);

        let response = action_context
            .router()
            .oneshot(post_empty("/sessions/sample-session/close"))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": {
                    "error": "Branch `sample-branch` is not merged (not merged); close the session while keeping its worktree to continue",
                    "code": "unmerged_worktree",
                    "checks": {
                        "path": "/fictional/worktree",
                        "files": ["src/fictional.rs"],
                        "changes": [{ "status": "M", "path": "src/fictional.rs" }],
                        "commits": [],
                        "commitInspectionUnavailable": false,
                        "branch": "feature/fictional",
                        "merged": false,
                        "reason": "pull request is open",
                        "processes": [
                            { "pid": 12345, "name": "fictional-agent" },
                            { "pid": 23456, "name": "fictional-worker" },
                        ],
                        "processInspectionUnavailable": false,
                        "worktrees": [],
                    },
                },
                "calls": [{
                    "kind": "close",
                    "sessionId": "sample-session",
                    "keepWorktree": false,
                    "stopAndClose": false,
                }],
            }),
        );
    }

    #[rstest]
    #[case::dirty_worktree(
        FakeCloseFailure::DirtyWorktree,
        false,
        false,
        "Worktree contains uncommitted changes or untracked files: /fictional/worktree; commit or move them before closing",
        "dirty_worktree"
    )]
    #[case::active_processes(
        FakeCloseFailure::ActiveProcesses,
        false,
        false,
        "Worktree '/fictional/worktree' contains running processes: 23456 (fictional-worker). Stop them and retry, or close the session while keeping the worktree.",
        "worktree_process_guard"
    )]
    #[case::discard_confirmation_mismatch(
        FakeCloseFailure::DiscardMismatch,
        false,
        false,
        "Worktree changed since discard confirmation; review the current close checks and retry",
        "close_checks_changed"
    )]
    #[case::stop_and_close_dirty_preflight_keeps_the_session_agent(
        FakeCloseFailure::DirtyWorktree,
        true,
        false,
        "Worktree contains uncommitted changes or untracked files: /fictional/worktree; commit or move them before closing",
        "dirty_worktree"
    )]
    #[case::stop_and_close_unmerged_preflight_keeps_the_session_agent(
        FakeCloseFailure::UnmergedWorktree,
        true,
        false,
        "Branch `sample-branch` is not merged (not merged); close the session while keeping its worktree to continue",
        "unmerged_worktree"
    )]
    #[case::stop_and_close_process_guard_filters_the_stopped_agent(
        FakeCloseFailure::ActiveProcesses,
        true,
        true,
        "Worktree '/fictional/worktree' contains running processes: 23456 (fictional-worker). Stop them and retry, or close the session while keeping the worktree.",
        "worktree_process_guard"
    )]
    #[tokio::test]
    async fn close_returns_all_checks_for_each_guard_failure(
        action_context: ActionContext,
        #[case] failure: FakeCloseFailure,
        #[case] stop_and_close: bool,
        #[case] filter_stopped_agent: bool,
        #[case] expected_error: &str,
        #[case] expected_code: &str,
    ) {
        action_context.save_session(&session("sample-session"));
        action_context.set_close_guard_error(failure);

        let response = action_context
            .router()
            .oneshot(post(
                "/sessions/sample-session/close",
                json!({ "stopAndClose": stop_and_close }),
            ))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": {
                    "error": expected_error,
                    "code": expected_code,
                    "checks": {
                        "path": "/fictional/worktree",
                        "files": ["src/fictional.rs"],
                        "changes": [{ "status": "M", "path": "src/fictional.rs" }],
                        "commits": [],
                        "commitInspectionUnavailable": false,
                        "branch": "feature/fictional",
                        "merged": false,
                        "reason": "pull request is open",
                        "processes": if filter_stopped_agent {
                            json!([{ "pid": 23456, "name": "fictional-worker" }])
                        } else {
                            json!([
                                { "pid": 12345, "name": "fictional-agent" },
                                { "pid": 23456, "name": "fictional-worker" },
                            ])
                        },
                        "processInspectionUnavailable": false,
                        "worktrees": [],
                    },
                },
                "calls": [{
                    "kind": "close",
                    "sessionId": "sample-session",
                    "keepWorktree": false,
                    "stopAndClose": stop_and_close,
                }],
            }),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn close_errors_without_a_guard_do_not_include_checks(action_context: ActionContext) {
        action_context.save_session(&session("sample-session"));
        action_context.set_close_error("synthetic close operation failure");

        let response = action_context
            .router()
            .oneshot(post_empty("/sessions/sample-session/close"))
            .await
            .unwrap();

        assert_eq!(
            response_snapshot(response, &action_context).await,
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": { "error": "synthetic close operation failure" },
                "calls": [{
                    "kind": "close",
                    "sessionId": "sample-session",
                    "keepWorktree": false,
                    "stopAndClose": false,
                }],
            }),
        );
    }
}
