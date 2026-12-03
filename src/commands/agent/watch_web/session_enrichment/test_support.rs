use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rstest::fixture;
use tokio::sync::watch;

use crate::commands::agent::watch_web::blockers::{
    SessionBlockerKind, SessionBlockerState, SessionBlockerView,
};

use super::{FETCH_TIMEOUT, TqRefreshPlan};

use chrono::{TimeZone, Utc};

use crate::commands::agent::tq_session_tasks::SessionTask;
use crate::commands::agent::types::{Engine, Session, SessionPrContext, SessionStatus};

use super::super::EnrichmentUpdates;
use super::cache::{BlockerFetchResult, BlockerFetcher};
use super::{
    PullRequestFetcher, PullRequestKey, SessionEnrichmentCache, SessionTaskMetadata,
    TaskMetadataFetcher, TaskSessionResolver,
};

impl SessionEnrichmentCache {
    pub(super) fn with_fetchers(
        updates: EnrichmentUpdates,
        fetch_timeout: Duration,
        task_fetcher: TaskMetadataFetcher,
        pull_request_fetcher: PullRequestFetcher,
    ) -> Self {
        let blocker_fetcher: BlockerFetcher =
            Arc::new(|_, _| Box::pin(std::future::pending::<Result<BlockerFetchResult, String>>()));
        Self::with_blocker_fetcher(
            updates,
            fetch_timeout,
            task_fetcher,
            blocker_fetcher,
            pull_request_fetcher,
        )
    }

    pub(super) fn with_fetchers_and_task_session_resolver(
        updates: EnrichmentUpdates,
        fetch_timeout: Duration,
        task_fetcher: TaskMetadataFetcher,
        pull_request_fetcher: PullRequestFetcher,
        task_session_resolver: TaskSessionResolver,
    ) -> Self {
        let blocker_fetcher: BlockerFetcher =
            Arc::new(|_, _| Box::pin(std::future::pending::<Result<BlockerFetchResult, String>>()));
        Self::with_blocker_fetcher_and_task_session_resolver(
            updates,
            fetch_timeout,
            task_fetcher,
            task_session_resolver,
            blocker_fetcher,
            pull_request_fetcher,
        )
    }

    pub(super) fn with_blocker_fetcher(
        updates: EnrichmentUpdates,
        fetch_timeout: Duration,
        task_fetcher: TaskMetadataFetcher,
        blocker_fetcher: BlockerFetcher,
        pull_request_fetcher: PullRequestFetcher,
    ) -> Self {
        let task_session_resolver: TaskSessionResolver = Arc::new(|_| {
            Box::pin(async { Err("task session resolver is not configured".to_string()) })
        });
        Self::with_blocker_fetcher_and_task_session_resolver(
            updates,
            fetch_timeout,
            task_fetcher,
            task_session_resolver,
            blocker_fetcher,
            pull_request_fetcher,
        )
    }
}

pub(super) fn cache_with_fetchers(
    updates: EnrichmentUpdates,
    fetch_timeout: Duration,
    task_fetcher: TaskMetadataFetcher,
    pull_request_fetcher: PullRequestFetcher,
) -> SessionEnrichmentCache {
    SessionEnrichmentCache::with_fetchers(
        updates,
        fetch_timeout,
        task_fetcher,
        pull_request_fetcher,
    )
}

pub(super) fn cache_with_fetchers_and_task_session_resolver(
    updates: EnrichmentUpdates,
    fetch_timeout: Duration,
    task_fetcher: TaskMetadataFetcher,
    pull_request_fetcher: PullRequestFetcher,
    task_session_resolver: TaskSessionResolver,
) -> SessionEnrichmentCache {
    SessionEnrichmentCache::with_fetchers_and_task_session_resolver(
        updates,
        fetch_timeout,
        task_fetcher,
        pull_request_fetcher,
        task_session_resolver,
    )
}

pub(super) fn metadata(session_ids: HashSet<String>) -> SessionTaskMetadata {
    let links: HashMap<String, Vec<SessionTask>> = session_ids
        .into_iter()
        .map(|session_id| {
            let task_id = format!("task-{session_id}");
            (session_id, vec![linked_task(&task_id)])
        })
        .collect();
    SessionTaskMetadata {
        links,
        updated_at: HashMap::new(),
        priorities: HashMap::new(),
        priority_order: HashMap::new(),
        task_projects: HashMap::new(),
        task_project_ids: HashMap::new(),
        project_names: HashMap::new(),
        github_links: HashMap::new(),
        blockers: HashMap::new(),
        refreshed_task_ids: None,
        task_details_refresh_failed: false,
    }
}

