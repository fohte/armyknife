use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;

use anyhow::Result;
use chrono::{DateTime, Utc};
use tokio::sync::broadcast;

use super::session_enrichment::{SessionEnrichmentCache, SessionTaskMetadata};
use crate::commands::agent::store;
use crate::commands::agent::types::Session;
use crate::commands::agent::wait::Lookup;
use crate::infra::tq::{TqChangeEvent, TqChangeResource, TqEvent};

mod group_updates;
mod resolution;
pub(super) use resolution::sessions_for_task;
pub(super) use resolution::target_views;
use resolution::{continue_message, failure_reason, wait_resolution, with_requested_changes};

pub(super) const CONTINUE_MESSAGE: &str = "The blockers are done. Continue with the task.";

trait WaitMetadataSource {
    fn fresh_metadata<'a, S>(
        &'a self,
        sessions: &'a [S],
    ) -> impl Future<Output = (SessionTaskMetadata, HashSet<String>)> + Send + 'a
    where
        S: Borrow<Session> + Sync + 'a;

    fn metadata<'a, S>(
        &'a self,
        sessions: &'a [S],
    ) -> impl Future<Output = SessionTaskMetadata> + Send + 'a
    where
        S: Borrow<Session> + Sync + 'a;

    fn pull_request_states(&self) -> Arc<Lookup>;
}

impl WaitMetadataSource for SessionEnrichmentCache {
    fn fresh_metadata<'a, S>(
        &'a self,
        sessions: &'a [S],
    ) -> impl Future<Output = (SessionTaskMetadata, HashSet<String>)> + Send + 'a
    where
        S: Borrow<Session> + Sync + 'a,
    {
        self.task_metadata_with_fresh_blocker_task_ids(sessions)
    }

    fn metadata<'a, S>(
        &'a self,
        sessions: &'a [S],
    ) -> impl Future<Output = SessionTaskMetadata> + Send + 'a
    where
        S: Borrow<Session> + Sync + 'a,
    {
        self.task_metadata(sessions)
    }

    fn pull_request_states(&self) -> Arc<Lookup> {
        SessionEnrichmentCache::pull_request_states(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaitResolution {
    Waiting,
    Resolved,
    Failed,
}

pub(super) fn should_handle_tq_event(event: &TqEvent) -> bool {
    matches!(
        event,
        TqEvent::Connected
            | TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task
                    | TqChangeResource::Github
                    | TqChangeResource::Unknown,
                ..
            })
    )
}

pub(super) async fn invalidate_blockers_for_tq_event(
    event: &TqEvent,
    enrichment: &SessionEnrichmentCache,
) {
    if !should_handle_tq_event(event) {
        return;
    }
    if let TqEvent::Change(change) = event
        && matches!(
            change.resource,
            TqChangeResource::Task | TqChangeResource::Github
        )
    {
        let references = change
            .id
            .iter()
            .chain(change.task_ids.iter().flatten())
            .collect::<HashSet<_>>();
        if references.is_empty() {
            enrichment.invalidate_all_blockers().await;
        } else {
            for reference in references {
                enrichment
                    .invalidate_blocker_parents_for_reference(reference)
                    .await;
            }
        }
    }
}

pub(super) async fn handle_waits(
    read_store: store::WatchWebReadStore,
    enrichment: &SessionEnrichmentCache,
    session_store_events: broadcast::Receiver<()>,
    resume_pending: super::actions::PendingSessionResumes,
    runtime: std::sync::Arc<dyn super::actions::ActionRuntime>,
    session_action_locks: super::actions::SessionActionLocks,
) {
    let sessions_dir = match store::sessions_dir() {
        Ok(path) => path,
        Err(error) => {
            tracing::warn!(%error, "failed to locate sessions for until-done waits");
            return;
        }
    };
    handle_waits_from(
        &sessions_dir,
        &read_store,
        enrichment,
        session_store_events,
        resume_pending,
        runtime,
        session_action_locks,
    )
    .await;
}

/// All saved waits, and the sessions among their waiters that can still be
/// resumed.
pub(super) async fn load_waits(
    read_store: store::WatchWebReadStore,
) -> Option<(Vec<store::WatchWebUntilDoneWait>, Vec<Session>)> {
    match tokio::task::spawn_blocking({
        move || -> Result<_> {
            let waits = read_store.watch_web_until_done_waits()?;
            let closed_session_ids = read_store.closed_session_ids()?;
            let waiting_sessions = waits
                .iter()
                .filter_map(|wait| match read_store.load_session(&wait.session_id) {
                    Ok(Some(session))
                        if session.archived_at.is_none()
                            && !closed_session_ids.contains(&session.session_id) =>
                    {
                        Some(Ok(session))
                    }
                    Ok(Some(_)) => None,
                    Ok(None) => None,
                    Err(error) => Some(Err(error)),
                })
                .collect::<Result<Vec<_>>>()?;
            Ok((waits, waiting_sessions))
        }
    })
    .await
    {
        Ok(Ok(data)) => Some(data),
        Ok(Err(error)) => {
            tracing::warn!(%error, "failed to load until-done waits and sessions");
            None
        }
        Err(error) => {
            tracing::warn!(%error, "failed to join until-done wait load");
            None
        }
    }
}

