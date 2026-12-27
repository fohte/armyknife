use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, Utc};

use super::super::codex_steer::{Client, LatestTurnStatusRead};
use super::super::store;
use super::super::tmux_sync::TmuxStatusSyncer;
use super::super::types::{Engine, Session, SessionStatus, TmuxInfo};
use crate::infra::tmux::{self, PaneProcessInfo};
use crate::shared::config::AgentConfig;

#[derive(Default)]
struct AppServerTurnStatusReader {
    client: Option<Client>,
    connection_attempted: bool,
}

struct SweepPaneLiveness<L> {
    list_panes: L,
    panes_by_socket: HashMap<Option<String>, std::result::Result<HashSet<String>, String>>,
}

impl<L> SweepPaneLiveness<L>
where
    L: Fn(Option<&str>) -> tmux::Result<Vec<PaneProcessInfo>>,
{
    fn new(list_panes: L) -> Self {
        Self {
            list_panes,
            panes_by_socket: HashMap::new(),
        }
    }

    /// Answers from the first listing of each server in this pass.
    fn is_alive(&mut self, tmux_info: &TmuxInfo) -> Result<bool> {
        let panes = self
            .panes_by_socket
            .entry(tmux_info.socket_path.clone())
            .or_insert_with(|| list_pane_ids(&self.list_panes, tmux_info.socket_path.as_deref()));
        panes
            .as_ref()
            .map(|panes| panes.contains(&tmux_info.pane_id))
            .map_err(|error| anyhow::anyhow!(error.clone()))
    }

    fn is_alive_now(&self, tmux_info: &TmuxInfo) -> Result<bool> {
        list_pane_ids(&self.list_panes, tmux_info.socket_path.as_deref())
            .map(|panes| panes.contains(&tmux_info.pane_id))
            .map_err(anyhow::Error::msg)
    }
}

fn list_pane_ids(
    list_panes: &impl Fn(Option<&str>) -> tmux::Result<Vec<PaneProcessInfo>>,
    socket_path: Option<&str>,
) -> std::result::Result<HashSet<String>, String> {
    list_panes(socket_path)
        .map(|panes| panes.into_iter().map(|pane| pane.pane_id).collect())
        .map_err(|error| format!("{error:#}"))
}

struct CodexOrphanProbe<F, P, Q, H> {
    timeout: Duration,
    tasks_root: PathBuf,
    read_turn_status: F,
    pane_exists: P,
    pane_exists_after_probe: Q,
    has_pending_bg_run: H,
}