pub(super) fn linked_task(task_id: &str) -> SessionTask {
    SessionTask {
        task_id: task_id.to_string(),
        task_number: 7,
        task_title: "Example task".to_string(),
        parent_task_id: None,
        is_closed: false,
    }
}

pub(super) fn session(session_id: &str, pr_context: Option<SessionPrContext>) -> Session {
    let timestamp = Utc.timestamp_opt(1_234_567, 0).single().unwrap();
    Session {
        launch_id: None,
        session_id: session_id.to_string(),
        archived_at: None,
        pr_context,
        created_pr_urls: Vec::new(),
        crit_urls: Vec::new(),
        crit_not_waiting_urls: Default::default(),
        web_uis: Vec::new(),
        pending_human_review_ids: Default::default(),
        cwd: PathBuf::from("/workspace/example"),
        transcript_path: None,
        tty: None,
        tmux_info: None,
        status: SessionStatus::Stopped,
        agent_status: None,
        agent_status_clear_pending: false,
        created_at: timestamp,
        updated_at: timestamp,
        last_prompted_at: None,
        last_message: None,
        current_tool: None,
        current_tool_name: None,
        label: None,
        work_type: None,
        vibe_enabled: false,
        launched_with_vibe: false,
        work_type_pinned: false,
        child_launch: Default::default(),
        ancestor_session_ids: Vec::new(),
        pending_bg_task_ids: Default::default(),
        pending_agent_task_ids: Default::default(),
        pending_permission_agent_ids: Default::default(),
        pending_permission_request_ids: Default::default(),
        read_at: None,
        sweep_signaled: false,
        stop_blocked_by_armyknife: false,
        engine: Engine::Claude,
        model: None,
        effort: None,
    }
}

pub(super) fn session_with_branch(session_id: &str) -> Session {
    session_with_branch_name(session_id, "feature/example")
}

pub(super) fn session_with_branch_name(session_id: &str, branch: &str) -> Session {
    session(
        session_id,
        Some(SessionPrContext {
            owner: "example-owner".to_string(),
            repo: "example-repository".to_string(),
            branch: branch.to_string(),
            worktree_path: None,
            checklist_item_id: None,
        }),
    )
}

pub(super) async fn wait_for_refresh(receiver: &mut tokio::sync::watch::Receiver<()>) {
    wait_for_refresh_with_timeout(receiver, Duration::from_secs(1)).await;
}

pub(super) async fn wait_for_refresh_with_timeout(
    receiver: &mut tokio::sync::watch::Receiver<()>,
    timeout: Duration,
) {
    tokio::task::yield_now().await;
    tokio::time::timeout(timeout, receiver.changed())
        .await
        .unwrap()
        .unwrap();
}

pub(super) fn branch_key(branch: &str) -> PullRequestKey {
    PullRequestKey::Branch((
        "example-owner".to_string(),
        "example-repository".to_string(),
        branch.to_string(),
    ))
}

pub(super) struct EventRefreshHarness {
    pub(super) cache: SessionEnrichmentCache,
    pub(super) receiver: watch::Receiver<()>,
    pub(super) plans: Arc<std::sync::Mutex<Vec<TqRefreshPlan>>>,
    pub(super) session_sets: Arc<std::sync::Mutex<Vec<HashSet<String>>>>,
    pub(super) task_session_lookups: Arc<std::sync::Mutex<Vec<HashSet<String>>>>,
}

#[fixture]
pub(super) fn event_refresh_harness() -> EventRefreshHarness {
    build_event_refresh_harness(HashMap::new())
}

#[fixture]
pub(super) fn event_refresh_harness_with_unlinked_task() -> EventRefreshHarness {
    build_event_refresh_harness(HashMap::from([(
        "task-unlinked".to_string(),
        HashSet::from(["session-a".to_string()]),
    )]))
}