async fn handle_waits_from(
    sessions_dir: &std::path::Path,
    read_store: &store::WatchWebReadStore,
    metadata_source: &impl WaitMetadataSource,
    session_store_events: broadcast::Receiver<()>,
    resume_pending: super::actions::PendingSessionResumes,
    runtime: std::sync::Arc<dyn super::actions::ActionRuntime>,
    session_action_locks: super::actions::SessionActionLocks,
) {
    let Some((waits, waiting_sessions)) = load_waits(read_store.clone()).await else {
        return;
    };
    if waiting_sessions.is_empty() {
        return;
    }
    let waiting_sessions_by_id = waiting_sessions
        .iter()
        .map(|session| (session.session_id.as_str(), session))
        .collect::<HashMap<_, _>>();
    let (metadata, fresh_task_ids) = metadata_source.fresh_metadata(&waiting_sessions).await;
    let pull_request_states = metadata_source.pull_request_states();

    let mut sibling_context = None;
    let mut failed_task_ids = HashSet::new();
    for wait in &waits {
        let Some(session) = waiting_sessions_by_id.get(wait.session_id.as_str()) else {
            continue;
        };
        if !fresh_task_ids.contains(&wait.task_id) {
            continue;
        }
        let blockers = metadata
            .blockers
            .get(&wait.task_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let blockers = with_requested_changes(blockers, wait, session, &pull_request_states);
        let Some(resolution) =
            wait_resolution(&blockers, &wait.targets, wait.registered_at.is_some())
        else {
            continue;
        };
        if resolution == WaitResolution::Waiting {
            continue;
        }

        if sibling_context.is_none() {
            sibling_context = match load_sibling_context(read_store.clone(), metadata_source).await
            {
                Ok(context) => Some(context),
                Err(error) => {
                    tracing::warn!(%error, "failed to load sessions related to an until-done wait");
                    return;
                }
            };
        }
        let Some((all_sessions, all_states, all_metadata)) = sibling_context.as_ref() else {
            continue;
        };
        let target_views = target_views(&blockers, &wait.targets);
        let same_task_sessions =
            sessions_for_task(&wait.task_id, all_sessions, all_states, &all_metadata.links);
        let mut same_task_sessions = same_task_sessions;
        if !same_task_sessions.contains(&wait.session_id) {
            same_task_sessions.push(wait.session_id.clone());
        }
        if resolution == WaitResolution::Failed && !failed_task_ids.insert(wait.task_id.clone()) {
            continue;
        }
        let mut session_action_guards = Vec::new();
        if resolution == WaitResolution::Failed {
            for session_id in &same_task_sessions {
                session_action_guards.push(
                    super::actions::lock_session_action(&session_action_locks, session_id).await,
                );
            }
        }
        let expected_targets = wait.targets.clone();
        let continuation_task_id = wait.task_id.clone();
        let task_id = wait.task_id.clone();
        let session_store_events = session_store_events.resubscribe();
        let resume_pending = resume_pending.clone();
        let runtime = std::sync::Arc::clone(&runtime);
        let continuation_session_action_locks = session_action_locks.clone();
        let message = continue_message(&target_views);
        let continue_session = move || async move {
            let Some((occurred_at, action_guard, delivery_lock)) =
                super::actions::continue_until_done(super::actions::UntilDoneContinuation {
                    sessions_dir,
                    session_action_locks: continuation_session_action_locks,
                    session: (**session).clone(),
                    task_id: &continuation_task_id,
                    targets: &expected_targets,
                    message: &message,
                    session_store_events,
                    resume_pending,
                    runtime,
                })
                .await?
            else {
                return Ok(None);
            };
            Ok(Some((occurred_at, (action_guard, delivery_lock))))
        };
        let completion =
            apply_wait_resolution(resolution, &task_id, target_views, continue_session).await;
        let (result, continuation_guard) = match completion {
            Some(completion) => completion,
            None => continue,
        };
        let failed = result.outcome == store::WatchWebUntilDoneOutcome::Failed;
        if failed && session_action_guards.is_empty() {
            for session_id in &same_task_sessions {
                session_action_guards.push(
                    super::actions::lock_session_action(&session_action_locks, session_id).await,
                );
            }
        }
        let sessions_dir_for_finish = sessions_dir.to_owned();
        let persisted_session_id = wait.session_id.clone();
        let persisted_task_id = task_id.clone();
        let persisted_targets = wait.targets.clone();
        let result_for_finish = result.clone();
        let persisted = tokio::task::spawn_blocking(move || {
            store::finish_watch_web_until_done_from(
                &sessions_dir_for_finish,
                &persisted_session_id,
                &persisted_task_id,
                Some(&persisted_targets),
                Some(&result_for_finish),
                failed,
            )
        })
        .await;
        match persisted {
            Ok(Ok(true)) => {}
            Ok(Ok(false)) => continue,
            Ok(Err(error)) => {
                tracing::warn!(%error, session_id = %wait.session_id, "failed to persist an until-done result");
                continue;
            }
            Err(error) => {
                tracing::warn!(%error, session_id = %wait.session_id, "failed to join until-done result persistence");
                continue;
            }
        }
        let mut delivery_lock = None;
        if let Some((guard, lock)) = continuation_guard {
            session_action_guards.push(guard);
            delivery_lock = Some(lock);
        }
        group_updates::update_related_sessions(
            group_updates::RelatedSessionUpdates {
                sessions_dir,
                task_id: &wait.task_id,
                primary_session_id: &wait.session_id,
                same_task_sessions: &same_task_sessions,
                waits: &waits,
                result: &result,
                failed,
            },
            &mut session_action_guards,
            &session_action_locks,
        )
        .await;
        let _delivery_lock = delivery_lock;
    }
}

async fn load_sibling_context(
    read_store: store::WatchWebReadStore,
    metadata_source: &impl WaitMetadataSource,
) -> Result<(
    Vec<Arc<Session>>,
    Vec<store::WatchWebSessionState>,
    SessionTaskMetadata,
)> {
    let (sessions, states) = tokio::task::spawn_blocking({
        move || {
            Ok::<_, anyhow::Error>((
                read_store.list_all_sessions()?,
                read_store.watch_web_session_states()?,
            ))
        }
    })
    .await??;
    let metadata = metadata_source.metadata(&sessions).await;
    Ok((sessions, states, metadata))
}

async fn apply_wait_resolution<G, Continue, ContinueFuture>(
    resolution: WaitResolution,
    task_id: &str,
    targets: Vec<store::WatchWebUntilDoneTarget>,
    continue_session: Continue,
) -> Option<(store::WatchWebUntilDoneResult, Option<G>)>
where
    Continue: FnOnce() -> ContinueFuture,
    ContinueFuture: Future<Output = Result<Option<(DateTime<Utc>, G)>>>,
{
    let (outcome, occurred_at, guard, reason) = match resolution {
        WaitResolution::Resolved => match continue_session().await {
            Ok(Some((occurred_at, guard))) => (
                store::WatchWebUntilDoneOutcome::Resumed,
                occurred_at,
                Some(guard),
                None,
            ),
            Ok(None) => return None,
            Err(error) => (
                store::WatchWebUntilDoneOutcome::Failed,
                Utc::now(),
                None,
                Some(format!("Continuation failed: {error:#}")),
            ),
        },
        WaitResolution::Failed => (
            store::WatchWebUntilDoneOutcome::Failed,
            Utc::now(),
            None,
            Some(failure_reason(&targets)),
        ),
        WaitResolution::Waiting => return None,
    };
    let result = store::WatchWebUntilDoneResult {
        outcome,
        task_id: task_id.to_owned(),
        targets,
        occurred_at,
        reason,
    };
    Some((result, guard))
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
    use std::path::{Path, PathBuf};
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};

    use chrono::TimeZone;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::tq_session_tasks::SessionTask;
    use crate::commands::agent::types::{Engine, SessionStatus, TmuxInfo};
    use crate::commands::agent::wait::testing::changes_requested_pull_request;
    use crate::commands::agent::watch_web::actions::resume::{
        RetryResumeError, RetryResumeOutcome,
    };
    use crate::commands::agent::watch_web::actions::{
        ActionRuntime, CodexDeliveries, CommandResult,
    };
    use crate::commands::agent::watch_web::blockers::{
        SessionBlockerKind, SessionBlockerState, SessionBlockerView,
    };
    use crate::commands::agent::watch_web::messages::queued_prompt;
    use crate::commands::agent::watch_web::session_enrichment::SessionTaskMetadata;

    fn blocker(state: SessionBlockerState) -> SessionBlockerView {
        SessionBlockerView {
            kind: SessionBlockerKind::GithubPullRequest,
            title: "Sample pull request".to_owned(),
            url: Some("https://github.com/sample/project/pull/3".to_owned()),
            state,
            condition: None,
            references: vec!["https://github.com/sample/project/pull/3".to_owned()],
        }
    }

    #[derive(Clone)]
    struct StaticMetadataSource {
        task_id: String,
        blockers: Vec<SessionBlockerView>,
        pull_request_states: Arc<Lookup>,
    }

    impl StaticMetadataSource {
        fn metadata<S: Borrow<Session>>(&self, sessions: &[S]) -> SessionTaskMetadata {
            let links = sessions
                .iter()
                .map(|session| {
                    let session = <S as Borrow<Session>>::borrow(session);
                    (
                        session.session_id.clone(),
                        vec![SessionTask {
                            task_id: self.task_id.clone(),
                            task_number: 7,
                            task_title: "Sample task".to_owned(),
                            parent_task_id: None,
                            is_closed: false,
                        }],
                    )
                })
                .collect();
            SessionTaskMetadata {
                links,
                blockers: HashMap::from([(self.task_id.clone(), self.blockers.clone())]),
                ..SessionTaskMetadata::default()
            }
        }
    }

    impl WaitMetadataSource for StaticMetadataSource {
        async fn fresh_metadata<S>(&self, sessions: &[S]) -> (SessionTaskMetadata, HashSet<String>)
        where
            S: Borrow<Session> + Sync,
        {
            (
                self.metadata(sessions),
                HashSet::from([self.task_id.clone()]),
            )
        }

        async fn metadata<S>(&self, sessions: &[S]) -> SessionTaskMetadata
        where
            S: Borrow<Session> + Sync,
        {
            self.metadata(sessions)
        }

        fn pull_request_states(&self) -> Arc<Lookup> {
            Arc::clone(&self.pull_request_states)
        }
    }

    struct TestRuntime {
        sessions_dir: PathBuf,
        calls: Arc<Mutex<Vec<&'static str>>>,
        sent: Mutex<Vec<String>>,
        resume_fails: bool,
        send_fails: bool,
        codex_deliveries: CodexDeliveries,
        store_events: tokio::sync::broadcast::Sender<()>,
    }

    impl ActionRuntime for TestRuntime {
        fn include_pending_status(&self, _session: &mut Session) {}
        fn include_restart_blocking_status(&self, _session: &mut Session) {}

        fn codex_thread_is_idle(&self, _session_id: &str) -> bool {
            true
        }

        fn codex_running_turn(
            &self,
            _thread_id: &str,
        ) -> crate::commands::agent::codex_steer::RunningTurn {
            crate::commands::agent::codex_steer::RunningTurn::Idle
        }

        fn resume_session(&self, session: &Session) -> anyhow::Result<Option<String>> {
            self.calls.lock().unwrap().push("resume");
            if self.resume_fails {
                anyhow::bail!("synthetic resume failure");
            }
            let lock = store::lock_session_for_update(&self.sessions_dir, &session.session_id)?;
            let mut current = lock
                .load()?
                .ok_or_else(|| anyhow::anyhow!("fixture session disappeared"))?;
            current.status = SessionStatus::Running;
            if let Some(tmux_info) = current.tmux_info.as_mut() {
                tmux_info.pane_id = "%9".to_owned();
            }
            lock.record_watch_web_session_start(true)?;
            lock.save(&current)?;
            let _ = self.store_events.send(());
            Ok(Some("%9".to_owned()))
        }

        fn retry_resume(
            &self,
            _session: &Session,
            _check_generation: &mut dyn FnMut() -> Result<bool, RetryResumeError>,
        ) -> std::result::Result<RetryResumeOutcome, RetryResumeError> {
            Ok(RetryResumeOutcome::Retried)
        }

        fn send_message(&self, _session: &Session, content: &str) -> anyhow::Result<Option<u32>> {
            self.calls.lock().unwrap().push("send");
            self.sent.lock().unwrap().push(content.to_owned());
            if self.send_fails {
                anyhow::bail!("synthetic send failure");
            }
            Ok(None)
        }

        fn codex_deliveries(&self) -> &CodexDeliveries {
            &self.codex_deliveries
        }

        fn execute_command(
            &self,
            _cwd: &Path,
            _command: &str,
            _timeout: Option<std::time::Duration>,
            _control: &std::sync::Arc<crate::commands::agent::watch_web::actions::CommandControl>,
        ) -> anyhow::Result<CommandResult> {
            Ok(CommandResult {
                exit_code: 0,
                output: String::new(),
                timed_out: false,
            })
        }

        fn rewind_session(
            &self,
            _sessions_dir: &Path,
            _session: &Session,
            _message_id: &str,
            _mode: crate::commands::agent::watch_web::rewind::RewindMode,
        ) -> anyhow::Result<String> {
            Ok("sample-message".to_owned())
        }

        fn restart_session(&self, _sessions_dir: &Path, _session: &Session) -> anyhow::Result<()> {
            Ok(())
        }

        fn restart_session_when_idle(
            &self,
            _sessions_dir: &Path,
            _session: &Session,
        ) -> anyhow::Result<bool> {
            Ok(false)
        }

        fn pane_current_command(&self, _tmux_info: &TmuxInfo) -> Option<String> {
            None
        }

        fn capture_pane(&self, _tmux_info: &TmuxInfo) -> anyhow::Result<String> {
            Ok(String::new())
        }

        fn pane_location(&self, _tmux_info: &TmuxInfo) -> Option<String> {
            None
        }

        fn send_claude_escape_if_agent_is_running(
            &self,
            _tmux_info: &TmuxInfo,
            _current_command: &str,
        ) -> anyhow::Result<bool> {
            Ok(false)
        }

        fn claude_turn_status(
            &self,
            _session_id: &str,
        ) -> Option<crate::commands::agent::claude_registry::TurnStatus> {
            None
        }

        fn interrupt_codex(&self, _thread_id: &str) -> anyhow::Result<()> {
            Ok(())
        }

        fn focus(&self, _tmux_info: &TmuxInfo) -> anyhow::Result<()> {
            Ok(())
        }

        fn sync_read_status(&self, _pane_id: &str, _sessions_dir: &Path) {}

        fn close_session<'a>(
            &'a self,
            _session: &'a Session,
            _keep_worktree: bool,
            _stop_and_close: bool,
            _close_children: Option<bool>,
            _discard: Option<crate::shared::worktree_delete::discard::ConfirmedDiscards>,
        ) -> Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send + 'a>> {
            Box::pin(async { Ok(()) })
        }

        fn merge_pull_request<'a>(
            &'a self,
            _owner: &'a str,
            _repo: &'a str,
            _pr_number: u64,
            _expected_head_sha: &'a str,
        ) -> Pin<
            Box<
                dyn Future<Output = anyhow::Result<crate::commands::gh::WatchWebPrMergeResult>>
                    + Send
                    + 'a,
            >,
        > {
            Box::pin(async { Ok(crate::commands::gh::WatchWebPrMergeResult::Merged) })
        }
    }

    fn session(session_id: &str, status: SessionStatus, archived: bool) -> Session {
        Session {
            launch_id: None,
            session_id: session_id.to_owned(),
            archived_at: archived.then(Utc::now),
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: BTreeSet::new(),
            web_uis: Vec::new(),
            pending_human_review_ids: BTreeSet::new(),
            cwd: PathBuf::from("/workspace/sample"),
            transcript_path: None,
            tty: None,
            tmux_info: Some(TmuxInfo {
                session_name: "sample".to_owned(),
                window_name: "sample".to_owned(),
                window_index: 0,
                pane_id: "%2".to_owned(),
                socket_path: None,
            }),
            status,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc.timestamp_opt(1_234_567, 0).unwrap(),
            updated_at: Utc.timestamp_opt(1_234_567, 0).unwrap(),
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
            engine: Engine::Codex,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    async fn run_wait_handler(
        sessions_dir: &Path,
        runtime: Arc<TestRuntime>,
        source: &StaticMetadataSource,
    ) {
        let read_store = store::WatchWebReadStore::open(sessions_dir);
        run_wait_handler_with_store(sessions_dir, &read_store, runtime, source).await;
    }

    async fn run_wait_handler_with_store(
        sessions_dir: &Path,
        read_store: &store::WatchWebReadStore,
        runtime: Arc<TestRuntime>,
        source: &StaticMetadataSource,
    ) {
        handle_waits_from(
            sessions_dir,
            read_store,
            source,
            runtime.store_events.subscribe(),
            super::super::actions::PendingSessionResumes::new(
                super::super::EnrichmentUpdates::new(),
            ),
            runtime,
            super::super::actions::SessionActionLocks::default(),
        )
        .await;
    }

    fn save_wait(sessions_dir: &Path, session: &Session, task_id: &str, target: &str) {
        store::save_session_to(sessions_dir, session).expect("session should save");
        store::set_watch_web_later_after_until_done_in(
            sessions_dir,
            &session.session_id,
            task_id,
            &[target.to_owned()],
            session.updated_at,
            session.updated_at,
        )
        .expect("until-done wait should save");
    }

    #[fixture]
    fn temp_sessions_dir() -> TempDir {
        TempDir::new().expect("temporary sessions directory should be created")
    }

    fn setup_waiter(
        sessions_dir: &Path,
        session_id: &str,
        status: SessionStatus,
        archived: bool,
        blocker_state: SessionBlockerState,
        resume_fails: bool,
        send_fails: bool,
    ) -> (Arc<TestRuntime>, StaticMetadataSource) {
        let session = session(session_id, status, archived);
        save_wait(
            sessions_dir,
            &session,
            "sample-task",
            "https://github.com/sample/project/pull/3",
        );
        let (store_events, _) = tokio::sync::broadcast::channel(8);
        let runtime = Arc::new(TestRuntime {
            sessions_dir: sessions_dir.to_owned(),
            calls: Arc::new(Mutex::new(Vec::new())),
            sent: Mutex::new(Vec::new()),
            resume_fails,
            send_fails,
            codex_deliveries: CodexDeliveries::default(),
            store_events,
        });
        (runtime, metadata_source(blocker_state))
    }

    #[tokio::test]
    async fn load_waits_reuses_the_connection_after_sessions_dir_is_moved() {
        let temp_dir = TempDir::new().expect("temporary directory should be created");
        let sessions_dir = temp_dir.path().join("sessions");
        std::fs::create_dir(&sessions_dir).expect("sessions directory should be created");
        let session = session("sample-session", SessionStatus::Running, false);
        let target = "https://github.com/sample/project/pull/3";
        save_wait(&sessions_dir, &session, "sample-task", target);

        let expected = (
            vec![store::WatchWebUntilDoneWait {
                session_id: session.session_id.clone(),
                task_id: "sample-task".to_owned(),
                targets: vec![target.to_owned()],
                registered_at: Some(session.updated_at),
            }],
            vec![session],
        );
        let read_store = store::WatchWebReadStore::open(&sessions_dir);
        let first = load_waits(read_store.clone()).await;

        let moved_sessions_dir = temp_dir.path().join("moved-sessions");
        std::fs::rename(&sessions_dir, &moved_sessions_dir)
            .expect("sessions directory should move while its database is open");
        let second = load_waits(read_store).await;

        assert_eq!((first, second), (Some(expected.clone()), Some(expected)));
    }

    fn normalize_result_time(
        result: Option<store::WatchWebUntilDoneResult>,
    ) -> Option<store::WatchWebUntilDoneResult> {
        result.map(|mut result| {
            result.occurred_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
            result
        })
    }

    fn latest_result(
        sessions_dir: &Path,
        session_id: &str,
    ) -> Option<store::WatchWebUntilDoneResult> {
        store::WatchWebReadStore::open(sessions_dir)
            .watch_web_latest_until_done_results(&[session_id.to_owned()])
            .expect("until-done results should load")
            .into_iter()
            .next()
            .map(|(_, result)| result)
    }

    fn expected_result(
        outcome: store::WatchWebUntilDoneOutcome,
        occurred_at: chrono::DateTime<Utc>,
        reason: Option<&str>,
    ) -> store::WatchWebUntilDoneResult {
        store::WatchWebUntilDoneResult {
            outcome,
            task_id: "sample-task".to_owned(),
            targets: vec![store::WatchWebUntilDoneTarget {
                id: "https://github.com/sample/project/pull/3".to_owned(),
                kind: "github_pull_request".to_owned(),
                reference: "https://github.com/sample/project/pull/3".to_owned(),
                title: "Sample pull request".to_owned(),
                url: Some("https://github.com/sample/project/pull/3".to_owned()),
                state: "resolved".to_owned(),
                condition: None,
            }],
            occurred_at,
            reason: reason.map(str::to_owned),
        }
    }

    fn metadata_source(state: SessionBlockerState) -> StaticMetadataSource {
        StaticMetadataSource {
            task_id: "sample-task".to_owned(),
            blockers: vec![blocker(state)],
            pull_request_states: Arc::default(),
        }
    }

    const PULL_REQUEST_URL: &str = "https://github.com/sample/project/pull/3";

    /// Changes requested on the pull request of `blocker`, `seconds` after the
    /// waits of `session` fixtures were registered.
    fn changes_requested_after(seconds: i64) -> Lookup {
        let query = crate::infra::github::PrNumberQuery::from_github_url(PULL_REQUEST_URL)
            .expect("fixture URL should name a pull request");
        let requested_at = Utc.timestamp_opt(1_234_567 + seconds, 0).unwrap();
        Lookup {
            github: HashMap::from([(query, changes_requested_pull_request(requested_at))]),
            ..Lookup::default()
        }
    }

    fn creator(session_id: &str, status: SessionStatus) -> Session {
        Session {
            created_pr_urls: vec![PULL_REQUEST_URL.to_owned()],
            ..session(session_id, status, false)
        }
    }

    #[rstest]
    #[case::requested_after_registration(1, None, true)]
    #[case::requested_before_registration(-1, None, false)]
    #[case::requested_between_the_registrations_of_two_creators(1, Some(2), true)]
    #[tokio::test]
    async fn changes_requested_ends_only_a_creators_merge_wait_registered_before_it(
        temp_sessions_dir: TempDir,
        #[case] seconds: i64,
        // `None` if the other session did not create the pull request.
        #[case] other_creator_registered_after: Option<i64>,
        #[case] ends: bool,
    ) {
        let creating = creator("creating-session", SessionStatus::Ended);
        let other = match other_creator_registered_after {
            Some(after) => Session {
                updated_at: creating.updated_at + chrono::Duration::seconds(after),
                ..creator("other-session", SessionStatus::Stopped)
            },
            None => session("other-session", SessionStatus::Stopped, false),
        };
        for session in [&creating, &other] {
            save_wait(
                temp_sessions_dir.path(),
                session,
                "sample-task",
                PULL_REQUEST_URL,
            );
        }
        let (store_events, _) = tokio::sync::broadcast::channel(8);
        let runtime = Arc::new(TestRuntime {
            sessions_dir: temp_sessions_dir.path().to_owned(),
            calls: Arc::new(Mutex::new(Vec::new())),
            sent: Mutex::new(Vec::new()),
            resume_fails: false,
            send_fails: false,
            codex_deliveries: CodexDeliveries::default(),
            store_events,
        });
        let source = StaticMetadataSource {
            pull_request_states: Arc::new(changes_requested_after(seconds)),
            ..metadata_source(SessionBlockerState::Waiting)
        };

        run_wait_handler(temp_sessions_dir.path(), Arc::clone(&runtime), &source).await;

        let waiting_targets = |session_id: &str| {
            store::watch_web_session_state_from(temp_sessions_dir.path(), session_id)
                .expect("state should load")
                .and_then(|state| state.until_done_targets)
        };
        let mut resumed = expected_result(
            store::WatchWebUntilDoneOutcome::Resumed,
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
            None,
        );
        resumed.targets[0].condition = Some(store::WatchWebTargetCondition::ChangesRequested);
        let still_waiting = Some(vec![PULL_REQUEST_URL.to_owned()]);
        assert_eq!(
            (
                normalize_result_time(latest_result(temp_sessions_dir.path(), "creating-session")),
                latest_result(temp_sessions_dir.path(), "other-session"),
                waiting_targets("creating-session"),
                waiting_targets("other-session"),
                runtime.calls.lock().unwrap().clone(),
            ),
            (
                ends.then_some(resumed),
                None,
                still_waiting.clone().filter(|_| !ends),
                still_waiting,
                if ends { vec!["resume", "send"] } else { vec![] },
            ),
        );
    }

    #[rstest]
    #[case::still_open(
        SessionBlockerState::Waiting,
        SessionBlockerState::Resolved,
        Some(store::WatchWebTargetCondition::ChangesRequested)
    )]
    #[case::cleared_by_tq(SessionBlockerState::Resolved, SessionBlockerState::Resolved, None)]
    #[case::failed_in_tq(SessionBlockerState::Failed, SessionBlockerState::Failed, None)]
    fn requested_changes_leave_what_tq_has_settled(
        #[case] in_tq: SessionBlockerState,
        #[case] state: SessionBlockerState,
        #[case] condition: Option<store::WatchWebTargetCondition>,
    ) {
        let session = creator("sample-session", SessionStatus::Stopped);
        let wait = store::WatchWebUntilDoneWait {
            session_id: session.session_id.clone(),
            task_id: "sample-task".to_owned(),
            targets: vec![PULL_REQUEST_URL.to_owned()],
            registered_at: Some(session.updated_at),
        };

        assert_eq!(
            with_requested_changes(
                &[blocker(in_tq)],
                &wait,
                &session,
                &changes_requested_after(1),
            ),
            vec![SessionBlockerView {
                condition,
                ..blocker(state)
            }],
        );
    }

    fn approval_blocker(
        number: u64,
        state: SessionBlockerState,
        condition: store::WatchWebTargetCondition,
    ) -> SessionBlockerView {
        let url = format!("https://github.com/sample/project/pull/{number}");
        SessionBlockerView {
            url: Some(url.clone()),
            condition: Some(condition),
            references: vec![format!("approved:{url}")],
            ..blocker(state)
        }
    }

    fn approval_result_target(
        number: u64,
        state: &str,
        condition: store::WatchWebTargetCondition,
    ) -> store::WatchWebUntilDoneTarget {
        let url = format!("https://github.com/sample/project/pull/{number}");
        store::WatchWebUntilDoneTarget {
            id: url.clone(),
            kind: "github_pull_request".to_owned(),
            reference: format!("approved:{url}"),
            title: "Sample pull request".to_owned(),
            url: Some(url),
            state: state.to_owned(),
            condition: Some(condition),
        }
    }

    #[rstest]
    #[tokio::test]
    async fn changes_requested_resumes_an_approval_wait_while_another_target_waits(
        temp_sessions_dir: TempDir,
    ) {
        use store::WatchWebTargetCondition::{Approved, ChangesRequested};

        let (runtime, mut source) = setup_waiter(
            temp_sessions_dir.path(),
            "sample-session",
            SessionStatus::Ended,
            false,
            SessionBlockerState::Waiting,
            false,
            false,
        );
        let targets = [
            "approved:https://github.com/sample/project/pull/3".to_owned(),
            "approved:https://github.com/sample/project/pull/4".to_owned(),
        ];
        let registered_at = Utc.timestamp_opt(1_234_567, 0).unwrap();
        store::set_watch_web_later_after_until_done_in(
            temp_sessions_dir.path(),
            "sample-session",
            "sample-task",
            &targets,
            registered_at,
            registered_at,
        )
        .expect("until-done wait should save");
        source.blockers = vec![
            approval_blocker(3, SessionBlockerState::Resolved, ChangesRequested),
            approval_blocker(4, SessionBlockerState::Waiting, Approved),
        ];

        run_wait_handler(temp_sessions_dir.path(), Arc::clone(&runtime), &source).await;

        let sent = runtime.sent.lock().unwrap().clone();
        let message_id = sent
            .first()
            .and_then(|content| queued_prompt::id_from_content(content))
            .expect("sent message should carry its id")
            .to_owned();
        let message = "The wait is over because changes were requested on https://github.com/sample/project/pull/3. Address the review, or decide how to proceed.";

        assert_eq!(
            (
                normalize_result_time(latest_result(temp_sessions_dir.path(), "sample-session")),
                runtime.calls.lock().unwrap().clone(),
                sent,
            ),
            (
                Some(store::WatchWebUntilDoneResult {
                    outcome: store::WatchWebUntilDoneOutcome::Resumed,
                    task_id: "sample-task".to_owned(),
                    targets: vec![
                        approval_result_target(3, "resolved", ChangesRequested),
                        approval_result_target(4, "waiting", Approved),
                    ],
                    occurred_at: Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
                    reason: None,
                }),
                vec!["resume", "send"],
                vec![queued_prompt::add_id_marker(message, &message_id)],
            ),
        );
    }

    #[rstest]
    #[case::ends_the_wait(SessionBlockerState::Waiting, true, WaitResolution::Resolved)]
    #[case::failure_wins(SessionBlockerState::Failed, true, WaitResolution::Failed)]
    #[case::wait_without_registration_time(
        SessionBlockerState::Resolved,
        false,
        WaitResolution::Waiting
    )]
    fn wait_resolution_with_changes_requested(
        #[case] other_state: SessionBlockerState,
        #[case] counts_changes_requested: bool,
        #[case] expected: WaitResolution,
    ) {
        use store::WatchWebTargetCondition::{Approved, ChangesRequested};

        let blockers = [
            approval_blocker(3, SessionBlockerState::Resolved, ChangesRequested),
            approval_blocker(4, other_state, Approved),
        ];
        let targets = blockers
            .iter()
            .flat_map(|blocker| blocker.references.clone())
            .collect::<Vec<_>>();

        assert_eq!(
            wait_resolution(&blockers, &targets, counts_changes_requested),
            Some(expected),
        );
    }

    #[rstest]
    #[case::blockers_done(
        &[store::WatchWebTargetCondition::Approved],
        "The blockers are done. Continue with the task."
    )]
    #[case::changes_requested(
        &[
            store::WatchWebTargetCondition::ChangesRequested,
            store::WatchWebTargetCondition::Approved,
        ],
        "The wait is over because changes were requested on https://github.com/sample/project/pull/1. Address the review, or decide how to proceed."
    )]
    fn continue_message_says_why_the_wait_ended(
        #[case] conditions: &[store::WatchWebTargetCondition],
        #[case] expected: &str,
    ) {
        let targets = (1..)
            .zip(conditions)
            .map(|(number, condition)| approval_result_target(number, "resolved", *condition))
            .collect::<Vec<_>>();

        assert_eq!(continue_message(&targets), expected);
    }

    #[rstest]
    #[tokio::test]
    async fn resolved_wait_resumes_and_sends_once_across_rechecks(temp_sessions_dir: TempDir) {
        let (runtime, source) = setup_waiter(
            temp_sessions_dir.path(),
            "sample-session",
            SessionStatus::Ended,
            false,
            SessionBlockerState::Resolved,
            false,
            false,
        );
        let read_store = store::WatchWebReadStore::open(temp_sessions_dir.path());

        run_wait_handler_with_store(
            temp_sessions_dir.path(),
            &read_store,
            Arc::clone(&runtime),
            &source,
        )
        .await;
        run_wait_handler_with_store(
            temp_sessions_dir.path(),
            &read_store,
            Arc::clone(&runtime),
            &source,
        )
        .await;

        let actual = (
            normalize_result_time(latest_result(temp_sessions_dir.path(), "sample-session")),
            store::WatchWebReadStore::open(temp_sessions_dir.path())
                .watch_web_until_done_waits()
                .expect("waits should load"),
            runtime.calls.lock().unwrap().clone(),
        );
        let expected = (
            Some(expected_result(
                store::WatchWebUntilDoneOutcome::Resumed,
                Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
                None,
            )),
            Vec::new(),
            vec!["resume", "send"],
        );

        assert_eq!(actual, expected);
    }

    #[rstest]
    #[case::resume(
        SessionStatus::Ended,
        true,
        false,
        vec!["resume"],
        "Continuation failed: failed to resume the waiting session: synthetic resume failure",
    )]
    #[case::send(
        SessionStatus::WaitingInput,
        false,
        true,
        vec!["send"],
        "Continuation failed: failed to send continuation: synthetic send failure",
    )]
    #[tokio::test]
    async fn continuation_failure_is_recorded_and_not_retried(
        temp_sessions_dir: TempDir,
        #[case] status: SessionStatus,
        #[case] resume_fails: bool,
        #[case] send_fails: bool,
        #[case] expected_calls: Vec<&'static str>,
        #[case] expected_reason: &str,
    ) {
        let (runtime, source) = setup_waiter(
            temp_sessions_dir.path(),
            "sample-session",
            status,
            false,
            SessionBlockerState::Resolved,
            resume_fails,
            send_fails,
        );
        let read_store = store::WatchWebReadStore::open(temp_sessions_dir.path());

        run_wait_handler_with_store(
            temp_sessions_dir.path(),
            &read_store,
            Arc::clone(&runtime),
            &source,
        )
        .await;
        run_wait_handler_with_store(
            temp_sessions_dir.path(),
            &read_store,
            Arc::clone(&runtime),
            &source,
        )
        .await;

        let actual = (
            normalize_result_time(latest_result(temp_sessions_dir.path(), "sample-session")),
            store::WatchWebReadStore::open(temp_sessions_dir.path())
                .watch_web_until_done_needs_action(&["sample-session".to_owned()])
                .expect("needs-action sessions should load"),
            store::WatchWebReadStore::open(temp_sessions_dir.path())
                .watch_web_until_done_waits()
                .expect("waits should load"),
            runtime.calls.lock().unwrap().clone(),
        );
        let expected = (
            Some(expected_result(
                store::WatchWebUntilDoneOutcome::Failed,
                Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
                Some(expected_reason),
            )),
            vec!["sample-session".to_owned()],
            Vec::new(),
            expected_calls,
        );

        assert_eq!(actual, expected);
    }

    #[rstest]
    #[tokio::test]
    async fn archived_waiting_session_is_not_resumed(temp_sessions_dir: TempDir) {
        let (runtime, source) = setup_waiter(
            temp_sessions_dir.path(),
            "sample-session",
            SessionStatus::Ended,
            true,
            SessionBlockerState::Resolved,
            false,
            false,
        );

        run_wait_handler(temp_sessions_dir.path(), Arc::clone(&runtime), &source).await;

        assert_eq!(runtime.calls.lock().unwrap().clone(), Vec::<&str>::new(),);
    }

    #[rstest]
    #[case::resolved(SessionBlockerState::Resolved, true, Some(WaitResolution::Resolved))]
    #[case::failed(SessionBlockerState::Failed, true, Some(WaitResolution::Failed))]
    #[case::waiting(SessionBlockerState::Waiting, true, Some(WaitResolution::Waiting))]
    #[case::missing(SessionBlockerState::Waiting, false, None)]
    fn wait_resolution_matches_target_state(
        #[case] state: SessionBlockerState,
        #[case] target_exists: bool,
        #[case] expected: Option<WaitResolution>,
    ) {
        let blockers = target_exists
            .then(|| blocker(state))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(
            wait_resolution(
                &blockers,
                &["https://github.com/sample/project/pull/3".to_owned()],
                true,
            ),
            expected,
        );
    }

    #[tokio::test]
    async fn resolved_wait_continues_before_persisting_the_result() {
        let occurred_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let continue_events = Arc::clone(&events);
        let target = store::WatchWebUntilDoneTarget {
            id: "https://github.com/sample/project/pull/3".to_owned(),
            kind: "github_pull_request".to_owned(),
            reference: "https://github.com/sample/project/pull/3".to_owned(),
            title: "Sample pull request".to_owned(),
            url: Some("https://github.com/sample/project/pull/3".to_owned()),
            state: "resolved".to_owned(),
            condition: None,
        };

        let completion = apply_wait_resolution(
            WaitResolution::Resolved,
            "task-fixture",
            vec![target.clone()],
            move || async move {
                continue_events.lock().unwrap().push("continued");
                Ok(Some((occurred_at, "action-lock")))
            },
        )
        .await;
        let expected_result = store::WatchWebUntilDoneResult {
            outcome: store::WatchWebUntilDoneOutcome::Resumed,
            task_id: "task-fixture".to_owned(),
            targets: vec![target],
            occurred_at,
            reason: None,
        };

        assert_eq!(
            (completion, events.lock().unwrap().clone(),),
            (
                Some((expected_result.clone(), Some("action-lock"))),
                vec!["continued"],
            ),
        );
    }

    #[tokio::test]
    async fn failed_wait_does_not_continue_and_keeps_target_failure_reason() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let continue_events = Arc::clone(&events);
        let target = store::WatchWebUntilDoneTarget {
            id: "https://github.com/sample/project/pull/3".to_owned(),
            kind: "github_pull_request".to_owned(),
            reference: "https://github.com/sample/project/pull/3".to_owned(),
            title: "Sample pull request".to_owned(),
            url: Some("https://github.com/sample/project/pull/3".to_owned()),
            state: "failed".to_owned(),
            condition: None,
        };

        let completion = apply_wait_resolution(
            WaitResolution::Failed,
            "task-fixture",
            vec![target.clone()],
            move || async move {
                continue_events.lock().unwrap().push("continued");
                Ok(Some((Utc::now(), ())))
            },
        )
        .await;
        let Some((mut result, guard)) = completion else {
            panic!("failed wait should be handled");
        };
        let normalized_time = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        result.occurred_at = normalized_time;

        assert_eq!(
            (result, guard, events.lock().unwrap().clone()),
            (
                store::WatchWebUntilDoneResult {
                    outcome: store::WatchWebUntilDoneOutcome::Failed,
                    task_id: "task-fixture".to_owned(),
                    targets: vec![target],
                    occurred_at: normalized_time,
                    reason: Some(
                        "Waiting target failure: Sample pull request was closed without merging"
                            .to_owned(),
                    ),
                },
                None::<()>,
                Vec::<&str>::new(),
            ),
        );
    }

    #[test]
    fn failure_reason_identifies_closed_unmerged_pull_requests() {
        assert_eq!(
            failure_reason(&[store::WatchWebUntilDoneTarget {
                id: "https://github.com/sample/project/pull/3".to_owned(),
                kind: "github_pull_request".to_owned(),
                reference: "https://github.com/sample/project/pull/3".to_owned(),
                title: "Sample pull request".to_owned(),
                url: Some("https://github.com/sample/project/pull/3".to_owned()),
                state: "failed".to_owned(),
                condition: None,
            }]),
            "Waiting target failure: Sample pull request was closed without merging",
        );
    }

    #[rstest]
    #[case::saved_by_number("17")]
    #[case::saved_by_id("canonical-task-id")]
    fn task_target_views_carry_the_task_id_and_number(#[case] target: &str) {
        assert_eq!(
            target_views(
                &[SessionBlockerView {
                    kind: SessionBlockerKind::TqTask,
                    title: "Sample prerequisite".to_owned(),
                    url: None,
                    state: SessionBlockerState::Waiting,
                    condition: None,
                    references: vec!["canonical-task-id".to_owned(), "17".to_owned()],
                }],
                &[target.to_owned()],
            ),
            vec![store::WatchWebUntilDoneTarget {
                id: "canonical-task-id".to_owned(),
                kind: "tq_task".to_owned(),
                reference: "17".to_owned(),
                title: "Sample prerequisite".to_owned(),
                url: None,
                state: "waiting".to_owned(),
                condition: None,
            }],
        );
    }
}
