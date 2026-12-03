use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use super::EnrichmentUpdates;
use crate::commands::agent::tq_session_tasks::SessionTask;
use crate::commands::agent::types::{Session, SessionStatus};
use crate::infra::github::{PrNumberQuery, PrProgressInfo, PrState};
use crate::infra::tq::{TqChangeEvent, TqChangeResource, TqEvent, TqGithubLink};

mod cache;
mod cache_refresh;
mod task_metadata_fetch;
mod task_metadata_wait;
mod task_projects;
mod task_pull_requests;
use super::blockers::SessionBlockerView;
#[cfg(test)]
mod test_support;

use cache::{
    BLOCKER_FETCH_TIMEOUT, BlockerFetchResult, BlockerFetcher, BlockerMetadata,
    fetch_task_blockers, merge_session_task_metadata, prune_session_task_metadata,
};
use cache_refresh::{
    CACHE_TTL, CacheOperations, CacheRefresh, CacheState, DiscardReason, FAILED_RETRY_INTERVAL,
    RefreshingCache,
};
use task_metadata_fetch::{TqRefreshPlan, fetch_task_metadata, task_ids_from_tq_event};

const FETCH_TIMEOUT: Duration = Duration::from_secs(35);
pub(super) async fn detected_tq_client() -> Result<Option<crate::infra::tq::TqClient>, String> {
    task_metadata_fetch::detected_tq_client().await
}

type BranchPrKey = (String, String, String);
type NumberPrKey = (String, String, u64);

#[derive(Clone, PartialEq, Eq)]
struct SessionPrSnapshot {
    // Hook events update `updated_at` individually, so status and branch changes delimit refreshes.
    status: SessionStatus,
    branch_key: Option<BranchPrKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum PullRequestKey {
    Branch(BranchPrKey),
    Number(NumberPrKey),
}
type FetchFuture<T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'static>>;
type TaskMetadataFetcher = Arc<
    dyn Fn(HashSet<String>, SessionTaskMetadata, TqRefreshPlan) -> FetchFuture<SessionTaskMetadata>
        + Send
        + Sync,
>;
type PullRequestFetcher = Arc<
    dyn Fn(
            Vec<Session>,
            Vec<PrNumberQuery>,
        ) -> FetchFuture<HashMap<PullRequestKey, Option<PrProgressInfo>>>
        + Send
        + Sync,
>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SessionPullRequestInfo {
    pub(super) owner: String,
    pub(super) repo: String,
    pub(super) progress: PrProgressInfo,
    pub(super) from_cwd_branch: bool,
}

#[derive(Clone)]
pub(super) struct SessionEnrichmentCache {
    tq: Arc<RefreshingCache<SessionTaskMetadata, String>>,
    blockers: Arc<RefreshingCache<BlockerMetadata, String>>,
    pull_requests:
        Arc<RefreshingCache<HashMap<PullRequestKey, Option<PrProgressInfo>>, PullRequestKey>>,
    task_fetcher: TaskMetadataFetcher,
    blocker_fetcher: BlockerFetcher,
    pull_request_fetcher: PullRequestFetcher,
    session_pr_snapshots: Arc<tokio::sync::Mutex<HashMap<String, SessionPrSnapshot>>>,
    pending_tq_refresh: Arc<std::sync::Mutex<Option<TqRefreshPlan>>>,
}

impl SessionEnrichmentCache {
    #[cfg(test)]
    pub(super) fn with_session_tasks(
        updates: EnrichmentUpdates,
        session_tasks: HashMap<String, Vec<SessionTask>>,
        failed_task_ids: HashSet<String>,
        failed_session_link_ids: HashSet<String>,
    ) -> Self {
        let session_tasks = Arc::new(session_tasks);
        let failed_task_ids = Arc::new(failed_task_ids);
        let failed_session_link_ids = Arc::new(failed_session_link_ids);
        let task_fetcher: TaskMetadataFetcher = Arc::new(
            move |session_ids, _previous, refresh_plan| -> FetchFuture<SessionTaskMetadata> {
                if session_ids
                    .iter()
                    .any(|session_id| failed_session_link_ids.contains(session_id))
                {
                    return Box::pin(async {
                        Err("fixture session-task link refresh failed".to_owned())
                    });
                }
                let links = session_ids
                    .into_iter()
                    .filter_map(|session_id| {
                        session_tasks
                            .get(&session_id)
                            .cloned()
                            .map(|tasks| (session_id, tasks))
                    })
                    .collect();
                let task_details_refresh_failed = refresh_plan
                    .task_ids
                    .iter()
                    .any(|task_id| failed_task_ids.contains(task_id));
                Box::pin(async move {
                    Ok(SessionTaskMetadata {
                        links,
                        task_details_refresh_failed,
                        ..SessionTaskMetadata::default()
                    })
                })
            },
        );
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        Self::with_fetchers(
            updates,
            Duration::from_secs(1),
            task_fetcher,
            pull_request_fetcher,
        )
    }

    pub(super) fn new(updates: EnrichmentUpdates) -> Self {
        let task_fetcher: TaskMetadataFetcher = Arc::new(
            |session_ids, previous, refresh_plan| -> FetchFuture<SessionTaskMetadata> {
                Box::pin(async move {
                    let Some(client) = detected_tq_client().await? else {
                        return Ok(previous);
                    };
                    fetch_task_metadata(&client, session_ids, previous, refresh_plan).await
                })
            },
        );
        let blocker_fetcher: BlockerFetcher =
            Arc::new(|task_ids, previous| -> FetchFuture<BlockerFetchResult> {
                Box::pin(fetch_task_blockers(task_ids, previous))
            });
        let pull_request_fetcher: PullRequestFetcher = Arc::new(
            |sessions,
             number_queries|
             -> FetchFuture<HashMap<PullRequestKey, Option<PrProgressInfo>>> {
                Box::pin(async move {
                    task_pull_requests::fetch_pull_requests(&sessions, &number_queries).await
                })
            },
        );
        Self::with_blocker_fetcher(
            updates,
            FETCH_TIMEOUT,
            task_fetcher,
            blocker_fetcher,
            pull_request_fetcher,
        )
    }

    #[cfg(test)]
    fn with_fetchers(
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

    fn with_blocker_fetcher(
        updates: EnrichmentUpdates,
        fetch_timeout: Duration,
        task_fetcher: TaskMetadataFetcher,
        blocker_fetcher: BlockerFetcher,
        pull_request_fetcher: PullRequestFetcher,
    ) -> Self {
        Self {
            tq: Arc::new(RefreshingCache::new(
                updates.clone(),
                fetch_timeout,
                Some(CACHE_TTL),
                Some(FAILED_RETRY_INTERVAL),
            )),
            blockers: Arc::new(RefreshingCache::new(
                updates.clone(),
                BLOCKER_FETCH_TIMEOUT,
                None,
                None,
            )),
            // PR state and failed lookups refresh only after TQ events or session changes.
            pull_requests: Arc::new(RefreshingCache::new(
                updates.clone(),
                fetch_timeout,
                None,
                None,
            )),
            task_fetcher,
            blocker_fetcher,
            pull_request_fetcher,
            session_pr_snapshots: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            pending_tq_refresh: Arc::new(std::sync::Mutex::new(None)),
        }
    }

    pub(super) async fn task_metadata(&self, sessions: &[Session]) -> SessionTaskMetadata {
        self.task_metadata_with_fresh_blocker_task_ids(sessions)
            .await
            .0
    }

    pub(in crate::commands::agent::watch_web) async fn task_metadata_with_fresh_blocker_task_ids(
        &self,
        sessions: &[Session],
    ) -> (SessionTaskMetadata, HashSet<String>) {
        if sessions.is_empty() {
            return (SessionTaskMetadata::default(), HashSet::new());
        }

        let session_ids = sessions
            .iter()
            .flat_map(|session| {
                std::iter::once(session.session_id.clone())
                    .chain(session.ancestor_session_ids.iter().cloned())
            })
            .collect::<HashSet<_>>();
        let current_session_ids = session_ids.clone();
        let fetcher = Arc::clone(&self.task_fetcher);
        let pending_tq_refresh = Arc::clone(&self.pending_tq_refresh);
        let pending_tq_refresh_for_fetch = Arc::clone(&pending_tq_refresh);
        let pending_tq_refresh_for_stale = Arc::clone(&pending_tq_refresh);
        let pending_tq_refresh_for_incomplete = Arc::clone(&pending_tq_refresh);
        let captured_event_plan = Arc::new(std::sync::Mutex::new(None));
        let captured_event_plan_for_fetch = Arc::clone(&captured_event_plan);
        let captured_event_plan_for_stale = Arc::clone(&captured_event_plan);
        let mut metadata = self
            .tq
            .get_or_refresh_with_partial_fresh_keys(
                "tq",
                session_ids,
                None,
                move |previous, _, all_requested_session_ids| {
                    let event_plan = std::mem::take(
                        &mut *pending_tq_refresh_for_fetch
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner),
                    );
                    *captured_event_plan_for_fetch
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = event_plan.clone();
                    let refresh_plan = event_plan.clone().unwrap_or_else(|| {
                        if current_session_ids
                            .iter()
                            .any(|session_id| !previous.links.contains_key(session_id))
                        {
                            TqRefreshPlan::default()
                        } else {
                            TqRefreshPlan::full()
                        }
                    });
                    let session_ids_to_refresh = if event_plan.is_some() {
                        all_requested_session_ids
                    } else {
                        current_session_ids
                    };
                    let event_plan_for_incomplete = event_plan.clone();
                    let requested_session_ids = session_ids_to_refresh.clone();
                    let fetch = fetcher(session_ids_to_refresh, previous, refresh_plan);
                    async move {
                        let mut metadata = fetch.await?;
                        if metadata.task_details_refresh_failed {
                            set_full_tq_refresh_plan(
                                &pending_tq_refresh_for_incomplete,
                                event_plan_for_incomplete,
                            );
                            metadata.task_details_refresh_failed = false;
                            return Ok(CacheRefresh {
                                value: metadata,
                                failed_keys: requested_session_ids.clone(),
                                merge_failed_keys: requested_session_ids,
                            });
                        }
                        Ok(CacheRefresh {
                            value: metadata,
                            failed_keys: HashSet::new(),
                            merge_failed_keys: HashSet::new(),
                        })
                    }
                },
                CacheOperations {
                    merge: merge_session_task_metadata,
                    prune: prune_session_task_metadata,
                    can_refresh: |_, _| true,
                    fetched_keys: Arc::new(move |requested, _, all_requested| {
                        if pending_tq_refresh
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .is_some()
                        {
                            all_requested.clone()
                        } else {
                            requested.clone()
                        }
                    }),
                    on_discarded_result: Arc::new(move |reason| {
                        let discarded_plan = captured_event_plan_for_stale
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .take();
                        if reason == DiscardReason::FetchFailed {
                            set_full_tq_refresh_plan(&pending_tq_refresh_for_stale, discarded_plan);
                            return;
                        }
                        let Some(stale_plan) = discarded_plan else {
                            return;
                        };
                        merge_pending_tq_refresh_plan(&pending_tq_refresh_for_stale, stale_plan);
                    }),
                },
            )
            .await
            .0;
        let task_ids = metadata
            .links
            .values()
            .flatten()
            .map(|task| task.task_id.clone())
            .collect::<HashSet<_>>();
        if task_ids.is_empty() {
            metadata.blockers.clear();
            return (metadata, HashSet::new());
        }
        let (blockers, fresh_blocker_task_ids) = self.task_blockers_with_fresh_keys(task_ids).await;
        metadata.blockers = blockers;
        (metadata, fresh_blocker_task_ids)
    }