impl AppServerTurnStatusReader {
    fn latest_turn_status_and_error_message(
        &mut self,
        thread_id: &str,
        check_orphan: bool,
    ) -> Result<LatestTurnStatusRead> {
        if !self.connection_attempted {
            self.connection_attempted = true;
            self.client = Some(Client::connect()?);
        }

        let Some(client) = &mut self.client else {
            return Ok(LatestTurnStatusRead::Available(None));
        };
        let result = if check_orphan {
            client.latest_turn_status_or_orphaned(thread_id)
        } else {
            client
                .latest_turn_status_and_error_message(thread_id)
                .map(LatestTurnStatusRead::Available)
        };
        if result.is_err() {
            self.client = None;
        }
        result
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct CodexTurnUpdates {
    pub(super) failed: usize,
    pub(super) interrupted: usize,
    pub(super) orphaned: usize,
}

impl CodexTurnUpdates {
    pub(super) fn total(self) -> usize {
        self.failed + self.interrupted + self.orphaned
    }
}

/// `only` limits the check to those sessions; `None` checks every session.
pub(super) fn mark_finished_codex_sessions<T: TmuxStatusSyncer>(
    sessions_dir: &Path,
    syncer: &T,
    dry_run: bool,
    timeout: Duration,
    agent_config: &AgentConfig,
    only: Option<&[String]>,
) -> Result<CodexTurnUpdates> {
    let mut reader = AppServerTurnStatusReader::default();
    let pane_liveness = RefCell::new(SweepPaneLiveness::new(store::pane_process_info_for_cleanup));
    let tasks_dir = super::super::bg_tasks::tasks_dir()?;
    mark_finished_codex_sessions_with_probe_and_notify(
        sessions_dir,
        syncer,
        dry_run,
        only,
        CodexOrphanProbe {
            timeout,
            tasks_root: tasks_dir.clone(),
            read_turn_status: |thread_id: &str, check_orphan: bool| {
                reader.latest_turn_status_and_error_message(thread_id, check_orphan)
            },
            pane_exists: |tmux_info: &TmuxInfo| pane_liveness.borrow_mut().is_alive(tmux_info),
            pane_exists_after_probe: |tmux_info: &TmuxInfo| {
                pane_liveness.borrow().is_alive_now(tmux_info)
            },
            has_pending_bg_run: |session: &super::super::types::Session| {
                match super::super::bg_tasks::has_pending_in_with_cleanup(
                    &tasks_dir,
                    &session.session_id,
                    !dry_run,
                ) {
                    Ok(pending) => pending,
                    Err(error) => {
                        tracing::warn!(
                            event = "agent.sweep.bg_run_registry_read_failed",
                            session = %session.session_id,
                            error = %error,
                        );
                        true
                    }
                }
            },
        },
        |session| {
            super::super::failed_stop_notification::notify_codex_failed_session(
                session,
                sessions_dir,
                agent_config,
            );
        },
    )
}

#[cfg(test)]
fn mark_finished_codex_sessions_with_reader<T, F>(
    sessions_dir: &Path,
    syncer: &T,
    dry_run: bool,
    read_latest_turn_status_and_error_message: F,
) -> Result<CodexTurnUpdates>
where
    T: TmuxStatusSyncer,
    F: FnMut(&str) -> Result<Option<(String, Option<String>)>>,
{
    mark_finished_codex_sessions_with_reader_and_notify(
        sessions_dir,
        syncer,
        dry_run,
        read_latest_turn_status_and_error_message,
        |_| {},
    )
}

#[cfg(test)]
fn mark_finished_codex_sessions_with_reader_and_notify<T, F, N>(
    sessions_dir: &Path,
    syncer: &T,
    dry_run: bool,
    mut read_latest_turn_status_and_error_message: F,
    notify_failed: N,
) -> Result<CodexTurnUpdates>
where
    T: TmuxStatusSyncer,
    F: FnMut(&str) -> Result<Option<(String, Option<String>)>>,
    N: FnMut(&Session),
{
    mark_finished_codex_sessions_with_probe_and_notify(
        sessions_dir,
        syncer,
        dry_run,
        None,
        CodexOrphanProbe {
            timeout: Duration::MAX,
            tasks_root: sessions_dir.join("agent-bg").join("tasks"),
            read_turn_status: |thread_id: &str, _: bool| {
                read_latest_turn_status_and_error_message(thread_id)
                    .map(LatestTurnStatusRead::Available)
            },
            pane_exists: |_: &TmuxInfo| Ok(false),
            pane_exists_after_probe: |_: &TmuxInfo| Ok(false),
            has_pending_bg_run: |_: &Session| false,
        },
        notify_failed,
    )
}

#[cfg(test)]
fn mark_finished_codex_sessions_with_probe<T, F, P, Q, H>(
    sessions_dir: &Path,
    syncer: &T,
    dry_run: bool,
    orphan_probe: CodexOrphanProbe<F, P, Q, H>,
) -> Result<CodexTurnUpdates>
where
    T: TmuxStatusSyncer,
    F: FnMut(&str, bool) -> Result<LatestTurnStatusRead>,
    P: FnMut(&TmuxInfo) -> Result<bool>,
    Q: FnMut(&TmuxInfo) -> Result<bool>,
    H: FnMut(&super::super::types::Session) -> bool,
{
    mark_finished_codex_sessions_with_probe_and_notify(
        sessions_dir,
        syncer,
        dry_run,
        None,
        orphan_probe,
        |_| {},
    )
}

fn mark_finished_codex_sessions_with_probe_and_notify<T, F, P, Q, H, N>(
    sessions_dir: &Path,
    syncer: &T,
    dry_run: bool,
    only: Option<&[String]>,
    mut orphan_probe: CodexOrphanProbe<F, P, Q, H>,
    mut notify_failed: N,
) -> Result<CodexTurnUpdates>
where
    T: TmuxStatusSyncer,
    F: FnMut(&str, bool) -> Result<LatestTurnStatusRead>,
    P: FnMut(&TmuxInfo) -> Result<bool>,
    Q: FnMut(&TmuxInfo) -> Result<bool>,
    H: FnMut(&Session) -> bool,
    N: FnMut(&Session),
{
    let mut updates = CodexTurnUpdates::default();

    let session_ids = match only {
        Some(session_ids) => session_ids.to_vec(),
        None => store::list_all_sessions_from(sessions_dir)?
            .into_iter()
            .map(|session| session.session_id)
            .collect(),
    };
    for session_id in session_ids {
        let session = match store::load_session_from(sessions_dir, &session_id) {
            Ok(Some(session)) => session,
            Ok(None) => continue,
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.codex_session_status_failed",
                    session = %session_id,
                    operation = "load",
                    error = %format!("{error:#}"),
                );
                continue;
            }
        };
        if session.archived_at.is_some()
            || session.engine != Engine::Codex
            || session.status != SessionStatus::Running
        {
            continue;
        }

        let expected_updated_at = session.updated_at;
        // A newly launched Codex session can lack its rollout until the app-server creates it.
        let check_orphan = super::super::auto_pause::has_timeout_elapsed(
            session.updated_at,
            Utc::now(),
            orphan_probe.timeout,
        ) && !session.has_pending_bg_tasks()
            && !session.has_pending_permission_requests()
            && !(orphan_probe.has_pending_bg_run)(&session)
            && match session.tmux_info.as_ref() {
                None => true,
                Some(tmux_info) => match (orphan_probe.pane_exists)(tmux_info) {
                    Ok(exists) => !exists,
                    Err(error) => {
                        tracing::warn!(
                            event = "agent.sweep.codex_pane_read_failed",
                            session = %session.session_id,
                            error = %error,
                        );
                        false
                    }
                },
            };
        let read = match (orphan_probe.read_turn_status)(&session.session_id, check_orphan) {
            Ok(read) => read,
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.codex_turn_read_failed",
                    session = %session.session_id,
                    error = %error,
                );
                continue;
            }
        };
        let (latest_status, error_message) = match read {
            LatestTurnStatusRead::Available(Some(turn)) => turn,
            LatestTurnStatusRead::Available(None) => continue,
            LatestTurnStatusRead::Orphaned => {
                if let Some(tmux_info) = session.tmux_info.as_ref() {
                    // The pane can return while the app-server checks the thread.
                    match (orphan_probe.pane_exists_after_probe)(tmux_info) {
                        Ok(false) => {}
                        Ok(true) => continue,
                        Err(error) => {
                            tracing::warn!(
                                event = "agent.sweep.codex_pane_read_failed",
                                session = %session.session_id,
                                error = %error,
                            );
                            continue;
                        }
                    }
                }
                mark_orphaned_codex_session(
                    sessions_dir,
                    syncer,
                    dry_run,
                    &session,
                    expected_updated_at,
                    &orphan_probe.tasks_root,
                    &mut updates,
                )?;
                continue;
            }
        };
        let Some(next_status) = session.status_after_codex_turn(&latest_status) else {
            continue;
        };
        let is_failed = next_status == SessionStatus::Failed;

        if dry_run {
            let event = if is_failed {
                "agent.sweep.dry_run_codex_turn_failed"
            } else {
                "agent.sweep.dry_run_codex_turn_interrupted"
            };
            tracing::info!(event, session = %session.session_id);
            increment_update_count(&mut updates, is_failed);
            continue;
        }

        let mut updated_session = None;
        if let Err(error) = store::update_session_in(sessions_dir, &session.session_id, |current| {
            if current.engine != Engine::Codex
                || current.status != SessionStatus::Running
                || current.updated_at != expected_updated_at
            {
                return false;
            }

            if is_failed {
                current.status = next_status;
                current.read_at = None;
                current.last_message = Some(
                    error_message
                        .clone()
                        .unwrap_or_else(|| "Codex turn failed".to_string()),
                );
            } else {
                current.interrupt_turn();
                current.current_tool = None;
                current.current_tool_name = None;
                current.agent_status_clear_pending = current.agent_status.is_some();
                current.sweep_signaled = false;
            }
            current.updated_at = Utc::now();
            updated_session = Some(current.clone());
            true
        }) {
            tracing::warn!(
                event = "agent.sweep.codex_session_status_failed",
                session = %session.session_id,
                operation = "update",
                error = %format!("{error:#}"),
            );
            continue;
        }

        if let Some(session) = updated_session {
            let event = if is_failed {
                "agent.sweep.codex_turn_failed"
            } else {
                "agent.sweep.codex_turn_interrupted"
            };
            tracing::info!(event, session = %session.session_id);
            syncer.sync(
                session.tmux_info.as_ref().map(|info| info.pane_id.as_str()),
                Some(next_status),
                Some(&session),
                None,
                sessions_dir,
            );
            if is_failed {
                notify_failed(&session);
            }
            increment_update_count(&mut updates, is_failed);
        }
    }

    Ok(updates)
}

