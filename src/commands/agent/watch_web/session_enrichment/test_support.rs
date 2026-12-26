use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rstest::fixture;
use tokio::sync::watch;

use crate::commands::agent::watch_web::blockers::{
    SessionBlockerKind, SessionBlockerState, SessionBlockerView,
};

use super::{FETCH_TIMEOUT, SessionPullRequestInfo, TqRefreshPlan};

use crate::infra::github::{PrCiState, PrInfo, PrNumberQuery, PrProgressInfo, PrState};
use chrono::{TimeZone, Utc};

use crate::commands::agent::tq_session_tasks::SessionTask;
use crate::commands::agent::types::{Engine, Session, SessionPrContext, SessionStatus};

use super::super::EnrichmentUpdates;
use super::cache::{BlockerFetchResult, BlockerFetcher};
use super::{
    PullRequestFetcher, PullRequestKey, SessionEnrichmentCache, SessionTaskMetadata,
    TaskMetadataFetcher,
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

    pub(super) fn with_blocker_fetcher(
        updates: EnrichmentUpdates,
        fetch_timeout: Duration,
        task_fetcher: TaskMetadataFetcher,
        blocker_fetcher: BlockerFetcher,
        pull_request_fetcher: PullRequestFetcher,
    ) -> Self {
        Self::with_fetchers_and_blocker(
            updates,
            fetch_timeout,
            task_fetcher,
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

pub(super) struct CacheHarness {
    pub(super) cache: SessionEnrichmentCache,
    pub(super) receiver: watch::Receiver<()>,
}

pub(super) type PullRequestFetchScope = (
    HashSet<(String, String, String)>,
    HashSet<(String, String, u64)>,
);

pub(super) struct PullRequestFetcherHarness {
    pub(super) fetcher: PullRequestFetcher,
    pub(super) calls: Arc<AtomicUsize>,
    pub(super) fetched_scopes: Arc<Mutex<Vec<PullRequestFetchScope>>>,
}

#[fixture]
pub(super) fn pull_request_fetcher_harness() -> PullRequestFetcherHarness {
    let calls = Arc::new(AtomicUsize::new(0));
    let fetch_calls = Arc::clone(&calls);
    let fetched_scopes = Arc::new(Mutex::new(Vec::new()));
    let recorded_scopes = Arc::clone(&fetched_scopes);
    let fetcher: PullRequestFetcher = Arc::new(move |sessions, queries| {
        let call = fetch_calls.fetch_add(1, Ordering::SeqCst);
        let branch_keys = sessions
            .iter()
            .filter_map(|session| session.pr_context.as_ref())
            .map(|context| {
                (
                    context.owner.clone(),
                    context.repo.clone(),
                    context.branch.clone(),
                )
            })
            .collect::<HashSet<_>>();
        let number_keys = queries
            .iter()
            .map(PrNumberQuery::key)
            .collect::<HashSet<_>>();
        recorded_scopes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((branch_keys, number_keys));
        Box::pin(async move {
            let mut refreshed = sessions
                .into_iter()
                .filter_map(|session| session.pr_context)
                .map(|context| {
                    let state = if call > 0 {
                        PrState::Merged
                    } else {
                        PrState::Open
                    };
                    (
                        PullRequestKey::Branch((context.owner, context.repo, context.branch)),
                        Some(pull_request_progress(11, state)),
                    )
                })
                .collect::<HashMap<_, _>>();
            refreshed.extend(queries.into_iter().map(|query| {
                let state = if call > 0 && query.number == 11 {
                    PrState::Merged
                } else {
                    PrState::Open
                };
                (
                    PullRequestKey::Number(query.key()),
                    Some(pull_request_progress(query.number, state)),
                )
            }));
            Ok(refreshed)
        })
    });

    PullRequestFetcherHarness {
        fetcher,
        calls,
        fetched_scopes,
    }
}

pub(super) type CacheFactory = fn(TaskMetadataFetcher, Option<PullRequestFetcher>) -> CacheHarness;

#[fixture]
pub(super) fn cache_factory() -> CacheFactory {
    fn build_cache(
        task_fetcher: TaskMetadataFetcher,
        pull_request_fetcher: Option<PullRequestFetcher>,
    ) -> CacheHarness {
        let updates = EnrichmentUpdates::new();
        let receiver = updates.subscribe();
        let pull_request_fetcher = pull_request_fetcher.unwrap_or_else(empty_pull_request_fetcher);
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        CacheHarness { cache, receiver }
    }

    build_cache
}

fn empty_pull_request_fetcher() -> PullRequestFetcher {
    Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }))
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
        status_after_permission: None,
        pending_permission_request_ids: Default::default(),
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
}