    pub(super) async fn apply_tq_event(&self, event: &TqEvent) {
        match event {
            TqEvent::Connected => {
                self.tq
                    .invalidate_with(true, || {
                        *self
                            .pending_tq_refresh
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) =
                            Some(TqRefreshPlan::full());
                    })
                    .await;
                self.blockers.invalidate(true).await;
                self.pull_requests.invalidate(true).await;
                self.tq.updates.notify();
            }
            TqEvent::Change(
                event @ TqChangeEvent {
                    resource: TqChangeResource::Task | TqChangeResource::Github,
                    ..
                },
            ) => {
                self.tq
                    .invalidate_with(false, || {
                        self.pending_tq_refresh
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .get_or_insert_with(TqRefreshPlan::default)
                            .include_event(event);
                    })
                    .await;
                self.blockers
                    .invalidate_keys(&task_ids_from_tq_event(event))
                    .await;
                if event.resource == TqChangeResource::Github {
                    self.pull_requests.invalidate(false).await;
                }
                self.tq.updates.notify();
            }
            TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Unknown,
                ..
            }) => {
                self.tq
                    .invalidate_with(false, || {
                        *self
                            .pending_tq_refresh
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) =
                            Some(TqRefreshPlan::full());
                    })
                    .await;
                self.blockers.invalidate(false).await;
                self.pull_requests.invalidate(true).await;
                self.tq.updates.notify();
            }
            TqEvent::Change(
                event @ TqChangeEvent {
                    resource: TqChangeResource::Project | TqChangeResource::AgentSession,
                    ..
                },
            ) => {
                self.tq
                    .invalidate_with(false, || {
                        self.pending_tq_refresh
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .get_or_insert_with(TqRefreshPlan::default)
                            .include_event(event);
                    })
                    .await;
                self.tq.updates.notify();
            }
            TqEvent::Change(_) => {}
        }
    }

    pub(super) async fn invalidate_changed_session_pr_branches(&self, sessions: &[Session]) {
        let mut snapshots = self.session_pr_snapshots.lock().await;
        let mut changed_branch_keys = HashSet::new();
        for session in sessions {
            let branch_key = session.pr_context.as_ref().map(|context| {
                (
                    context.owner.clone(),
                    context.repo.clone(),
                    context.branch.clone(),
                )
            });
            let snapshot = SessionPrSnapshot {
                status: session.status,
                branch_key: branch_key.clone(),
            };
            if snapshots
                .get(&session.session_id)
                .is_none_or(|previous| previous != &snapshot)
                && let Some(branch_key) = branch_key
            {
                changed_branch_keys.insert(PullRequestKey::Branch(branch_key));
            }
        }
        self.pull_requests
            .invalidate_keys(&changed_branch_keys)
            .await;

        for session in sessions {
            let branch_key = session.pr_context.as_ref().map(|context| {
                (
                    context.owner.clone(),
                    context.repo.clone(),
                    context.branch.clone(),
                )
            });
            snapshots.insert(
                session.session_id.clone(),
                SessionPrSnapshot {
                    status: session.status,
                    branch_key,
                },
            );
        }
    }

    pub(super) async fn retain_session_pr_snapshots(&self, sessions: &[Session]) {
        let session_ids = sessions
            .iter()
            .map(|session| session.session_id.as_str())
            .collect::<HashSet<_>>();
        self.session_pr_snapshots
            .lock()
            .await
            .retain(|session_id, _| session_ids.contains(session_id.as_str()));
    }
}

fn merge_pending_tq_refresh_plan(
    pending_tq_refresh: &std::sync::Mutex<Option<TqRefreshPlan>>,
    event_plan: TqRefreshPlan,
) {
    let mut pending = pending_tq_refresh
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(pending_plan) = pending.as_mut() {
        pending_plan.include_plan(event_plan);
    } else {
        *pending = Some(event_plan);
    }
}