fn mark_orphaned_codex_session<T: TmuxStatusSyncer>(
    sessions_dir: &Path,
    syncer: &T,
    dry_run: bool,
    session: &super::super::types::Session,
    expected_updated_at: DateTime<Utc>,
    tasks_root: &Path,
    updates: &mut CodexTurnUpdates,
) -> Result<()> {
    if dry_run {
        tracing::info!(event = "agent.sweep.dry_run_codex_orphaned", session = %session.session_id);
        updates.orphaned += 1;
        return Ok(());
    }

    let update_result =
        super::super::bg_tasks::with_pending_scan_in(tasks_root, &session.session_id, |scan| {
            if scan.stale_cleared {
                store::touch_session_in(sessions_dir, &session.session_id)?;
            }
            if scan.pending {
                return Ok(None);
            }

            let mut updated_session = None;
            store::update_session_in(sessions_dir, &session.session_id, |current| {
                if current.engine != Engine::Codex
                    || current.status != SessionStatus::Running
                    || current.updated_at != expected_updated_at
                    || current.has_pending_bg_tasks()
                    || current.has_pending_permission_requests()
                {
                    return false;
                }

                current.status = SessionStatus::Ended;
                current.sweep_signaled = false;
                current.current_tool = None;
                current.current_tool_name = None;
                current.agent_status_clear_pending = current.agent_status.is_some();
                current.updated_at = Utc::now();
                updated_session = Some(current.clone());
                true
            })?;
            Ok(updated_session)
        });
    let updated_session = match update_result {
        Ok(updated_session) => updated_session,
        Err(error) => {
            tracing::warn!(
                event = "agent.sweep.codex_session_status_failed",
                session = %session.session_id,
                operation = "update",
                error = %format!("{error:#}"),
            );
            return Ok(());
        }
    };

    if let Some(updated_session) = updated_session {
        tracing::info!(event = "agent.sweep.codex_orphaned", session = %updated_session.session_id);
        syncer.sync(
            updated_session
                .tmux_info
                .as_ref()
                .map(|info| info.pane_id.as_str()),
            Some(SessionStatus::Ended),
            Some(&updated_session),
            None,
            sessions_dir,
        );
        updates.orphaned += 1;
    }
    Ok(())
}