#[fixture]
pub(super) fn event_refresh_harness(cache_factory: CacheFactory) -> EventRefreshHarness {
    build_event_refresh_harness(cache_factory, HashMap::new())
}

#[fixture]
pub(super) fn event_refresh_harness_with_unlinked_task(
    cache_factory: CacheFactory,
) -> EventRefreshHarness {
    build_event_refresh_harness(
        cache_factory,
        HashMap::from([(
            "task-unlinked".to_string(),
            HashSet::from(["session-a".to_string()]),
        )]),
    )
}

fn build_event_refresh_harness(
    cache_factory: CacheFactory,
    task_sessions_by_task: HashMap<String, HashSet<String>>,
) -> EventRefreshHarness {
    let plans = Arc::new(std::sync::Mutex::new(Vec::new()));
    let session_sets = Arc::new(std::sync::Mutex::new(Vec::new()));
    let task_sessions_by_task = Arc::new(task_sessions_by_task);
    let recorded_plans = Arc::clone(&plans);
    let recorded_session_sets = Arc::clone(&session_sets);
    let event_task_sessions = Arc::clone(&task_sessions_by_task);
    let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, mut previous, plan| {
        let recorded_plans = Arc::clone(&recorded_plans);
        let recorded_session_sets = Arc::clone(&recorded_session_sets);
        let event_task_sessions = Arc::clone(&event_task_sessions);
        Box::pin(async move {
            let previously_linked_task_ids = previous
                .links
                .values()
                .flatten()
                .map(|task| task.task_id.clone())
                .collect::<HashSet<_>>();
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
                    .extend(metadata(session_ids_to_refresh.clone()).links);
            }
            for task_id in &plan.task_ids {
                if let Some(session_ids) = event_task_sessions.get(task_id) {
                    for session_id in session_ids.intersection(&session_ids_to_refresh) {
                        previous
                            .links
                            .entry(session_id.clone())
                            .or_default()
                            .push(linked_task(task_id));
                    }
                }
            }
            let newly_linked_task_ids = session_ids_to_refresh
                .iter()
                .filter_map(|session_id| previous.links.get(session_id))
                .flatten()
                .map(|task| task.task_id.clone())
                .filter(|task_id| !previously_linked_task_ids.contains(task_id))
                .collect::<HashSet<_>>();
            if plan.is_full() || is_initial_request {
                previous.task_project_ids =
                    HashMap::from([("task-session-a".to_string(), "project-a".to_string())]);
                previous.project_names =
                    HashMap::from([("project-a".to_string(), "Old name".to_string())]);
                previous.task_projects =
                    HashMap::from([("task-session-a".to_string(), "Old name".to_string())]);
            }
            previous.refreshed_task_ids =
                if plan.is_full() || (is_initial_request && plan.task_ids.is_empty()) {
                    None
                } else {
                    Some(
                        plan.task_ids
                            .union(&newly_linked_task_ids)
                            .cloned()
                            .collect(),
                    )
                };
            if plan.refresh_projects {
                previous.project_names =
                    HashMap::from([("project-a".to_string(), "New name".to_string())]);
            }
            Ok(previous)
        })
    });
    let CacheHarness { cache, receiver } = cache_factory(task_fetcher, None);
    EventRefreshHarness {
        cache,
        receiver,
        plans,
        session_sets,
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
        condition: None,
        references: Vec::new(),
    }
}

pub(super) fn pull_request_progress(number: u64, state: PrState) -> PrProgressInfo {
    PrProgressInfo {
        pull_request: PrInfo {
            number,
            title: format!("Example pull request {number}"),
            state,
            url: format!("https://github.com/example-owner/example-repository/pull/{number}"),
            merged_at: None,
        },
        ci_state: PrCiState::Successful,
        head_sha: Some("sample-head".to_string()),
        mergeable: None,
        closed_at: None,
        ready_to_merge_since: None,
    }
}

pub(super) fn session_pull_request_info(
    number: u64,
    state: PrState,
    from_cwd_branch: bool,
) -> SessionPullRequestInfo {
    SessionPullRequestInfo {
        owner: "example-owner".to_string(),
        repo: "example-repository".to_string(),
        progress: pull_request_progress(number, state),
        from_cwd_branch,
    }
}