fn build_event_refresh_harness(
    task_sessions_by_task: HashMap<String, HashSet<String>>,
) -> EventRefreshHarness {
    let updates = EnrichmentUpdates::new();
    let receiver = updates.subscribe();
    let plans = Arc::new(std::sync::Mutex::new(Vec::new()));
    let session_sets = Arc::new(std::sync::Mutex::new(Vec::new()));
    let task_session_lookups = Arc::new(std::sync::Mutex::new(Vec::new()));
    let task_sessions_by_task = Arc::new(task_sessions_by_task);
    let recorded_plans = Arc::clone(&plans);
    let recorded_session_sets = Arc::clone(&session_sets);
    let recorded_task_session_lookups = Arc::clone(&task_session_lookups);
    let resolver_task_sessions = Arc::clone(&task_sessions_by_task);
    let task_session_resolver: TaskSessionResolver = Arc::new(move |task_ids| {
        let task_sessions_by_task = Arc::clone(&resolver_task_sessions);
        let recorded_task_session_lookups = Arc::clone(&recorded_task_session_lookups);
        Box::pin(async move {
            recorded_task_session_lookups
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(task_ids.clone());
            Ok(task_ids
                .iter()
                .filter_map(|task_id| task_sessions_by_task.get(task_id))
                .flatten()
                .cloned()
                .collect())
        })
    });
    let event_task_sessions = Arc::clone(&task_sessions_by_task);
    let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, mut previous, plan| {
        let recorded_plans = Arc::clone(&recorded_plans);
        let recorded_session_sets = Arc::clone(&recorded_session_sets);
        let event_task_sessions = Arc::clone(&event_task_sessions);
        Box::pin(async move {
            let newly_requested_session_ids = session_ids
                .iter()
                .filter(|session_id| !previous.links.contains_key(*session_id))
                .cloned()
                .collect::<HashSet<_>>();
            let session_ids_to_refresh = if plan.refresh_all || plan.refresh_session_links {
                session_ids.clone()
            } else {
                newly_requested_session_ids.clone()
            };
            let is_initial_request = !newly_requested_session_ids.is_empty();
            recorded_plans
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(plan.clone());
            recorded_session_sets
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(session_ids_to_refresh.clone());
            if !session_ids_to_refresh.is_empty() {
                previous
                    .links
                    .extend(metadata(session_ids_to_refresh).links);
            }
            for task_id in &plan.task_ids {
                if let Some(session_ids) = event_task_sessions.get(task_id) {
                    for session_id in session_ids.intersection(&session_ids_to_refresh) {
                        previous
                            .links
                            .insert(session_id.clone(), vec![linked_task(task_id)]);
                    }
                }
            }
            if plan.is_full() || is_initial_request {
                previous.task_project_ids =
                    HashMap::from([("task-session-a".to_string(), "project-a".to_string())]);
                previous.project_names =
                    HashMap::from([("project-a".to_string(), "Old name".to_string())]);
                previous.task_projects =
                    HashMap::from([("task-session-a".to_string(), "Old name".to_string())]);
            }
            previous.refreshed_task_ids = if plan.is_full() || is_initial_request {
                None
            } else if plan.refresh_projects {
                Some(HashSet::new())
            } else {
                Some(plan.task_ids.clone())
            };
            if plan.refresh_projects {
                previous.project_names =
                    HashMap::from([("project-a".to_string(), "New name".to_string())]);
            }
            Ok(previous)
        })
    });
    let pull_request_fetcher: PullRequestFetcher =
        Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
    let cache = cache_with_fetchers_and_task_session_resolver(
        updates,
        FETCH_TIMEOUT,
        task_fetcher,
        pull_request_fetcher,
        task_session_resolver,
    );
    EventRefreshHarness {
        cache,
        receiver,
        plans,
        session_sets,
        task_session_lookups,
    }
}

pub(super) async fn prime_event_refresh_harness_sessions(
    harness: &mut EventRefreshHarness,
    sessions: &[Session],
) {
    for session in sessions {
        let _ = harness
            .cache
            .task_metadata(std::slice::from_ref(session))
            .await;
        wait_for_refresh(&mut harness.receiver).await;
    }
    harness
        .plans
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    harness
        .session_sets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
}

pub(super) async fn prime_event_refresh_harness(harness: &mut EventRefreshHarness) -> Session {
    let session = session("session-a", None);
    prime_event_refresh_harness_sessions(harness, std::slice::from_ref(&session)).await;
    session
}

pub(super) fn blocker(state: SessionBlockerState) -> SessionBlockerView {
    SessionBlockerView {
        kind: SessionBlockerKind::TqTask,
        title: "Complete a prerequisite".to_string(),
        url: None,
        state,
        references: Vec::new(),
    }
}