fn increment_update_count(updates: &mut CodexTurnUpdates, is_failed: bool) {
    if is_failed {
        updates.failed += 1;
    } else {
        updates.interrupted += 1;
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use chrono::{DateTime, TimeDelta, Utc};
    use rstest::{fixture, rstest};
    use rusqlite::Connection;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::store::save_session_to;
    use crate::commands::agent::test_support::stopped_server_error;
    use crate::commands::agent::tmux_sync::test_support::{RecordingTmuxStatusSyncer, SyncCall};
    use crate::commands::agent::types::{Session, TmuxInfo};
    use crate::shared::config::AgentConfig;
    use crate::shared::testing::capture_json_events;

    #[fixture]
    fn sessions_dir() -> TempDir {
        TempDir::new().expect("sessions dir")
    }

    #[fixture]
    fn orphaned_codex_session() -> Session {
        session(
            "fixture-orphaned-thread",
            SessionStatus::Running,
            Engine::Codex,
            Utc::now() - TimeDelta::hours(1),
        )
    }

    #[fixture]
    fn tmux_info() -> TmuxInfo {
        TmuxInfo {
            session_name: "fixture-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%73".to_string(),
            socket_path: None,
        }
    }

    struct OrphanConditionContext {
        sessions_dir: TempDir,
        session: Session,
        tmux_info: TmuxInfo,
    }

    #[fixture]
    fn orphan_condition_context(
        sessions_dir: TempDir,
        orphaned_codex_session: Session,
        tmux_info: TmuxInfo,
    ) -> OrphanConditionContext {
        OrphanConditionContext {
            sessions_dir,
            session: orphaned_codex_session,
            tmux_info,
        }
    }

    fn session(
        session_id: &str,
        status: SessionStatus,
        engine: Engine,
        updated_at: DateTime<Utc>,
    ) -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: session_id.to_string(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/tmp/fixture-workspace"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: updated_at,
            updated_at,
            last_prompted_at: None,
            last_message: Some("previous response".to_string()),
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: None,
            vibe_enabled: false,
            launched_with_vibe: false,
            work_type_pinned: false,
            child_launch: Default::default(),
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
            engine,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    fn load_session(sessions_dir: &Path, session_id: &str) -> Session {
        store::load_session_from(sessions_dir, session_id)
            .expect("load session")
            .expect("session exists")
    }

    #[rstest]
    #[case::failed_with_reason(
        "failed",
        Some("Synthetic generation failure."),
        SessionStatus::Failed,
        Some("Synthetic generation failure.")
    )]
    #[case::failed_without_reason("failed", None, SessionStatus::Failed, Some("Codex turn failed"))]
    #[case::interrupted("interrupted", None, SessionStatus::Stopped, Some("previous response"))]
    #[case::interrupted_with_pending_permission(
        "interrupted",
        None,
        SessionStatus::WaitingInput,
        Some("previous response")
    )]
    fn marks_finished_running_codex_turn_and_syncs_tmux(
        sessions_dir: TempDir,
        #[case] latest_status: &str,
        #[case] error_message: Option<&str>,
        #[case] expected_status: SessionStatus,
        #[case] expected_last_message: Option<&str>,
    ) {
        let mut session = session(
            "fixture-thread-id",
            SessionStatus::Running,
            Engine::Codex,
            Utc::now(),
        );
        session.ancestor_session_ids = vec!["fixture-parent".to_string()];
        session.child_launch = super::super::super::types::ChildLaunchPermission::Deny;
        if expected_status == SessionStatus::WaitingInput {
            session
                .pending_permission_agent_ids
                .insert("fixture-agent-id".to_string());
        }
        session.current_tool = Some("fixture-tool".to_string());
        session.current_tool_name = Some("fixture-tool".to_string());
        session.read_at = Some(Utc::now());
        session.tmux_info = Some(TmuxInfo {
            session_name: "fixture-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%73".to_string(),
            socket_path: None,
        });
        save_session_to(sessions_dir.path(), &session).expect("save session");

        let syncer = RecordingTmuxStatusSyncer::default();
        let mut requested_threads = Vec::new();
        let mut notifications = Vec::new();
        let agent_config = AgentConfig {
            failed_stop_notification: Some("Failed {session_id}: {error}".to_string()),
            ..AgentConfig::default()
        };
        let updates = mark_finished_codex_sessions_with_reader_and_notify(
            sessions_dir.path(),
            &syncer,
            false,
            |thread_id| {
                requested_threads.push(thread_id.to_string());
                Ok(Some((
                    latest_status.to_string(),
                    error_message.map(str::to_string),
                )))
            },
            |session| {
                super::super::super::failed_stop_notification::notify_if_failed(
                    session,
                    None,
                    session
                        .last_message
                        .as_deref()
                        .unwrap_or("Codex turn failed"),
                    sessions_dir.path(),
                    &agent_config,
                    |recipient, message| {
                        notifications.push((recipient.to_string(), message.to_string()));
                    },
                );
            },
        )
        .expect("mark finished turn");

        let reloaded = load_session(sessions_dir.path(), "fixture-thread-id");
        let expected_updates = if expected_status == SessionStatus::Failed {
            CodexTurnUpdates {
                failed: 1,
                interrupted: 0,
                orphaned: 0,
            }
        } else {
            CodexTurnUpdates {
                failed: 0,
                interrupted: 1,
                orphaned: 0,
            }
        };
        let expected_current_tool =
            (expected_status == SessionStatus::Failed).then(|| "fixture-tool".to_string());
        let expected_current_tool_name = expected_current_tool.clone();
        let actual = (
            updates,
            (
                reloaded.status,
                reloaded.status_after_permission,
                reloaded.current_tool,
                reloaded.current_tool_name,
                reloaded.read_at,
                reloaded.last_message,
            ),
            requested_threads,
            syncer.calls.borrow().clone(),
            notifications,
        );
        let expected_sync: Vec<SyncCall> = vec![(
            Some("%73".to_string()),
            Some(expected_status),
            Some("fixture-thread-id".to_string()),
            sessions_dir.path().to_path_buf(),
        )];
        let expected_notifications = if expected_status == SessionStatus::Failed {
            vec![(
                "fixture-parent".to_string(),
                format!(
                    "Failed fixture-thread-id: {}",
                    error_message.unwrap_or("Codex turn failed")
                ),
            )]
        } else {
            Vec::new()
        };
        assert_eq!(
            actual,
            (
                expected_updates,
                (
                    expected_status,
                    (expected_status == SessionStatus::WaitingInput)
                        .then_some(SessionStatus::Stopped),
                    expected_current_tool,
                    expected_current_tool_name,
                    if expected_status == SessionStatus::Failed {
                        None
                    } else {
                        session.read_at
                    },
                    expected_last_message.map(str::to_string),
                ),
                vec!["fixture-thread-id".to_string()],
                expected_sync,
                expected_notifications,
            ),
        );
    }

    #[rstest]
    #[case::stopped(false, SessionStatus::Stopped)]
    #[case::waiting_for_permission(true, SessionStatus::WaitingInput)]
    fn marks_an_interrupted_unread_codex_session_read(
        sessions_dir: TempDir,
        #[case] has_permission_wait: bool,
        #[case] expected_status: SessionStatus,
    ) {
        let mut session = session(
            "fixture-thread-id",
            SessionStatus::Running,
            Engine::Codex,
            Utc::now(),
        );
        if has_permission_wait {
            session
                .pending_permission_agent_ids
                .insert("fixture-agent-id".to_string());
        }
        save_session_to(sessions_dir.path(), &session).expect("save session");

        mark_finished_codex_sessions_with_reader(
            sessions_dir.path(),
            &RecordingTmuxStatusSyncer::default(),
            false,
            |_| Ok(Some(("interrupted".to_string(), None))),
        )
        .expect("mark interrupted turn");

        let reloaded = load_session(sessions_dir.path(), "fixture-thread-id");
        assert_eq!(
            (reloaded.status, reloaded.read_at.is_some()),
            (expected_status, true),
        );
    }

    #[rstest]
    #[case::latest_completed(SessionStatus::Running, Engine::Codex, Some("completed"), true)]
    #[case::latest_in_progress(SessionStatus::Running, Engine::Codex, Some("inProgress"), true)]
    #[case::no_turn(SessionStatus::Running, Engine::Codex, None, true)]
    #[case::not_running(SessionStatus::Stopped, Engine::Codex, Some("failed"), false)]
    #[case::not_codex(SessionStatus::Running, Engine::Claude, Some("failed"), false)]
    #[case::already_failed(SessionStatus::Failed, Engine::Codex, Some("failed"), false)]
    fn ignores_sessions_without_a_running_finished_codex_turn(
        sessions_dir: TempDir,
        #[case] initial_status: SessionStatus,
        #[case] engine: Engine,
        #[case] latest_status: Option<&str>,
        #[case] should_query: bool,
    ) {
        let session = session("fixture-session-id", initial_status, engine, Utc::now());
        save_session_to(sessions_dir.path(), &session).expect("save session");

        let syncer = RecordingTmuxStatusSyncer::default();
        let mut requested_threads = Vec::new();
        let updates = mark_finished_codex_sessions_with_reader(
            sessions_dir.path(),
            &syncer,
            false,
            |thread_id| {
                requested_threads.push(thread_id.to_string());
                Ok(latest_status.map(|status| (status.to_string(), None)))
            },
        )
        .expect("inspect turn status");

        assert_eq!(
            (
                updates,
                load_session(sessions_dir.path(), "fixture-session-id").status,
                requested_threads,
                syncer.calls.borrow().clone(),
            ),
            (
                CodexTurnUpdates::default(),
                initial_status,
                should_query
                    .then(|| "fixture-session-id".to_string())
                    .into_iter()
                    .collect(),
                Vec::<SyncCall>::new(),
            ),
        );
    }

    #[rstest]
    fn limits_the_check_to_the_requested_sessions(sessions_dir: TempDir) {
        for session_id in ["fixture-requested", "fixture-other"] {
            let running = session(
                session_id,
                SessionStatus::Running,
                Engine::Codex,
                Utc::now(),
            );
            save_session_to(sessions_dir.path(), &running).expect("save session");
        }
        let mut requested_threads = Vec::new();

        mark_finished_codex_sessions_with_probe_and_notify(
            sessions_dir.path(),
            &RecordingTmuxStatusSyncer::default(),
            false,
            Some(&["fixture-requested".to_string()]),
            CodexOrphanProbe {
                timeout: Duration::MAX,
                tasks_root: sessions_dir.path().join("agent-bg").join("tasks"),
                read_turn_status: |thread_id: &str, _: bool| {
                    requested_threads.push(thread_id.to_string());
                    Ok(LatestTurnStatusRead::Available(None))
                },
                pane_exists: |_: &TmuxInfo| Ok(false),
                pane_exists_after_probe: |_: &TmuxInfo| Ok(false),
                has_pending_bg_run: |_: &Session| false,
            },
            |_| {},
        )
        .expect("check requested sessions");

        assert_eq!(requested_threads, vec!["fixture-requested".to_string()]);
    }

    #[rstest]
    fn marks_a_confirmed_orphaned_codex_session_ended(
        mut orphaned_codex_session: Session,
        sessions_dir: TempDir,
    ) {
        orphaned_codex_session.current_tool = Some("fixture-tool".to_string());
        orphaned_codex_session.current_tool_name = Some("Fixture tool".to_string());
        save_session_to(sessions_dir.path(), &orphaned_codex_session).expect("save session");

        let syncer = RecordingTmuxStatusSyncer::default();
        let mut orphan_checks = Vec::new();
        let updates = mark_finished_codex_sessions_with_probe(
            sessions_dir.path(),
            &syncer,
            false,
            CodexOrphanProbe {
                timeout: Duration::from_secs(30 * 60),
                tasks_root: sessions_dir.path().join("agent-bg").join("tasks"),
                read_turn_status: |thread_id: &str, check_orphan: bool| {
                    orphan_checks.push((thread_id.to_string(), check_orphan));
                    Ok(LatestTurnStatusRead::Orphaned)
                },
                pane_exists: |_: &TmuxInfo| Ok(false),
                pane_exists_after_probe: |_: &TmuxInfo| Ok(false),
                has_pending_bg_run: |_: &Session| false,
            },
        )
        .expect("mark orphaned session");

        let reloaded = load_session(sessions_dir.path(), "fixture-orphaned-thread");
        assert_eq!(
            (
                updates,
                reloaded.status,
                reloaded.current_tool,
                reloaded.current_tool_name,
                orphan_checks,
                syncer.calls.borrow().clone(),
            ),
            (
                CodexTurnUpdates {
                    failed: 0,
                    interrupted: 0,
                    orphaned: 1,
                },
                SessionStatus::Ended,
                None,
                None,
                vec![("fixture-orphaned-thread".to_string(), true)],
                vec![(
                    None,
                    Some(SessionStatus::Ended),
                    Some("fixture-orphaned-thread".to_string()),
                    sessions_dir.path().to_path_buf(),
                )],
            ),
        );
    }

    #[rstest]
    fn keeps_session_running_when_background_run_registers_during_probe(
        orphaned_codex_session: Session,
        sessions_dir: TempDir,
    ) {
        save_session_to(sessions_dir.path(), &orphaned_codex_session).expect("save session");

        let tasks_root = sessions_dir.path().join("agent-bg").join("tasks");
        let probe_tasks_root = tasks_root.clone();
        let task_id = uuid::Uuid::new_v4().to_string();
        let session_id = orphaned_codex_session.session_id.clone();
        let syncer = RecordingTmuxStatusSyncer::default();
        let updates = mark_finished_codex_sessions_with_probe(
            sessions_dir.path(),
            &syncer,
            false,
            CodexOrphanProbe {
                timeout: Duration::from_secs(30 * 60),
                tasks_root,
                read_turn_status: move |_: &str, _: bool| {
                    let task_directory =
                        probe_tasks_root.join(crate::shared::hex::encode(session_id.as_bytes()));
                    std::fs::create_dir_all(&task_directory)?;
                    std::fs::write(
                        task_directory.join(format!("{task_id}.pending")),
                        json!({
                            "parent_pid": null,
                            "worker_pid": null,
                            "command_pid": null,
                        })
                        .to_string(),
                    )?;
                    Ok(LatestTurnStatusRead::Orphaned)
                },
                pane_exists: |_: &TmuxInfo| Ok(false),
                pane_exists_after_probe: |_: &TmuxInfo| Ok(false),
                has_pending_bg_run: |_: &Session| false,
            },
        )
        .expect("process orphan probe");

        assert_eq!(
            (
                updates,
                load_session(sessions_dir.path(), &orphaned_codex_session.session_id).status,
                syncer.calls.borrow().clone(),
            ),
            (
                CodexTurnUpdates::default(),
                SessionStatus::Running,
                Vec::<SyncCall>::new(),
            ),
        );
    }

    #[rstest]
    #[case::pane_remains_missing(
        false,
        CodexTurnUpdates { failed: 0, interrupted: 0, orphaned: 1 },
        SessionStatus::Ended,
        vec![SessionStatus::Ended],
    )]
    #[case::pane_reappears(
        true,
        CodexTurnUpdates::default(),
        SessionStatus::Running,
        Vec::<SessionStatus>::new(),
    )]
    fn handles_pane_changes_during_orphan_probe(
        sessions_dir: TempDir,
        mut orphaned_codex_session: Session,
        tmux_info: TmuxInfo,
        #[case] pane_exists_after_probe: bool,
        #[case] expected_updates: CodexTurnUpdates,
        #[case] expected_status: SessionStatus,
        #[case] expected_sync_statuses: Vec<SessionStatus>,
    ) {
        orphaned_codex_session.tmux_info = Some(tmux_info.clone());
        save_session_to(sessions_dir.path(), &orphaned_codex_session).expect("save session");

        let syncer = RecordingTmuxStatusSyncer::default();
        let mut initial_pane_checks = 0;
        let mut final_pane_checks = 0;
        let mut orphan_checks = Vec::new();
        let updates = mark_finished_codex_sessions_with_probe(
            sessions_dir.path(),
            &syncer,
            false,
            CodexOrphanProbe {
                timeout: Duration::from_secs(30 * 60),
                tasks_root: sessions_dir.path().join("agent-bg").join("tasks"),
                read_turn_status: |_: &str, check_orphan: bool| {
                    orphan_checks.push(check_orphan);
                    Ok(LatestTurnStatusRead::Orphaned)
                },
                pane_exists: |_: &TmuxInfo| {
                    initial_pane_checks += 1;
                    Ok(false)
                },
                pane_exists_after_probe: |_: &TmuxInfo| {
                    final_pane_checks += 1;
                    Ok(pane_exists_after_probe)
                },
                has_pending_bg_run: |_: &Session| false,
            },
        )
        .expect("process orphaned session");

        let expected_sync = expected_sync_statuses
            .into_iter()
            .map(|status| {
                (
                    Some(tmux_info.pane_id.clone()),
                    Some(status),
                    Some("fixture-orphaned-thread".to_string()),
                    sessions_dir.path().to_path_buf(),
                )
            })
            .collect::<Vec<_>>();

        assert_eq!(
            (
                updates,
                load_session(sessions_dir.path(), "fixture-orphaned-thread").status,
                (initial_pane_checks, final_pane_checks),
                orphan_checks,
                syncer.calls.borrow().clone(),
            ),
            (
                expected_updates,
                expected_status,
                (1, 1),
                vec![true],
                expected_sync,
            ),
        );
    }

    #[rstest]
    fn keeps_a_codex_session_running_when_the_initial_pane_probe_fails(
        sessions_dir: TempDir,
        mut orphaned_codex_session: Session,
        tmux_info: TmuxInfo,
    ) {
        orphaned_codex_session.tmux_info = Some(tmux_info);
        save_session_to(sessions_dir.path(), &orphaned_codex_session).expect("save session");

        let syncer = RecordingTmuxStatusSyncer::default();
        let mut initial_pane_checks = 0;
        let mut final_pane_checks = 0;
        let mut orphan_checks = Vec::new();
        let updates = mark_finished_codex_sessions_with_probe(
            sessions_dir.path(),
            &syncer,
            false,
            CodexOrphanProbe {
                timeout: Duration::from_secs(30 * 60),
                tasks_root: sessions_dir.path().join("agent-bg").join("tasks"),
                read_turn_status: |_: &str, check_orphan: bool| {
                    orphan_checks.push(check_orphan);
                    Ok(LatestTurnStatusRead::Available(None))
                },
                pane_exists: |_: &TmuxInfo| {
                    initial_pane_checks += 1;
                    Err(anyhow::anyhow!("fixture tmux unavailable"))
                },
                pane_exists_after_probe: |_: &TmuxInfo| {
                    final_pane_checks += 1;
                    Ok(true)
                },
                has_pending_bg_run: |_: &Session| false,
            },
        )
        .expect("keep session when pane status is unavailable");

        assert_eq!(
            (
                updates,
                load_session(sessions_dir.path(), "fixture-orphaned-thread").status,
                (initial_pane_checks, final_pane_checks),
                orphan_checks,
                syncer.calls.borrow().clone(),
            ),
            (
                CodexTurnUpdates::default(),
                SessionStatus::Running,
                (1, 0),
                vec![false],
                Vec::<SyncCall>::new(),
            ),
        );
    }

    #[rstest]
    #[case::stopped_before_the_probe(0, false, SessionStatus::Running)]
    #[case::stopped_during_the_probe(1, true, SessionStatus::Running)]
    #[case::running_without_the_pane(2, true, SessionStatus::Ended)]
    fn ends_an_orphaned_codex_session_only_while_the_tmux_server_answers(
        sessions_dir: TempDir,
        mut orphaned_codex_session: Session,
        tmux_info: TmuxInfo,
        #[case] answered_listings: usize,
        #[case] expected_orphan_check: bool,
        #[case] expected_status: SessionStatus,
    ) {
        orphaned_codex_session.tmux_info = Some(tmux_info);
        save_session_to(sessions_dir.path(), &orphaned_codex_session).expect("save session");

        let listings = Cell::new(0);
        let pane_liveness = RefCell::new(SweepPaneLiveness::new(|_: Option<&str>| {
            let listing = listings.replace(listings.get() + 1);
            if listing < answered_listings {
                Ok(Vec::new())
            } else {
                Err(stopped_server_error())
            }
        }));
        let mut orphan_checks = Vec::new();
        mark_finished_codex_sessions_with_probe(
            sessions_dir.path(),
            &RecordingTmuxStatusSyncer::default(),
            false,
            CodexOrphanProbe {
                timeout: Duration::from_secs(30 * 60),
                tasks_root: sessions_dir.path().join("agent-bg").join("tasks"),
                read_turn_status: |_: &str, check_orphan: bool| {
                    orphan_checks.push(check_orphan);
                    Ok(if check_orphan {
                        LatestTurnStatusRead::Orphaned
                    } else {
                        LatestTurnStatusRead::Available(None)
                    })
                },
                pane_exists: |tmux_info: &TmuxInfo| pane_liveness.borrow_mut().is_alive(tmux_info),
                pane_exists_after_probe: |tmux_info: &TmuxInfo| {
                    pane_liveness.borrow().is_alive_now(tmux_info)
                },
                has_pending_bg_run: |_: &Session| false,
            },
        )
        .expect("inspect orphaned session");

        assert_eq!(
            (
                load_session(sessions_dir.path(), "fixture-orphaned-thread").status,
                orphan_checks,
            ),
            (expected_status, vec![expected_orphan_check]),
        );
    }

    #[rstest]
    fn dry_run_reports_an_orphaned_session_without_updating_it(
        sessions_dir: TempDir,
        orphaned_codex_session: Session,
    ) {
        save_session_to(sessions_dir.path(), &orphaned_codex_session).expect("save session");

        let syncer = RecordingTmuxStatusSyncer::default();
        let updates = mark_finished_codex_sessions_with_probe(
            sessions_dir.path(),
            &syncer,
            true,
            CodexOrphanProbe {
                timeout: Duration::from_secs(30 * 60),
                tasks_root: sessions_dir.path().join("agent-bg").join("tasks"),
                read_turn_status: |_: &str, _: bool| Ok(LatestTurnStatusRead::Orphaned),
                pane_exists: |_: &TmuxInfo| Ok(false),
                pane_exists_after_probe: |_: &TmuxInfo| Ok(false),
                has_pending_bg_run: |_: &Session| false,
            },
        )
        .expect("report orphaned session");

        assert_eq!(
            (
                updates,
                load_session(sessions_dir.path(), "fixture-orphaned-thread").status,
                syncer.calls.borrow().clone(),
            ),
            (
                CodexTurnUpdates {
                    failed: 0,
                    interrupted: 0,
                    orphaned: 1,
                },
                SessionStatus::Running,
                Vec::<SyncCall>::new(),
            ),
        );
    }

    type SessionMutation = fn(&mut Session, &TmuxInfo);
    type TurnStatusRead = fn(bool) -> Result<LatestTurnStatusRead>;

    fn leave_session_unchanged(_: &mut Session, _: &TmuxInfo) {}

    fn make_session_recent(session: &mut Session, _: &TmuxInfo) {
        session.updated_at = Utc::now();
    }

    fn attach_live_pane(session: &mut Session, tmux_info: &TmuxInfo) {
        session.tmux_info = Some(tmux_info.clone());
    }

    fn add_pending_session_task(session: &mut Session, _: &TmuxInfo) {
        session
            .pending_bg_task_ids
            .insert("fixture-task".to_string());
    }

    fn add_pending_permission_request(session: &mut Session, _: &TmuxInfo) {
        session
            .pending_permission_agent_ids
            .insert("fixture-agent".to_string());
    }

    fn read_turn_status(check_orphan: bool) -> Result<LatestTurnStatusRead> {
        if check_orphan {
            Ok(LatestTurnStatusRead::Orphaned)
        } else {
            Ok(LatestTurnStatusRead::Available(Some((
                "inProgress".to_string(),
                None,
            ))))
        }
    }

    fn read_loaded_thread(_: bool) -> Result<LatestTurnStatusRead> {
        Ok(LatestTurnStatusRead::Available(Some((
            "inProgress".to_string(),
            None,
        ))))
    }

    fn read_app_server_error(_: bool) -> Result<LatestTurnStatusRead> {
        anyhow::bail!("fixture app-server unavailable");
    }

    #[rstest]
    #[case::recent_session(make_session_recent, false, false, read_turn_status, false)]
    #[case::live_pane(attach_live_pane, true, false, read_turn_status, false)]
    #[case::loaded_thread(leave_session_unchanged, false, false, read_loaded_thread, true)]
    #[case::other_app_server_error(
        leave_session_unchanged,
        false,
        false,
        read_app_server_error,
        true
    )]
    #[case::pending_session_task(add_pending_session_task, false, false, read_turn_status, false)]
    #[case::pending_permission(
        add_pending_permission_request,
        false,
        false,
        read_turn_status,
        false
    )]
    #[case::pending_background_run(leave_session_unchanged, false, true, read_turn_status, false)]
    fn does_not_end_a_codex_session_when_an_orphan_condition_is_missing(
        orphan_condition_context: OrphanConditionContext,
        #[case] mutate_session: SessionMutation,
        #[case] pane_alive: bool,
        #[case] pending_bg_run: bool,
        #[case] read_result: TurnStatusRead,
        #[case] expected_orphan_check: bool,
    ) {
        let OrphanConditionContext {
            sessions_dir,
            mut session,
            tmux_info,
        } = orphan_condition_context;
        mutate_session(&mut session, &tmux_info);
        save_session_to(sessions_dir.path(), &session).expect("save session");

        let syncer = RecordingTmuxStatusSyncer::default();
        let mut orphan_checks = Vec::new();
        let updates = mark_finished_codex_sessions_with_probe(
            sessions_dir.path(),
            &syncer,
            false,
            CodexOrphanProbe {
                timeout: Duration::from_secs(30 * 60),
                tasks_root: sessions_dir.path().join("agent-bg").join("tasks"),
                read_turn_status: |thread_id: &str, check_orphan: bool| {
                    orphan_checks.push((thread_id.to_string(), check_orphan));
                    read_result(check_orphan)
                },
                pane_exists: |_: &TmuxInfo| Ok(pane_alive),
                pane_exists_after_probe: |_: &TmuxInfo| Ok(pane_alive),
                has_pending_bg_run: |_: &Session| pending_bg_run,
            },
        )
        .expect("skip non-orphaned session");

        assert_eq!(
            (
                updates,
                load_session(sessions_dir.path(), "fixture-orphaned-thread").status,
                orphan_checks,
                syncer.calls.borrow().clone(),
            ),
            (
                CodexTurnUpdates::default(),
                SessionStatus::Running,
                vec![("fixture-orphaned-thread".to_string(), expected_orphan_check,)],
                Vec::<SyncCall>::new(),
            ),
        );
    }

    #[rstest]
    fn reader_error_does_not_stop_other_sessions(sessions_dir: TempDir) {
        for session_id in ["fixture-error-session", "fixture-failed-session"] {
            save_session_to(
                sessions_dir.path(),
                &session(
                    session_id,
                    SessionStatus::Running,
                    Engine::Codex,
                    Utc::now(),
                ),
            )
            .expect("save session");
        }

        let syncer = RecordingTmuxStatusSyncer::default();
        let mut requested_threads = Vec::new();
        let updates = mark_finished_codex_sessions_with_reader(
            sessions_dir.path(),
            &syncer,
            false,
            |thread_id| {
                requested_threads.push(thread_id.to_string());
                if thread_id == "fixture-error-session" {
                    anyhow::bail!("fixture app-server unavailable");
                }
                Ok(Some(("failed".to_string(), None)))
            },
        )
        .expect("reader failures must not fail sweep");
        requested_threads.sort();

        assert_eq!(
            (
                updates,
                load_session(sessions_dir.path(), "fixture-error-session").status,
                load_session(sessions_dir.path(), "fixture-failed-session").status,
                requested_threads,
            ),
            (
                CodexTurnUpdates {
                    failed: 1,
                    interrupted: 0,
                    orphaned: 0,
                },
                SessionStatus::Running,
                SessionStatus::Failed,
                vec![
                    "fixture-error-session".to_string(),
                    "fixture-failed-session".to_string(),
                ],
            ),
        );
    }

    fn configure_load_failure(sessions_dir: &Path, failed_session: &Session) -> String {
        let connection = Connection::open(sessions_dir.join("sessions.db"))
            .expect("session database should open");
        connection
            .execute(
                "INSERT INTO sessions (session_id, data, rev) VALUES (?1, ?2, ?3)",
                rusqlite::params![
                    failed_session.session_id,
                    store::serialize_session(failed_session).expect("serialize session"),
                    0,
                ],
            )
            .expect("invalid-ID session should be listed");

        let error = store::load_session_from(sessions_dir, &failed_session.session_id)
            .expect_err("invalid session ID should fail to load");
        format!("{error:#}")
    }

    fn configure_update_failure(sessions_dir: &Path, failed_session: &Session) -> String {
        save_session_to(sessions_dir, failed_session).expect("save session");
        let connection = Connection::open(sessions_dir.join("sessions.db"))
            .expect("session database should open");
        connection
            .execute_batch(
                "CREATE TRIGGER fail_fixture_session_update
                 BEFORE UPDATE ON sessions
                 WHEN OLD.session_id = 'fixture-update-error-session'
                 BEGIN
                     SELECT RAISE(ABORT, 'fixture update failed');
                 END;",
            )
            .expect("update failure trigger should be created");

        let error = store::update_session_in(sessions_dir, &failed_session.session_id, |_| true)
            .expect_err("trigger should fail the session update");
        format!("{error:#}")
    }

    #[rstest]
    #[case::load_failure(
        "../fixture-load-error-session",
        "load",
        configure_load_failure,
        vec!["fixture-success-session".to_string()],
    )]
    #[case::update_failure(
        "fixture-update-error-session",
        "update",
        configure_update_failure,
        vec![
            "fixture-update-error-session".to_string(),
            "fixture-success-session".to_string(),
        ],
    )]
    fn session_store_error_does_not_stop_other_sessions(
        sessions_dir: TempDir,
        #[case] failed_session_id: &str,
        #[case] operation: &str,
        #[case] configure_failure: fn(&Path, &Session) -> String,
        #[case] expected_requested_threads: Vec<String>,
    ) {
        let successful_session_id = "fixture-success-session";
        let successful_session = session(
            successful_session_id,
            SessionStatus::Running,
            Engine::Codex,
            Utc::now(),
        );
        save_session_to(sessions_dir.path(), &successful_session).expect("save session");

        let failed_session = session(
            failed_session_id,
            SessionStatus::Running,
            Engine::Codex,
            successful_session.updated_at + TimeDelta::days(1),
        );
        let expected_error = configure_failure(sessions_dir.path(), &failed_session);

        let syncer = RecordingTmuxStatusSyncer::default();
        let mut requested_threads = Vec::new();
        let (updates, warning_events) = capture_json_events(tracing::Level::WARN, || {
            mark_finished_codex_sessions_with_reader(
                sessions_dir.path(),
                &syncer,
                false,
                |thread_id| {
                    requested_threads.push(thread_id.to_string());
                    Ok(Some(("failed".to_string(), None)))
                },
            )
        });

        let actual = (
            updates.expect("session-level errors must not fail sweep"),
            load_session(sessions_dir.path(), successful_session_id).status,
            requested_threads,
            syncer.calls.borrow().clone(),
            warning_events,
        );
        let expected_sync = vec![(
            None,
            Some(SessionStatus::Failed),
            Some(successful_session_id.to_string()),
            sessions_dir.path().to_path_buf(),
        )];
        assert_eq!(
            actual,
            (
                CodexTurnUpdates {
                    failed: 1,
                    interrupted: 0,
                    orphaned: 0,
                },
                SessionStatus::Failed,
                expected_requested_threads,
                expected_sync,
                vec![json!({
                    "event": "agent.sweep.codex_session_status_failed",
                    "session": failed_session_id,
                    "operation": operation,
                    "error": expected_error,
                })],
            ),
        );
    }

    #[rstest]
    fn does_not_overwrite_a_session_updated_during_app_server_read(sessions_dir: TempDir) {
        let original_updated_at = Utc::now();
        save_session_to(
            sessions_dir.path(),
            &session(
                "fixture-thread-id",
                SessionStatus::Running,
                Engine::Codex,
                original_updated_at,
            ),
        )
        .expect("save session");
        let newer_updated_at = original_updated_at + TimeDelta::seconds(1);

        let syncer = RecordingTmuxStatusSyncer::default();
        let updates =
            mark_finished_codex_sessions_with_reader(sessions_dir.path(), &syncer, false, |_| {
                store::update_session_in(sessions_dir.path(), "fixture-thread-id", |current| {
                    current.updated_at = newer_updated_at;
                    current.last_message = Some("new response".to_string());
                    true
                })?;
                Ok(Some(("failed".to_string(), None)))
            })
            .expect("inspect turn status");
        let reloaded = load_session(sessions_dir.path(), "fixture-thread-id");

        assert_eq!(
            (
                updates,
                reloaded.status,
                reloaded.updated_at,
                reloaded.last_message,
                syncer.calls.borrow().clone(),
            ),
            (
                CodexTurnUpdates::default(),
                SessionStatus::Running,
                newer_updated_at,
                Some("new response".to_string()),
                Vec::<SyncCall>::new(),
            ),
        );
    }

    #[rstest]
    #[case::failed("failed", CodexTurnUpdates { failed: 1, interrupted: 0, orphaned: 0 })]
    #[case::interrupted("interrupted", CodexTurnUpdates { failed: 0, interrupted: 1, orphaned: 0 })]
    fn dry_run_reports_finished_turn_without_saving_or_syncing(
        sessions_dir: TempDir,
        #[case] latest_status: &str,
        #[case] expected_updates: CodexTurnUpdates,
    ) {
        save_session_to(
            sessions_dir.path(),
            &session(
                "fixture-thread-id",
                SessionStatus::Running,
                Engine::Codex,
                Utc::now(),
            ),
        )
        .expect("save session");
        let syncer = RecordingTmuxStatusSyncer::default();

        let updates =
            mark_finished_codex_sessions_with_reader(sessions_dir.path(), &syncer, true, |_| {
                Ok(Some((latest_status.to_string(), None)))
            })
            .expect("inspect turn status");

        assert_eq!(
            (
                updates,
                load_session(sessions_dir.path(), "fixture-thread-id").status,
                syncer.calls.borrow().clone(),
            ),
            (
                expected_updates,
                SessionStatus::Running,
                Vec::<SyncCall>::new()
            ),
        );
    }
}