fn set_full_tq_refresh_plan(
    pending_tq_refresh: &std::sync::Mutex<Option<TqRefreshPlan>>,
    failed_plan: Option<TqRefreshPlan>,
) {
    let mut pending = pending_tq_refresh
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let refresh_projects = failed_plan.is_some_and(|plan| plan.refresh_projects)
        || pending.as_ref().is_some_and(|plan| plan.refresh_projects);
    *pending = Some(TqRefreshPlan {
        refresh_projects,
        ..TqRefreshPlan::full()
    });
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SessionTaskMetadata {
    pub(super) links: HashMap<String, Vec<SessionTask>>,
    pub(super) updated_at: HashMap<String, chrono::DateTime<chrono::Utc>>,
    pub(super) priorities: HashMap<String, Option<i32>>,
    pub(super) priority_order: HashMap<String, usize>,
    pub(super) task_projects: HashMap<String, String>,
    pub(super) task_project_ids: HashMap<String, String>,
    pub(super) project_names: HashMap<String, String>,
    pub(super) github_links: HashMap<String, Vec<TqGithubLink>>,
    pub(super) blockers: HashMap<String, Vec<SessionBlockerView>>,
    pub(super) refreshed_task_ids: Option<HashSet<String>>,
    pub(super) task_details_refresh_failed: bool,
}

fn pull_request_can_refresh(
    cached: &HashMap<PullRequestKey, Option<PrProgressInfo>>,
    key: &PullRequestKey,
) -> bool {
    // Completed PRs stay cached so they do not trigger recurring lookups.
    !matches!(
        cached
            .get(key)
            .and_then(Option::as_ref)
            .map(|pr| &pr.pull_request.state),
        Some(PrState::Merged | PrState::Closed)
    )
}

#[cfg(test)]
mod tests {
    use super::test_support::{
        branch_key, cache_with_fetchers, metadata, session, session_with_branch,
        session_with_branch_name, wait_for_refresh,
    };
    use super::*;
    use crate::commands::agent::tq_session_tasks::task_priority_metadata;
    use crate::commands::agent::watch_web::blockers::{
        SessionBlockerKind, SessionBlockerState, SessionBlockerView, blocker_from_target,
    };
    use crate::infra::github::{PrCiState, PrInfo, PrProgressInfo, PrState};
    use crate::infra::tq::{TqGithubLink, TqTaskSummary};
    use rstest::{fixture, rstest};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::{Notify, watch};

    fn tq_change(resource: TqChangeResource) -> TqEvent {
        TqEvent::Change(TqChangeEvent {
            resource,
            id: Some("task-sample".to_string()),
            origin: None,
            task_ids: Some(vec!["task-sample".to_string()]),
        })
    }

    type BlockerCacheFactory = fn(EnrichmentUpdates, BlockerFetcher) -> SessionEnrichmentCache;

    #[fixture]
    fn blocker_cache_factory() -> BlockerCacheFactory {
        build_blocker_cache
    }

    fn build_blocker_cache(
        updates: EnrichmentUpdates,
        blocker_fetcher: BlockerFetcher,
    ) -> SessionEnrichmentCache {
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        SessionEnrichmentCache::with_blocker_fetcher(
            updates,
            FETCH_TIMEOUT,
            task_fetcher,
            blocker_fetcher,
            pull_request_fetcher,
        )
    }

    struct EventRefreshHarness {
        cache: SessionEnrichmentCache,
        receiver: watch::Receiver<()>,
        plans: Arc<std::sync::Mutex<Vec<TqRefreshPlan>>>,
        session_sets: Arc<std::sync::Mutex<Vec<HashSet<String>>>>,
    }

    #[fixture]
    fn event_refresh_harness() -> EventRefreshHarness {
        let updates = EnrichmentUpdates::new();
        let receiver = updates.subscribe();
        let plans = Arc::new(std::sync::Mutex::new(Vec::new()));
        let session_sets = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded_plans = Arc::clone(&plans);
        let recorded_session_sets = Arc::clone(&session_sets);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, mut previous, plan| {
            let recorded_plans = Arc::clone(&recorded_plans);
            let recorded_session_sets = Arc::clone(&recorded_session_sets);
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
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        EventRefreshHarness {
            cache,
            receiver,
            plans,
            session_sets,
        }
    }

    async fn prime_event_refresh_harness_sessions(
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

    async fn prime_event_refresh_harness(harness: &mut EventRefreshHarness) -> Session {
        let session = session("session-a", None);
        prime_event_refresh_harness_sessions(harness, std::slice::from_ref(&session)).await;
        session
    }

    async fn apply_event_and_refresh(
        harness: &mut EventRefreshHarness,
        session: &Session,
        event: TqEvent,
    ) -> SessionTaskMetadata {
        harness.cache.apply_tq_event(&event).await;
        let _ = harness.receiver.changed().await;
        let _ = harness
            .cache
            .task_metadata(std::slice::from_ref(session))
            .await;
        wait_for_refresh(&mut harness.receiver).await;
        harness
            .cache
            .task_metadata(std::slice::from_ref(session))
            .await
    }

    fn blocker(state: SessionBlockerState) -> SessionBlockerView {
        SessionBlockerView {
            kind: SessionBlockerKind::TqTask,
            title: "Complete a prerequisite".to_string(),
            url: None,
            state,
            references: Vec::new(),
        }
    }

    #[tokio::test]
    async fn task_metadata_returns_successfully_fetched_blockers() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|session_ids, _, _| Box::pin(async move { Ok(metadata(session_ids)) }));
        let blocker_fetcher: BlockerFetcher = Arc::new(|task_ids, mut previous| {
            Box::pin(async move {
                for task_id in task_ids {
                    previous.insert(task_id.clone(), vec![blocker(SessionBlockerState::Waiting)]);
                }
                Ok(CacheRefresh {
                    value: previous,
                    failed_keys: HashSet::new(),
                    merge_failed_keys: HashSet::new(),
                })
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = SessionEnrichmentCache::with_blocker_fetcher(
            updates,
            FETCH_TIMEOUT,
            task_fetcher,
            blocker_fetcher,
            pull_request_fetcher,
        );
        let session = session("session-a", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        let (during_blocker_refresh, fresh_during_refresh) = cache
            .task_metadata_with_fresh_blocker_task_ids(std::slice::from_ref(&session))
            .await;
        wait_for_refresh(&mut receiver).await;
        let (actual, fresh_task_ids) = cache
            .task_metadata_with_fresh_blocker_task_ids(std::slice::from_ref(&session))
            .await;
        let expected_during_refresh = metadata(HashSet::from([session.session_id.clone()]));
        let mut expected = metadata(HashSet::from([session.session_id]));
        expected.blockers = HashMap::from([(
            "task-session-a".to_string(),
            vec![blocker(SessionBlockerState::Waiting)],
        )]);

        assert_eq!(
            (
                during_blocker_refresh,
                fresh_during_refresh,
                actual,
                fresh_task_ids,
            ),
            (
                expected_during_refresh,
                HashSet::new(),
                expected,
                HashSet::from(["task-session-a".to_string()]),
            ),
        );
    }

    #[rstest]
    #[case::one_task_details_failure_preserves_cached_key("task-failed", "task-success")]
    #[tokio::test]
    async fn one_blocker_fetch_failure_preserves_successful_results(
        #[case] failed_task_id: &str,
        #[case] successful_task_id: &str,
    ) {
        let updates = EnrichmentUpdates::new();
        let failed_task_id = failed_task_id.to_string();
        let successful_task_id = successful_task_id.to_string();
        let failed_target = "https://github.com/sample-org/sample-repo/issues/31".to_string();
        let failed_task_for_fetch = failed_task_id.clone();
        let successful_task_for_fetch = successful_task_id.clone();
        let blocker_fetcher: BlockerFetcher = Arc::new(move |_, mut previous| {
            let failed_task_id = failed_task_for_fetch.clone();
            let successful_task_id = successful_task_for_fetch.clone();
            Box::pin(async move {
                previous.insert(
                    successful_task_id.clone(),
                    vec![blocker(SessionBlockerState::Waiting)],
                );
                Ok(CacheRefresh {
                    value: previous,
                    failed_keys: HashSet::from([failed_task_id]),
                    merge_failed_keys: HashSet::new(),
                })
            })
        });
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = SessionEnrichmentCache::with_blocker_fetcher(
            updates.clone(),
            FETCH_TIMEOUT,
            task_fetcher,
            blocker_fetcher,
            pull_request_fetcher,
        );
        cache
            .seed_blockers_for_task(&failed_task_id, std::slice::from_ref(&failed_target))
            .await;
        let mut receiver = updates.subscribe();
        let task_ids = HashSet::from([failed_task_id.clone(), successful_task_id.clone()]);

        let _ = cache.task_blockers_with_fresh_keys(task_ids.clone()).await;
        wait_for_refresh(&mut receiver).await;
        let (actual_blockers, actual_fresh_task_ids) =
            cache.task_blockers_with_fresh_keys(task_ids).await;
        let expected_blockers = HashMap::from([
            (
                failed_task_id.clone(),
                vec![blocker_from_target(&failed_target)],
            ),
            (
                successful_task_id.clone(),
                vec![blocker(SessionBlockerState::Waiting)],
            ),
        ]);
        assert_eq!(
            (actual_blockers, actual_fresh_task_ids),
            (expected_blockers, HashSet::from([successful_task_id]),),
        );
    }

    #[rstest]
    #[case::task(tq_change(TqChangeResource::Task))]
    #[case::github(tq_change(TqChangeResource::Github))]
    #[case::unknown(tq_change(TqChangeResource::Unknown))]
    #[tokio::test]
    async fn task_and_github_events_refetch_blockers(
        #[case] event: TqEvent,
        blocker_cache_factory: BlockerCacheFactory,
    ) {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let blocker_fetcher: BlockerFetcher = Arc::new(move |task_ids, mut previous| {
            let calls = Arc::clone(&fetch_calls);
            Box::pin(async move {
                let call = calls.fetch_add(1, Ordering::SeqCst);
                let state = if call == 0 {
                    SessionBlockerState::Waiting
                } else {
                    SessionBlockerState::Resolved
                };
                for task_id in task_ids {
                    previous.insert(task_id.clone(), vec![blocker(state)]);
                }
                Ok(CacheRefresh {
                    value: previous,
                    failed_keys: HashSet::new(),
                    merge_failed_keys: HashSet::new(),
                })
            })
        });
        let cache = blocker_cache_factory(updates, blocker_fetcher);
        let task_ids = HashSet::from(["task-sample".to_string()]);

        let _ = cache.task_blockers_with_fresh_keys(task_ids.clone()).await;
        wait_for_refresh(&mut receiver).await;
        let initial = cache
            .task_blockers_with_fresh_keys(task_ids.clone())
            .await
            .0;
        cache.apply_tq_event(&event).await;
        let _ = receiver.changed().await;
        let _ = cache.task_blockers_with_fresh_keys(task_ids.clone()).await;
        wait_for_refresh(&mut receiver).await;
        let refreshed = cache.task_blockers_with_fresh_keys(task_ids).await.0;

        assert_eq!(
            (initial, refreshed, calls.load(Ordering::SeqCst)),
            (
                HashMap::from([(
                    "task-sample".to_string(),
                    vec![blocker(SessionBlockerState::Waiting)],
                )]),
                HashMap::from([(
                    "task-sample".to_string(),
                    vec![blocker(SessionBlockerState::Resolved)],
                )]),
                2,
            ),
        );
    }

    #[rstest]
    #[case::task(TqChangeResource::Task)]
    #[case::github(TqChangeResource::Github)]
    #[tokio::test]
    async fn task_and_github_events_refetch_only_their_task_ids(
        #[case] resource: TqChangeResource,
        blocker_cache_factory: BlockerCacheFactory,
    ) {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let scopes = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded_scopes = Arc::clone(&scopes);
        let blocker_fetcher: BlockerFetcher = Arc::new(move |task_ids, mut previous| {
            let recorded_scopes = Arc::clone(&recorded_scopes);
            Box::pin(async move {
                recorded_scopes.lock().unwrap().push(task_ids.clone());
                for task_id in task_ids {
                    previous.insert(task_id, vec![blocker(SessionBlockerState::Waiting)]);
                }
                Ok(CacheRefresh {
                    value: previous,
                    failed_keys: HashSet::new(),
                    merge_failed_keys: HashSet::new(),
                })
            })
        });
        let cache = blocker_cache_factory(updates, blocker_fetcher);
        let task_ids = HashSet::from([
            "task-a".to_string(),
            "task-b".to_string(),
            "task-c".to_string(),
        ]);

        let _ = cache.task_blockers_with_fresh_keys(task_ids.clone()).await;
        wait_for_refresh(&mut receiver).await;
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource,
                id: Some("task-a".to_string()),
                origin: None,
                task_ids: Some(vec!["task-b".to_string()]),
            }))
            .await;
        let _ = receiver.changed().await;
        let _ = cache.task_blockers_with_fresh_keys(task_ids).await;
        wait_for_refresh(&mut receiver).await;

        assert_eq!(
            scopes.lock().unwrap().clone(),
            vec![
                HashSet::from([
                    "task-a".to_string(),
                    "task-b".to_string(),
                    "task-c".to_string(),
                ]),
                HashSet::from(["task-a".to_string(), "task-b".to_string()]),
            ],
        );
    }

    #[rstest]
    #[tokio::test]
    async fn invalidating_one_blocker_during_fetch_keeps_other_results(
        blocker_cache_factory: BlockerCacheFactory,
    ) {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let scopes = Arc::new(std::sync::Mutex::new(Vec::new()));
        let fetch_calls = Arc::clone(&calls);
        let fetch_started = Arc::clone(&started);
        let fetch_release = Arc::clone(&release);
        let recorded_scopes = Arc::clone(&scopes);
        let blocker_fetcher: BlockerFetcher = Arc::new(move |task_ids, mut previous| {
            let calls = Arc::clone(&fetch_calls);
            let started = Arc::clone(&fetch_started);
            let release = Arc::clone(&fetch_release);
            let recorded_scopes = Arc::clone(&recorded_scopes);
            Box::pin(async move {
                let call = calls.fetch_add(1, Ordering::SeqCst);
                recorded_scopes.lock().unwrap().push(task_ids.clone());
                started.notify_one();
                release.notified().await;
                let state = if call == 0 {
                    SessionBlockerState::Waiting
                } else {
                    SessionBlockerState::Resolved
                };
                for task_id in task_ids {
                    previous.insert(task_id, vec![blocker(state)]);
                }
                Ok(CacheRefresh {
                    value: previous,
                    failed_keys: HashSet::new(),
                    merge_failed_keys: HashSet::new(),
                })
            })
        });
        let cache = blocker_cache_factory(updates, blocker_fetcher);
        let task_ids = HashSet::from(["task-a".to_string(), "task-b".to_string()]);

        let _ = cache.task_blockers_with_fresh_keys(task_ids.clone()).await;
        started.notified().await;
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-a".to_string()),
                origin: None,
                task_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;
        release.notify_one();
        wait_for_refresh(&mut receiver).await;
        let _ = cache.task_blockers_with_fresh_keys(task_ids.clone()).await;
        started.notified().await;
        release.notify_one();
        wait_for_refresh(&mut receiver).await;
        let (blockers, fresh_keys) = cache.task_blockers_with_fresh_keys(task_ids).await;

        assert_eq!(
            (
                blockers,
                fresh_keys,
                calls.load(Ordering::SeqCst),
                scopes.lock().unwrap().clone(),
            ),
            (
                HashMap::from([
                    (
                        "task-a".to_string(),
                        vec![blocker(SessionBlockerState::Resolved)],
                    ),
                    (
                        "task-b".to_string(),
                        vec![blocker(SessionBlockerState::Waiting)],
                    ),
                ]),
                HashSet::from(["task-a".to_string(), "task-b".to_string()]),
                2,
                vec![
                    HashSet::from(["task-a".to_string(), "task-b".to_string()]),
                    HashSet::from(["task-a".to_string()]),
                ],
            ),
        );
    }

    #[rstest]
    #[tokio::test(start_paused = true)]
    async fn blocker_cache_does_not_refetch_after_ttl_or_failed_retry_delay(
        blocker_cache_factory: BlockerCacheFactory,
    ) {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let blocker_fetcher: BlockerFetcher = Arc::new(move |task_ids, mut previous| {
            let call = fetch_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if call == 0 {
                    return Err("temporary failure".to_string());
                }
                for task_id in task_ids {
                    previous.insert(task_id, vec![blocker(SessionBlockerState::Waiting)]);
                }
                Ok(CacheRefresh {
                    value: previous,
                    failed_keys: HashSet::new(),
                    merge_failed_keys: HashSet::new(),
                })
            })
        });
        let cache = blocker_cache_factory(updates, blocker_fetcher);
        let task_ids = HashSet::from(["task-a".to_string()]);

        let _ = cache.task_blockers_with_fresh_keys(task_ids.clone()).await;
        wait_for_refresh(&mut receiver).await;
        tokio::time::advance(CACHE_TTL * 2).await;
        let _ = cache.task_blockers_with_fresh_keys(task_ids.clone()).await;
        tokio::task::yield_now().await;
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-a".to_string()),
                origin: None,
                task_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;
        let _ = cache.task_blockers_with_fresh_keys(task_ids.clone()).await;
        wait_for_refresh(&mut receiver).await;
        tokio::time::advance(CACHE_TTL * 2).await;
        let _ = cache.task_blockers_with_fresh_keys(task_ids).await;
        tokio::task::yield_now().await;

        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    struct CountingTaskCache {
        cache: SessionEnrichmentCache,
        calls: Arc<AtomicUsize>,
        receiver: tokio::sync::watch::Receiver<()>,
    }

    #[fixture]
    fn counting_task_cache() -> CountingTaskCache {
        let updates = EnrichmentUpdates::new();
        let receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |_session_ids, _, _| {
            let calls = Arc::clone(&fetch_calls);
            Box::pin(async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(SessionTaskMetadata::default())
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        CountingTaskCache {
            cache,
            calls,
            receiver,
        }
    }

    fn head_info(number: u64) -> PrProgressInfo {
        PrProgressInfo {
            pull_request: PrInfo {
                number,
                title: "Example change".to_string(),
                state: PrState::Open,
                url: format!("https://example.test/pull/{number}"),
            },
            ci_state: PrCiState::Successful,
            head_sha: Some("sample-head".to_string()),
        }
    }

    fn task(id: &str, priority: Option<i32>) -> TqTaskSummary {
        TqTaskSummary {
            id: id.to_string(),
            number: 1,
            title: "example task".to_string(),
            status: None,
            updated_at: None,
            priority,
            project_id: None,
            github_links: Vec::new(),
        }
    }

    fn linked_task(id: &str) -> SessionTask {
        SessionTask {
            task_id: id.to_string(),
            task_number: 1,
            task_title: id.to_string(),
            parent_task_id: None,
            is_closed: false,
        }
    }

    #[tokio::test]
    async fn pending_blocker_refresh_does_not_block_task_metadata() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|session_ids, _, _| Box::pin(async move { Ok(metadata(session_ids)) }));
        let blocker_fetcher: BlockerFetcher =
            Arc::new(|_, _| Box::pin(std::future::pending::<Result<BlockerFetchResult, String>>()));
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = SessionEnrichmentCache::with_blocker_fetcher(
            updates,
            FETCH_TIMEOUT,
            task_fetcher,
            blocker_fetcher,
            pull_request_fetcher,
        );
        let session = session("session-a", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        let actual = cache.task_metadata(std::slice::from_ref(&session)).await;
        let expected = metadata(HashSet::from([session.session_id]));

        assert_eq!(actual, expected);
    }

    #[tokio::test]
    async fn seeding_posted_targets_keeps_blockers_visible_before_refresh() {
        let updates = EnrichmentUpdates::new();
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session = session("session-a", None);
        let mut tq_cache = cache.tq.state.lock().await;
        tq_cache.value = metadata(HashSet::from([session.session_id.clone()]));
        tq_cache
            .attempted_at
            .insert(session.session_id.clone(), tokio::time::Instant::now());
        drop(tq_cache);
        let target = "https://github.com/sample-org/sample-repo/issues/17".to_string();
        cache
            .seed_blockers_for_task("task-session-a", std::slice::from_ref(&target))
            .await;
        let actual = cache.task_metadata(std::slice::from_ref(&session)).await;
        let mut expected = metadata(HashSet::from([session.session_id]));
        expected.blockers.insert(
            "task-session-a".to_string(),
            vec![blocker_from_target(&target)],
        );
        assert_eq!(actual, expected);
    }

    #[rstest]
    #[tokio::test]
    async fn seeding_a_blocker_during_fetch_keeps_the_posted_target(
        blocker_cache_factory: BlockerCacheFactory,
    ) {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let fetch_calls = Arc::clone(&calls);
        let fetch_started = Arc::clone(&started);
        let fetch_release = Arc::clone(&release);
        let blocker_fetcher: BlockerFetcher = Arc::new(move |task_ids, mut previous| {
            let call = fetch_calls.fetch_add(1, Ordering::SeqCst);
            let started = Arc::clone(&fetch_started);
            let release = Arc::clone(&fetch_release);
            Box::pin(async move {
                if call >= 1 {
                    started.notify_one();
                }
                if call == 1 {
                    release.notified().await;
                }
                if call < 2 {
                    let state = if call == 0 {
                        SessionBlockerState::Waiting
                    } else {
                        SessionBlockerState::Resolved
                    };
                    for task_id in task_ids {
                        previous.insert(task_id, vec![blocker(state)]);
                    }
                }
                Ok(CacheRefresh {
                    value: previous,
                    failed_keys: HashSet::new(),
                    merge_failed_keys: HashSet::new(),
                })
            })
        });
        let cache = blocker_cache_factory(updates, blocker_fetcher);
        let task_id = "task-a".to_string();
        let task_ids = HashSet::from([task_id.clone()]);
        let target = "https://github.com/sample-org/sample-repo/issues/31".to_string();

        let _ = cache.task_blockers_with_fresh_keys(task_ids.clone()).await;
        wait_for_refresh(&mut receiver).await;
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some(task_id.clone()),
                origin: None,
                task_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;
        let _ = cache.task_blockers_with_fresh_keys(task_ids.clone()).await;
        started.notified().await;
        cache
            .seed_blockers_for_task(&task_id, std::slice::from_ref(&target))
            .await;
        let _ = receiver.changed().await;
        release.notify_one();
        wait_for_refresh(&mut receiver).await;
        let _ = cache.task_blockers_with_fresh_keys(task_ids.clone()).await;
        started.notified().await;
        release.notify_one();
        wait_for_refresh(&mut receiver).await;
        let actual = cache.task_blockers_with_fresh_keys(task_ids).await;

        assert_eq!(
            actual,
            (
                HashMap::from([(
                    task_id,
                    vec![
                        blocker(SessionBlockerState::Waiting),
                        blocker_from_target(&target),
                    ],
                )]),
                HashSet::from(["task-a".to_string()]),
            ),
        );
    }

    #[rstest]
    #[case::unset_priority_keeps_its_tq_position(
        vec![task("task-a", Some(0)), task("task-b", None), task("task-c", Some(-1))],
        (
            HashMap::from([
                ("task-a".to_string(), Some(0)),
                ("task-b".to_string(), None),
                ("task-c".to_string(), Some(-1)),
            ]),
            HashMap::from([
                ("task-a".to_string(), 0),
                ("task-b".to_string(), 1),
                ("task-c".to_string(), 2),
            ]),
        ),
    )]
    #[case::same_priority_shares_order(
        vec![task("task-a", Some(0)), task("task-b", Some(0)), task("task-c", Some(-1))],
        (
            HashMap::from([
                ("task-a".to_string(), Some(0)),
                ("task-b".to_string(), Some(0)),
                ("task-c".to_string(), Some(-1)),
            ]),
            HashMap::from([
                ("task-a".to_string(), 0),
                ("task-b".to_string(), 0),
                ("task-c".to_string(), 1),
            ]),
        ),
    )]
    fn groups_tasks_in_tq_priority_order(
        #[case] tasks: Vec<TqTaskSummary>,
        #[case] expected: (HashMap<String, Option<i32>>, HashMap<String, usize>),
    ) {
        assert_eq!(task_priority_metadata(tasks), expected);
    }

    #[tokio::test]
    async fn refresh_includes_ancestor_session_task_projects() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let task_fetcher: TaskMetadataFetcher = Arc::new(|session_ids, _, _| {
            Box::pin(async move {
                let mut result = metadata(session_ids.clone());
                result.task_projects = session_ids
                    .iter()
                    .map(|session_id| {
                        (
                            format!("task-{session_id}"),
                            format!("project-{session_id}"),
                        )
                    })
                    .collect();
                Ok(result)
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let mut child = session("child-session", None);
        child.ancestor_session_ids = vec!["parent-session".to_string()];

        let initial = cache.task_metadata(std::slice::from_ref(&child)).await;
        wait_for_refresh(&mut receiver).await;
        let refreshed = cache.task_metadata(std::slice::from_ref(&child)).await;
        let expected_ids =
            HashSet::from(["child-session".to_string(), "parent-session".to_string()]);
        let mut expected = metadata(expected_ids);
        expected.task_projects = HashMap::from([
            (
                "task-child-session".to_string(),
                "project-child-session".to_string(),
            ),
            (
                "task-parent-session".to_string(),
                "project-parent-session".to_string(),
            ),
        ]);

        assert_eq!(
            (initial, refreshed),
            (SessionTaskMetadata::default(), expected)
        );
    }

    #[tokio::test]
    async fn failed_session_refresh_is_single_flight_and_is_not_retried_for_the_same_keys() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let fetch_calls = Arc::clone(&calls);
        let fetch_started = Arc::clone(&started);
        let fetch_release = Arc::clone(&release);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, _| {
            let calls = Arc::clone(&fetch_calls);
            let started = Arc::clone(&fetch_started);
            let release = Arc::clone(&fetch_release);
            let call = calls.fetch_add(1, Ordering::SeqCst);
            if call == 0 {
                Box::pin(async move { Ok(metadata(session_ids)) })
            } else {
                Box::pin(async move {
                    started.notify_one();
                    release.notified().await;
                    Err("temporary failure".to_string())
                })
            }
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session_a = session("session-a", None);

        let first = cache.task_metadata(std::slice::from_ref(&session_a)).await;
        wait_for_refresh(&mut receiver).await;
        let cached = cache.task_metadata(std::slice::from_ref(&session_a)).await;
        let session_b = session("session-b", None);
        let during_refresh = cache
            .task_metadata(&[session_a.clone(), session_b.clone()])
            .await;
        started.notified().await;
        let second_during_refresh = cache
            .task_metadata(&[session_a.clone(), session_b.clone()])
            .await;
        release.notify_one();
        wait_for_refresh(&mut receiver).await;
        let after_failure = cache.task_metadata(&[session_a, session_b]).await;

        assert_eq!(
            (
                first,
                cached,
                during_refresh,
                second_during_refresh,
                after_failure,
                calls.load(Ordering::SeqCst),
            ),
            (
                SessionTaskMetadata::default(),
                metadata(HashSet::from(["session-a".to_string()])),
                metadata(HashSet::from(["session-a".to_string()])),
                metadata(HashSet::from(["session-a".to_string()])),
                metadata(HashSet::from(["session-a".to_string()])),
                2,
            )
        );
    }

    #[tokio::test]
    async fn an_unattempted_session_refreshes_inside_the_ttl() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, _| {
            let calls = Arc::clone(&fetch_calls);
            Box::pin(async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(metadata(session_ids))
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session_a = session("session-a", None);
        let session_b = session("session-b", None);

        let first = cache.task_metadata(std::slice::from_ref(&session_a)).await;
        wait_for_refresh(&mut receiver).await;
        let cached_a = cache.task_metadata(std::slice::from_ref(&session_a)).await;
        let stale_for_new_key = cache
            .task_metadata(&[session_a.clone(), session_b.clone()])
            .await;
        wait_for_refresh(&mut receiver).await;
        let refreshed = cache.task_metadata(&[session_a, session_b]).await;

        assert_eq!(
            (
                first,
                cached_a,
                stale_for_new_key,
                refreshed,
                calls.load(Ordering::SeqCst),
            ),
            (
                SessionTaskMetadata::default(),
                metadata(HashSet::from(["session-a".to_string()])),
                metadata(HashSet::from(["session-a".to_string()])),
                metadata(HashSet::from([
                    "session-a".to_string(),
                    "session-b".to_string(),
                ])),
                2,
            )
        );
    }

    #[tokio::test(start_paused = true)]
    async fn refresh_timestamps_cover_every_session_fetched_in_the_batch() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let fetches = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded_fetches = Arc::clone(&fetches);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, _| {
            let recorded_fetches = Arc::clone(&recorded_fetches);
            Box::pin(async move {
                recorded_fetches.lock().unwrap().push(session_ids.clone());
                Ok(metadata(session_ids))
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session_a = session("session-a", None);
        let session_b = session("session-b", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session_a)).await;
        wait_for_refresh(&mut receiver).await;
        tokio::time::advance(Duration::from_secs(20)).await;
        let _ = cache
            .task_metadata(&[session_a.clone(), session_b.clone()])
            .await;
        wait_for_refresh(&mut receiver).await;
        tokio::time::advance(Duration::from_secs(11)).await;
        let _ = cache.task_metadata(&[session_a, session_b]).await;

        assert_eq!(
            fetches.lock().unwrap().clone(),
            vec![
                HashSet::from(["session-a".to_string()]),
                HashSet::from(["session-a".to_string(), "session-b".to_string()]),
            ]
        );
    }

    #[rstest]
    #[case::connected(TqEvent::Connected, true)]
    #[case::task(tq_change(TqChangeResource::Task), true)]
    #[case::project(tq_change(TqChangeResource::Project), true)]
    #[case::agent_session(tq_change(TqChangeResource::AgentSession), true)]
    #[case::github(tq_change(TqChangeResource::Github), true)]
    #[case::unknown(tq_change(TqChangeResource::Unknown), true)]
    #[case::checklist_item(tq_change(TqChangeResource::ChecklistItem), false)]
    #[tokio::test]
    async fn tq_events_invalidate_session_task_metadata(
        #[case] event: TqEvent,
        #[case] should_invalidate: bool,
        counting_task_cache: CountingTaskCache,
    ) {
        let CountingTaskCache {
            cache,
            calls,
            mut receiver,
        } = counting_task_cache;
        let session = session("session-a", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        cache.apply_tq_event(&event).await;
        let notified = receiver.has_changed().is_ok_and(|changed| changed);
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        if should_invalidate {
            let _ = receiver.changed().await;
            wait_for_refresh(&mut receiver).await;
        }

        assert_eq!(
            (notified, calls.load(Ordering::SeqCst)),
            (should_invalidate, if should_invalidate { 2 } else { 1 }),
        );
    }

    #[tokio::test(start_paused = true)]
    async fn failed_pull_request_lookup_retries_after_github_event() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let pull_request_fetcher: PullRequestFetcher = Arc::new(move |_, _| {
            let call = fetch_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if call == 0 {
                    return Err("temporary failure".to_string());
                }
                Ok(HashMap::from([(
                    branch_key("feature/example"),
                    Some(head_info(17)),
                )]))
            })
        });
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session = session_with_branch("session-a");
        let task_metadata = SessionTaskMetadata::default();

        let _ = cache
            .pull_requests(std::slice::from_ref(&session), &task_metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let after_failure = cache
            .pull_requests(std::slice::from_ref(&session), &task_metadata)
            .await;
        tokio::time::advance(CACHE_TTL * 2).await;
        let after_ttl = cache
            .pull_requests(std::slice::from_ref(&session), &task_metadata)
            .await;

        cache
            .apply_tq_event(&tq_change(TqChangeResource::Github))
            .await;
        let _ = receiver.changed().await;
        let after_event = cache
            .pull_requests(std::slice::from_ref(&session), &task_metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let recovered = cache
            .pull_requests(std::slice::from_ref(&session), &task_metadata)
            .await;
        let expected = HashMap::from([(
            "session-a".to_string(),
            vec![SessionPullRequestInfo {
                owner: "example-owner".to_string(),
                repo: "example-repository".to_string(),
                progress: head_info(17),
                from_cwd_branch: true,
            }],
        )]);
        let empty = HashMap::from([("session-a".to_string(), Vec::new())]);

        assert_eq!(
            (
                after_failure,
                after_ttl,
                after_event,
                recovered,
                calls.load(Ordering::SeqCst),
            ),
            (empty.clone(), empty.clone(), empty, expected, 2),
        );
    }

    #[rstest]
    #[case::connected(TqEvent::Connected)]
    #[case::github(tq_change(TqChangeResource::Github))]
    #[case::unknown(tq_change(TqChangeResource::Unknown))]
    #[tokio::test]
    async fn pull_request_cache_refreshes_after_tq_event(#[case] event: TqEvent) {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let pull_request_fetcher: PullRequestFetcher = Arc::new(move |_, _| {
            let call = fetch_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                let mut progress = head_info(17);
                progress.pull_request.title = if call == 0 {
                    "Before event".to_string()
                } else {
                    "After event".to_string()
                };
                Ok(HashMap::from([(
                    branch_key("feature/example"),
                    Some(progress),
                )]))
            })
        });
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session = session_with_branch("session-a");

        let _ = cache
            .pull_requests(
                std::slice::from_ref(&session),
                &SessionTaskMetadata::default(),
            )
            .await;
        wait_for_refresh(&mut receiver).await;
        let before_event = cache
            .pull_requests(
                std::slice::from_ref(&session),
                &SessionTaskMetadata::default(),
            )
            .await;

        cache.apply_tq_event(&event).await;
        let _ = receiver.changed().await;
        let stale_after_event = cache
            .pull_requests(
                std::slice::from_ref(&session),
                &SessionTaskMetadata::default(),
            )
            .await;
        wait_for_refresh(&mut receiver).await;
        let refreshed_after_event = cache
            .pull_requests(
                std::slice::from_ref(&session),
                &SessionTaskMetadata::default(),
            )
            .await;

        let mut before_progress = head_info(17);
        before_progress.pull_request.title = "Before event".to_string();
        let mut after_progress = head_info(17);
        after_progress.pull_request.title = "After event".to_string();
        let expected_before = HashMap::from([(
            "session-a".to_string(),
            vec![SessionPullRequestInfo {
                owner: "example-owner".to_string(),
                repo: "example-repository".to_string(),
                progress: before_progress,
                from_cwd_branch: true,
            }],
        )]);
        let expected_after = HashMap::from([(
            "session-a".to_string(),
            vec![SessionPullRequestInfo {
                owner: "example-owner".to_string(),
                repo: "example-repository".to_string(),
                progress: after_progress,
                from_cwd_branch: true,
            }],
        )]);

        assert_eq!(
            (
                before_event,
                stale_after_event,
                refreshed_after_event,
                calls.load(Ordering::SeqCst),
            ),
            (expected_before.clone(), expected_before, expected_after, 2),
        );
    }

    #[rstest]
    #[tokio::test(start_paused = true)]
    async fn connected_stops_the_tq_cache_ttl_after_existing_ttl_expiry(
        counting_task_cache: CountingTaskCache,
    ) {
        let CountingTaskCache {
            cache,
            calls,
            mut receiver,
        } = counting_task_cache;
        let session = session("session-a", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        tokio::time::advance(CACHE_TTL).await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        cache.apply_tq_event(&TqEvent::Connected).await;
        let _ = receiver.changed().await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        tokio::time::advance(CACHE_TTL * 2).await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        tokio::task::yield_now().await;

        assert_eq!(
            (
                calls.load(Ordering::SeqCst),
                receiver.has_changed().is_ok_and(|changed| changed),
            ),
            (3, false),
        );
    }

    #[tokio::test(start_paused = true)]
    async fn failed_refresh_retries_after_the_retry_interval_when_ttl_is_disabled() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, _| {
            let call = fetch_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if call == 1 {
                    Err("temporary failure".to_string())
                } else {
                    Ok(metadata(session_ids))
                }
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session = session("session-a", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        cache.apply_tq_event(&TqEvent::Connected).await;
        let _ = receiver.changed().await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        tokio::time::advance(CACHE_TTL).await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;

        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[rstest]
    #[tokio::test]
    async fn agent_session_event_refreshes_links_and_only_event_task_details(
        mut event_refresh_harness: EventRefreshHarness,
    ) {
        let session = prime_event_refresh_harness(&mut event_refresh_harness).await;
        let plan = TqRefreshPlan {
            refresh_session_links: true,
            task_ids: HashSet::from(["task-changed".to_string()]),
            ..TqRefreshPlan::default()
        };
        let actual = apply_event_and_refresh(
            &mut event_refresh_harness,
            &session,
            TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::AgentSession,
                id: Some("session-a".to_string()),
                origin: None,
                task_ids: Some(vec!["task-changed".to_string()]),
            }),
        )
        .await;

        assert_eq!(
            (
                event_refresh_harness
                    .plans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                actual,
            ),
            (
                vec![plan],
                SessionTaskMetadata {
                    links: metadata(HashSet::from(["session-a".to_string()])).links,
                    task_projects: HashMap::from([(
                        "task-session-a".to_string(),
                        "Old name".to_string(),
                    )]),
                    task_project_ids: HashMap::from([(
                        "task-session-a".to_string(),
                        "project-a".to_string(),
                    )]),
                    project_names: HashMap::from([(
                        "project-a".to_string(),
                        "Old name".to_string(),
                    )]),
                    ..SessionTaskMetadata::default()
                },
            ),
        );
    }

    #[rstest]
    #[case::task(TqChangeResource::Task)]
    #[case::github(TqChangeResource::Github)]
    #[tokio::test]
    async fn task_and_github_events_refresh_links_and_event_task_details(
        #[case] resource: TqChangeResource,
        mut event_refresh_harness: EventRefreshHarness,
    ) {
        let session = prime_event_refresh_harness(&mut event_refresh_harness).await;
        let plan = TqRefreshPlan {
            refresh_session_links: true,
            task_ids: HashSet::from(["task-a".to_string(), "task-b".to_string()]),
            ..TqRefreshPlan::default()
        };
        let actual = apply_event_and_refresh(
            &mut event_refresh_harness,
            &session,
            TqEvent::Change(TqChangeEvent {
                resource,
                id: Some("task-a".to_string()),
                origin: None,
                task_ids: Some(vec!["task-b".to_string()]),
            }),
        )
        .await;

        assert_eq!(
            (
                event_refresh_harness
                    .plans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                event_refresh_harness
                    .session_sets
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                actual,
            ),
            (
                vec![plan],
                vec![HashSet::from(["session-a".to_string()])],
                SessionTaskMetadata {
                    links: metadata(HashSet::from(["session-a".to_string()])).links,
                    task_projects: HashMap::from([(
                        "task-session-a".to_string(),
                        "Old name".to_string(),
                    )]),
                    task_project_ids: HashMap::from([(
                        "task-session-a".to_string(),
                        "project-a".to_string(),
                    )]),
                    project_names: HashMap::from([(
                        "project-a".to_string(),
                        "Old name".to_string(),
                    )]),
                    ..SessionTaskMetadata::default()
                },
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn project_event_refreshes_project_names_without_task_details(
        mut event_refresh_harness: EventRefreshHarness,
    ) {
        let session = prime_event_refresh_harness(&mut event_refresh_harness).await;
        let plan = TqRefreshPlan {
            refresh_projects: true,
            ..TqRefreshPlan::default()
        };
        let actual = apply_event_and_refresh(
            &mut event_refresh_harness,
            &session,
            TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Project,
                id: None,
                origin: None,
                task_ids: None,
            }),
        )
        .await;

        assert_eq!(
            (
                event_refresh_harness
                    .plans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                actual,
            ),
            (
                vec![plan],
                SessionTaskMetadata {
                    links: metadata(HashSet::from(["session-a".to_string()])).links,
                    task_projects: HashMap::from([(
                        "task-session-a".to_string(),
                        "New name".to_string(),
                    )]),
                    task_project_ids: HashMap::from([(
                        "task-session-a".to_string(),
                        "project-a".to_string(),
                    )]),
                    project_names: HashMap::from([(
                        "project-a".to_string(),
                        "New name".to_string(),
                    )]),
                    ..SessionTaskMetadata::default()
                },
            ),
        );
    }

    #[rstest]
    #[case::agent_session(TqChangeResource::AgentSession, true, false, true)]
    #[case::task(TqChangeResource::Task, true, false, true)]
    #[case::github(TqChangeResource::Github, true, false, true)]
    #[case::project(TqChangeResource::Project, false, true, false)]
    #[tokio::test]
    async fn event_refresh_is_shared_across_different_session_sets(
        #[case] resource: TqChangeResource,
        #[case] refresh_session_links: bool,
        #[case] refresh_projects: bool,
        #[case] refresh_task_details: bool,
        mut event_refresh_harness: EventRefreshHarness,
    ) {
        let sessions = [
            session("session-a", None),
            session("session-b", None),
            session("session-c", None),
        ];
        prime_event_refresh_harness_sessions(&mut event_refresh_harness, &sessions).await;
        let request_sets = [
            vec![sessions[0].clone(), sessions[1].clone()],
            vec![sessions[1].clone(), sessions[2].clone()],
            vec![sessions[2].clone()],
        ];
        for request in &request_sets {
            let _ = event_refresh_harness.cache.task_metadata(request).await;
        }

        let event_task_ids = refresh_task_details.then(|| vec!["task-changed".to_string()]);
        event_refresh_harness
            .cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource,
                id: refresh_task_details.then(|| "task-changed".to_string()),
                origin: None,
                task_ids: event_task_ids,
            }))
            .await;
        let _ = event_refresh_harness.receiver.changed().await;
        let _ = event_refresh_harness
            .cache
            .task_metadata(&request_sets[0])
            .await;
        wait_for_refresh(&mut event_refresh_harness.receiver).await;
        for request in &request_sets[1..] {
            let _ = event_refresh_harness.cache.task_metadata(request).await;
        }
        let actual = event_refresh_harness
            .cache
            .task_metadata(&request_sets[2])
            .await;
        let expected = SessionTaskMetadata {
            links: metadata(HashSet::from([
                "session-a".to_string(),
                "session-b".to_string(),
                "session-c".to_string(),
            ]))
            .links,
            task_projects: HashMap::from([(
                "task-session-a".to_string(),
                if refresh_projects {
                    "New name"
                } else {
                    "Old name"
                }
                .to_string(),
            )]),
            task_project_ids: HashMap::from([(
                "task-session-a".to_string(),
                "project-a".to_string(),
            )]),
            project_names: HashMap::from([(
                "project-a".to_string(),
                if refresh_projects {
                    "New name"
                } else {
                    "Old name"
                }
                .to_string(),
            )]),
            ..SessionTaskMetadata::default()
        };
        let expected_task_ids = if refresh_task_details {
            HashSet::from(["task-changed".to_string()])
        } else {
            HashSet::new()
        };
        let expected_session_set = if refresh_session_links {
            HashSet::from([
                "session-a".to_string(),
                "session-b".to_string(),
                "session-c".to_string(),
            ])
        } else {
            HashSet::new()
        };

        assert_eq!(
            (
                event_refresh_harness
                    .plans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                event_refresh_harness
                    .session_sets
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                actual,
            ),
            (
                vec![TqRefreshPlan {
                    refresh_session_links,
                    refresh_projects,
                    task_ids: expected_task_ids,
                    ..TqRefreshPlan::default()
                }],
                vec![expected_session_set],
                expected,
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn a_new_session_set_uses_only_its_newly_linked_task_details(
        mut event_refresh_harness: EventRefreshHarness,
    ) {
        let first_session = session("session-a", None);
        let new_session = session("session-b", None);
        prime_event_refresh_harness_sessions(
            &mut event_refresh_harness,
            std::slice::from_ref(&first_session),
        )
        .await;

        let _ = event_refresh_harness
            .cache
            .task_metadata(std::slice::from_ref(&new_session))
            .await;
        wait_for_refresh(&mut event_refresh_harness.receiver).await;
        let actual = event_refresh_harness
            .cache
            .task_metadata(std::slice::from_ref(&new_session))
            .await;
        let mut expected = metadata(HashSet::from([
            "session-a".to_string(),
            "session-b".to_string(),
        ]));
        expected.task_projects =
            HashMap::from([("task-session-a".to_string(), "Old name".to_string())]);
        expected.task_project_ids =
            HashMap::from([("task-session-a".to_string(), "project-a".to_string())]);
        expected.project_names = HashMap::from([("project-a".to_string(), "Old name".to_string())]);

        assert_eq!(
            (
                event_refresh_harness
                    .plans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                event_refresh_harness
                    .session_sets
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                actual,
            ),
            (
                vec![TqRefreshPlan::default()],
                vec![HashSet::from(["session-b".to_string()])],
                expected,
            ),
        );
    }

    #[rstest]
    #[tokio::test(start_paused = true)]
    async fn routine_ttl_refresh_uses_only_the_current_session_set(
        mut event_refresh_harness: EventRefreshHarness,
    ) {
        let sessions = [
            session("session-a", None),
            session("session-b", None),
            session("session-c", None),
        ];
        prime_event_refresh_harness_sessions(&mut event_refresh_harness, &sessions).await;
        tokio::time::advance(CACHE_TTL + Duration::from_secs(1)).await;

        let _ = event_refresh_harness
            .cache
            .task_metadata(std::slice::from_ref(&sessions[0]))
            .await;
        wait_for_refresh(&mut event_refresh_harness.receiver).await;
        let actual = event_refresh_harness
            .cache
            .task_metadata(std::slice::from_ref(&sessions[0]))
            .await;
        let mut expected = metadata(HashSet::from([
            "session-a".to_string(),
            "session-b".to_string(),
            "session-c".to_string(),
        ]));
        expected.task_projects =
            HashMap::from([("task-session-a".to_string(), "Old name".to_string())]);
        expected.task_project_ids =
            HashMap::from([("task-session-a".to_string(), "project-a".to_string())]);
        expected.project_names = HashMap::from([("project-a".to_string(), "Old name".to_string())]);

        assert_eq!(
            (
                event_refresh_harness
                    .plans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                event_refresh_harness
                    .session_sets
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                actual,
            ),
            (
                vec![TqRefreshPlan::full()],
                vec![HashSet::from(["session-a".to_string()])],
                expected,
            ),
        );
    }

    #[tokio::test]
    async fn invalidation_during_fetch_causes_another_refresh() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let fetch_calls = Arc::clone(&calls);
        let fetch_started = Arc::clone(&started);
        let fetch_release = Arc::clone(&release);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, _| {
            let calls = Arc::clone(&fetch_calls);
            let started = Arc::clone(&fetch_started);
            let release = Arc::clone(&fetch_release);
            Box::pin(async move {
                calls.fetch_add(1, Ordering::SeqCst);
                started.notify_one();
                release.notified().await;
                Ok(metadata(session_ids))
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session = session("session-a", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        started.notified().await;
        cache
            .apply_tq_event(&tq_change(TqChangeResource::Task))
            .await;
        let _ = receiver.changed().await;
        release.notify_one();
        wait_for_refresh(&mut receiver).await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        started.notified().await;
        release.notify_one();
        wait_for_refresh(&mut receiver).await;

        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn partial_event_refresh_loads_links_for_all_requested_sessions() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded_calls = Arc::clone(&calls);
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let fetch_started = Arc::clone(&started);
        let fetch_release = Arc::clone(&release);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, plan| {
            let recorded_calls = Arc::clone(&recorded_calls);
            let started = Arc::clone(&fetch_started);
            let release = Arc::clone(&fetch_release);
            Box::pin(async move {
                let call_index = {
                    let mut calls = recorded_calls
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let call_index = calls.len();
                    calls.push((session_ids.clone(), plan));
                    call_index
                };
                if call_index == 0 {
                    started.notify_one();
                    release.notified().await;
                }
                Ok(metadata(session_ids))
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let first_session = session("session-first", None);
        let second_session = session("session-second", None);

        let _ = cache
            .task_metadata(std::slice::from_ref(&first_session))
            .await;
        started.notified().await;
        let _ = cache
            .task_metadata(std::slice::from_ref(&second_session))
            .await;
        cache
            .apply_tq_event(&tq_change(TqChangeResource::Task))
            .await;
        let _ = receiver.changed().await;
        release.notify_one();
        wait_for_refresh(&mut receiver).await;

        let _ = cache
            .task_metadata(std::slice::from_ref(&second_session))
            .await;
        wait_for_refresh(&mut receiver).await;
        let actual = cache
            .task_metadata(std::slice::from_ref(&second_session))
            .await;
        let state = cache.tq.state.lock().await;
        let attempted_session_ids = state.attempted_at.keys().cloned().collect::<HashSet<_>>();

        assert_eq!(
            (
                calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                actual,
                attempted_session_ids,
            ),
            (
                vec![
                    (
                        HashSet::from(["session-first".to_string()]),
                        TqRefreshPlan::default(),
                    ),
                    (
                        HashSet::from(["session-first".to_string(), "session-second".to_string(),]),
                        TqRefreshPlan {
                            refresh_session_links: true,
                            task_ids: HashSet::from(["task-sample".to_string()]),
                            ..TqRefreshPlan::default()
                        },
                    ),
                ],
                metadata(HashSet::from([
                    "session-first".to_string(),
                    "session-second".to_string(),
                ])),
                HashSet::from(["session-first".to_string(), "session-second".to_string(),]),
            ),
        );
    }

    #[tokio::test]
    async fn stale_partial_fetch_requeues_its_plan_with_events_received_in_flight() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let plans = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded_plans = Arc::clone(&plans);
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let fetch_started = Arc::clone(&started);
        let fetch_release = Arc::clone(&release);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, plan| {
            let recorded_plans = Arc::clone(&recorded_plans);
            let started = Arc::clone(&fetch_started);
            let release = Arc::clone(&fetch_release);
            let should_block =
                plan.task_ids == HashSet::from(["task-a".to_string()]) && !plan.refresh_projects;
            Box::pin(async move {
                recorded_plans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(plan);
                if should_block {
                    started.notify_one();
                    release.notified().await;
                }
                Ok(metadata(session_ids))
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session = session("session-a", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        cache.apply_tq_event(&TqEvent::Connected).await;
        let _ = receiver.changed().await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        plans
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();

        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-a".to_string()),
                origin: None,
                task_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        started.notified().await;
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Project,
                id: None,
                origin: None,
                task_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;
        release.notify_one();
        wait_for_refresh(&mut receiver).await;

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        let refreshed = cache.task_metadata(std::slice::from_ref(&session)).await;
        let state = cache.tq.state.lock().await;
        let attempted_session_ids = state.attempted_at.keys().cloned().collect::<HashSet<_>>();

        assert_eq!(
            (
                plans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                attempted_session_ids,
                state.cache_ttl,
                refreshed,
            ),
            (
                vec![
                    TqRefreshPlan {
                        refresh_session_links: true,
                        task_ids: HashSet::from(["task-a".to_string()]),
                        ..TqRefreshPlan::default()
                    },
                    TqRefreshPlan {
                        refresh_session_links: true,
                        refresh_projects: true,
                        task_ids: HashSet::from(["task-a".to_string()]),
                        ..TqRefreshPlan::default()
                    }
                ],
                HashSet::from(["session-a".to_string()]),
                None,
                metadata(HashSet::from(["session-a".to_string()])),
            ),
        );
    }

    #[rstest]
    #[case::task_fetch_error(TqChangeResource::Task, true)]
    #[case::partial_task_details_failure(TqChangeResource::Task, false)]
    #[case::project_fetch_error(TqChangeResource::Project, true)]
    #[tokio::test]
    async fn failed_event_fetch_retries_with_a_full_plan(
        #[case] first_resource: TqChangeResource,
        #[case] return_fetch_error: bool,
    ) {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let plans = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded_plans = Arc::clone(&plans);
        let calls = Arc::new(AtomicUsize::new(0));
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, plan| {
            let recorded_plans = Arc::clone(&recorded_plans);
            let call = calls.fetch_add(1, Ordering::SeqCst);
            let return_fetch_error = return_fetch_error;
            Box::pin(async move {
                recorded_plans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(plan);
                if call == 0 && return_fetch_error {
                    return Err("task metadata fetch failed".to_string());
                }
                let mut refreshed = metadata(session_ids);
                if call == 0 {
                    refreshed.task_details_refresh_failed = true;
                }
                Ok(refreshed)
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session = session("session-a", None);

        let first_event = TqChangeEvent {
            resource: first_resource,
            id: Some("task-a".to_string()),
            origin: None,
            task_ids: None,
        };
        let mut first_plan = TqRefreshPlan::default();
        first_plan.include_event(&first_event);
        cache.apply_tq_event(&TqEvent::Change(first_event)).await;
        let _ = receiver.changed().await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;

        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-b".to_string()),
                origin: None,
                task_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;

        let mut retry_plan = TqRefreshPlan::full();
        retry_plan.refresh_session_links = true;
        retry_plan.refresh_projects = first_plan.refresh_projects;
        retry_plan.task_ids.insert("task-b".to_string());
        assert_eq!(
            plans
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
            vec![first_plan, retry_plan],
        );
    }

    #[tokio::test(start_paused = true)]
    async fn partial_default_fetch_failure_retries_with_a_full_plan() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let plans = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded_plans = Arc::clone(&plans);
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, plan| {
            let call = fetch_calls.fetch_add(1, Ordering::SeqCst);
            let recorded_plans = Arc::clone(&recorded_plans);
            Box::pin(async move {
                recorded_plans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(plan);
                let mut refreshed = metadata(session_ids);
                if call == 0 {
                    refreshed.refreshed_task_ids = Some(HashSet::new());
                    refreshed.task_details_refresh_failed = true;
                }
                Ok(refreshed)
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session = session("session-unfetched", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        let after_failure = cache.task_metadata(std::slice::from_ref(&session)).await;
        let failed_session_ids = cache
            .tq
            .state
            .lock()
            .await
            .failed_at
            .keys()
            .cloned()
            .collect::<HashSet<_>>();
        tokio::time::advance(FAILED_RETRY_INTERVAL).await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        let refreshed = cache.task_metadata(std::slice::from_ref(&session)).await;
        let state = cache.tq.state.lock().await;
        let remaining_failed_session_ids = state.failed_at.keys().cloned().collect::<HashSet<_>>();

        assert_eq!(
            (
                after_failure,
                failed_session_ids,
                plans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                refreshed,
                remaining_failed_session_ids,
                calls.load(Ordering::SeqCst),
            ),
            (
                metadata(HashSet::from(["session-unfetched".to_string()])),
                HashSet::from(["session-unfetched".to_string()]),
                vec![TqRefreshPlan::default(), TqRefreshPlan::full()],
                metadata(HashSet::from(["session-unfetched".to_string()])),
                HashSet::new(),
                2,
            ),
        );
    }

    #[tokio::test]
    async fn timeout_releases_refresh_and_retains_the_last_known_metadata() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, _| {
            let calls = Arc::clone(&fetch_calls);
            let call = calls.fetch_add(1, Ordering::SeqCst);
            if call == 1 {
                Box::pin(async {
                    std::future::pending::<Result<SessionTaskMetadata, String>>().await
                })
            } else {
                Box::pin(async move { Ok(metadata(session_ids)) })
            }
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(
            updates,
            Duration::from_millis(10),
            task_fetcher,
            pull_request_fetcher,
        );
        let session_a = session("session-a", None);
        let session_b = session("session-b", None);
        let session_c = session("session-c", None);

        let first = cache.task_metadata(std::slice::from_ref(&session_a)).await;
        wait_for_refresh(&mut receiver).await;
        let primed = cache.task_metadata(std::slice::from_ref(&session_a)).await;
        let refresh_before_timeout = cache
            .task_metadata(&[session_a.clone(), session_b.clone()])
            .await;
        wait_for_refresh(&mut receiver).await;
        let after_timeout = cache
            .task_metadata(&[session_a.clone(), session_b.clone()])
            .await;
        let refresh_after_timeout = cache
            .task_metadata(&[session_a.clone(), session_b.clone(), session_c.clone()])
            .await;
        wait_for_refresh(&mut receiver).await;
        let refreshed = cache
            .task_metadata(&[session_a, session_b, session_c])
            .await;

        assert_eq!(
            (
                first,
                primed.clone(),
                refresh_before_timeout,
                after_timeout,
                refresh_after_timeout,
                refreshed,
                calls.load(Ordering::SeqCst),
            ),
            (
                SessionTaskMetadata::default(),
                metadata(HashSet::from(["session-a".to_string()])),
                metadata(HashSet::from(["session-a".to_string()])),
                metadata(HashSet::from(["session-a".to_string()])),
                metadata(HashSet::from(["session-a".to_string()])),
                metadata(HashSet::from([
                    "session-a".to_string(),
                    "session-b".to_string(),
                    "session-c".to_string(),
                ])),
                3,
            ),
        );
    }

    #[tokio::test]
    async fn branch_cached_pr_results_are_mapped_to_each_session() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let pull_request_fetcher: PullRequestFetcher = Arc::new(move |_, _| {
            let calls = Arc::clone(&fetch_calls);
            Box::pin(async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(HashMap::from([(
                    PullRequestKey::Branch((
                        "example-owner".to_string(),
                        "example-repository".to_string(),
                        "feature/example".to_string(),
                    )),
                    Some(head_info(17)),
                )]))
            })
        });
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let first = session_with_branch("session-one");
        let second = session_with_branch("session-two");

        let initial = cache
            .pull_requests(
                std::slice::from_ref(&first),
                &SessionTaskMetadata::default(),
            )
            .await;
        wait_for_refresh(&mut receiver).await;
        let shared_branch = cache
            .pull_requests(
                &[first.clone(), second.clone()],
                &SessionTaskMetadata::default(),
            )
            .await;

        let first_pr = SessionPullRequestInfo {
            owner: "example-owner".to_string(),
            repo: "example-repository".to_string(),
            progress: head_info(17),
            from_cwd_branch: true,
        };
        let second_pr = SessionPullRequestInfo {
            owner: "example-owner".to_string(),
            repo: "example-repository".to_string(),
            progress: head_info(17),
            from_cwd_branch: true,
        };
        assert_eq!(
            (initial, shared_branch, calls.load(Ordering::SeqCst)),
            (
                HashMap::from([("session-one".to_string(), Vec::new())]),
                HashMap::from([
                    ("session-one".to_string(), vec![first_pr]),
                    ("session-two".to_string(), vec![second_pr]),
                ]),
                1,
            ),
        );
    }

    #[tokio::test]
    async fn task_linked_prs_join_existing_prs_without_duplicates() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let requested_number_queries = Arc::new(std::sync::Mutex::new(Vec::new()));
        let requested_queries = Arc::clone(&requested_number_queries);
        let pull_request_fetcher: PullRequestFetcher = Arc::new(move |_, number_queries| {
            let requested_queries = Arc::clone(&requested_queries);
            Box::pin(async move {
                *requested_queries
                    .lock()
                    .expect("query recorder lock should not be poisoned") = number_queries.clone();
                let mut results = number_queries
                    .into_iter()
                    .map(|query| {
                        (
                            PullRequestKey::Number(query.key()),
                            Some(head_info(query.number)),
                        )
                    })
                    .collect::<HashMap<_, _>>();
                results.insert(branch_key("cwd-branch"), Some(head_info(17)));
                Ok(results)
            })
        });
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let mut current_session = session_with_branch_name("session-multiple", "cwd-branch");
        let cwd_context = current_session
            .pr_context
            .clone()
            .expect("cwd context exists");
        current_session.created_pr_urls = vec![
            "https://github.com/example-owner/example-repository/pull/23".to_string(),
            "https://github.com/example-owner/example-repository/pull/23".to_string(),
        ];
        let mut linked_cwd_pr = tq_pr_link("linked-cwd-pr", 17);
        linked_cwd_pr.owner = Some("EXAMPLE-OWNER".to_string());
        linked_cwd_pr.repo = Some("EXAMPLE-REPOSITORY".to_string());
        linked_cwd_pr.url =
            Some("https://github.com/EXAMPLE-OWNER/EXAMPLE-REPOSITORY/pull/17".to_string());
        let mut task_only_pr = tq_pr_link("linked-task-pr", 29);
        task_only_pr.url = None;
        let mut list_task = task("task-current", None);
        list_task.github_links = vec![
            linked_cwd_pr,
            tq_pr_link("linked-created-pr", 23),
            task_only_pr,
        ];
        let task_metadata = SessionTaskMetadata {
            links: HashMap::from([(
                current_session.session_id.clone(),
                vec![linked_task("task-current")],
            )]),
            github_links: HashMap::from([("task-current".to_string(), list_task.github_links)]),
            ..SessionTaskMetadata::default()
        };

        let initial = cache
            .pull_requests(std::slice::from_ref(&current_session), &task_metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let pull_requests = cache
            .pull_requests(std::slice::from_ref(&current_session), &task_metadata)
            .await;

        assert_eq!(
            (
                initial,
                pull_requests,
                requested_number_queries
                    .lock()
                    .expect("query recorder lock should not be poisoned")
                    .clone()
            ),
            (
                HashMap::from([("session-multiple".to_string(), Vec::new())]),
                HashMap::from([(
                    "session-multiple".to_string(),
                    vec![
                        SessionPullRequestInfo {
                            owner: cwd_context.owner,
                            repo: cwd_context.repo,
                            progress: head_info(17),
                            from_cwd_branch: true,
                        },
                        SessionPullRequestInfo {
                            owner: "example-owner".to_string(),
                            repo: "example-repository".to_string(),
                            progress: head_info(23),
                            from_cwd_branch: false,
                        },
                        SessionPullRequestInfo {
                            owner: "example-owner".to_string(),
                            repo: "example-repository".to_string(),
                            progress: head_info(29),
                            from_cwd_branch: false,
                        },
                    ],
                )]),
                vec![
                    pr_query(23),
                    pr_query_with_owner_repo("EXAMPLE-OWNER", "EXAMPLE-REPOSITORY", 17),
                    pr_query(29),
                ],
            ),
        );
    }

    fn tq_pr_link(id: &str, number: u64) -> TqGithubLink {
        TqGithubLink {
            id: id.to_string(),
            kind: Some("pull_request".to_string()),
            owner: Some("example-owner".to_string()),
            repo: Some("example-repository".to_string()),
            number: Some(number),
            title: None,
            url: Some(format!(
                "https://github.com/example-owner/example-repository/pull/{number}"
            )),
            state: None,
        }
    }

    fn pr_query(number: u64) -> PrNumberQuery {
        pr_query_with_owner_repo("example-owner", "example-repository", number)
    }

    fn pr_query_with_owner_repo(owner: &str, repo: &str, number: u64) -> PrNumberQuery {
        PrNumberQuery {
            owner: owner.to_string(),
            repo: repo.to_string(),
            number,
        }
    }
}
