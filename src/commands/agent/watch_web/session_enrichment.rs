use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use super::EnrichmentUpdates;
use super::approvals::{ApprovalLookup, live_lookup};
use crate::commands::agent::tq_session_tasks::SessionTask;
use crate::commands::agent::types::{Session, SessionStatus};
use crate::commands::agent::wait::Lookup;
use crate::infra::github::{PrNumberQuery, PrProgressInfo, PrState};
use crate::infra::tq::TqGithubLink;

mod approvals;
mod cache;
mod cache_refresh;
mod open_pull_requests;
mod task_metadata_fetch;
mod task_metadata_wait;
mod task_projects;
mod task_pull_requests;
pub(super) use task_pull_requests::normalized_pull_request_key;
mod tq_events;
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
use task_metadata_fetch::{TqRefreshPlan, fetch_task_metadata};

const FETCH_TIMEOUT: Duration = Duration::from_secs(35);
pub(super) async fn detected_tq_client() -> Result<Option<crate::infra::tq::TqClient>, String> {
    task_metadata_fetch::detected_tq_client().await
}

/// A session's project can come from the tasks of its ancestors.
fn ids_with_ancestors<S: Borrow<Session>>(sessions: &[S]) -> HashSet<String> {
    sessions
        .iter()
        .flat_map(|session| {
            let session = <S as Borrow<Session>>::borrow(session);
            std::iter::once(session.session_id.clone())
                .chain(session.ancestor_session_ids.iter().cloned())
        })
        .collect()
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

pub(super) type FetchFuture<T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'static>>;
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
    approvals: Arc<std::sync::Mutex<BlockerMetadata>>,
    approval_seeds: Arc<std::sync::atomic::AtomicU64>,
    approval_lookup: ApprovalLookup,
    pull_request_states: Arc<std::sync::Mutex<Arc<Lookup>>>,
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
        Self::with_fetchers_and_blocker(
            updates,
            FETCH_TIMEOUT,
            task_fetcher,
            blocker_fetcher,
            pull_request_fetcher,
        )
    }

    fn with_fetchers_and_blocker(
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
            approvals: Arc::default(),
            approval_seeds: Arc::default(),
            approval_lookup: live_lookup(),
            pull_request_states: Arc::default(),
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

    pub(super) async fn task_metadata<S: Borrow<Session> + Sync>(
        &self,
        sessions: &[S],
    ) -> SessionTaskMetadata {
        self.task_metadata_with_fresh_blocker_task_ids(sessions)
            .await
            .0
    }

    pub(in crate::commands::agent::watch_web) async fn task_metadata_with_fresh_blocker_task_ids<
        S: Borrow<Session> + Sync,
    >(
        &self,
        sessions: &[S],
    ) -> (SessionTaskMetadata, HashSet<String>) {
        if sessions.is_empty() {
            return (SessionTaskMetadata::default(), HashSet::new());
        }

        let session_ids = ids_with_ancestors(sessions);
        let current_session_ids = session_ids.clone();
        let requested_session_ids = session_ids;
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
                requested_session_ids,
                None,
                move |previous, _, all_requested_session_ids| {
                    let event_plan = {
                        let mut pending = pending_tq_refresh_for_fetch
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        std::mem::take(&mut *pending)
                    };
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
                    let session_ids_to_refresh = if let Some(event_plan) = &event_plan {
                        if event_plan.refresh_all {
                            all_requested_session_ids
                        } else {
                            event_plan.session_ids.clone()
                        }
                    } else {
                        current_session_ids
                    };
                    let event_plan_for_incomplete = event_plan.clone();
                    let requested_session_ids = session_ids_to_refresh.clone();
                    let fetch = fetcher(session_ids_to_refresh, previous, refresh_plan);
                    async move {
                        let mut metadata = fetch.await?;
                        if metadata.task_details_refresh_failed {
                            retry_tq_refresh_plan(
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
                        let pending_plan = pending_tq_refresh
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .clone();
                        if let Some(plan) = pending_plan {
                            if plan.refresh_all {
                                all_requested.clone()
                            } else if plan.session_ids.is_empty() {
                                requested.clone()
                            } else {
                                plan.session_ids
                            }
                        } else {
                            requested.clone()
                        }
                    }),
                    on_discarded_result: Arc::new(move |reason, stale_keys| {
                        let discarded_plan = captured_event_plan_for_stale
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .take();
                        if reason == DiscardReason::FetchFailed {
                            retry_tq_refresh_plan(&pending_tq_refresh_for_stale, discarded_plan);
                            return;
                        }
                        let Some(mut stale_plan) = discarded_plan else {
                            return;
                        };
                        if reason == DiscardReason::StaleResult {
                            if stale_plan.refresh_all {
                                return;
                            }
                            stale_plan
                                .session_ids
                                .retain(|session_id| stale_keys.contains(session_id));
                            if stale_plan.session_ids.is_empty() {
                                return;
                            }
                        }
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
        self.append_approvals(&mut metadata.blockers);
        (metadata, fresh_blocker_task_ids)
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

fn retry_tq_refresh_plan(
    pending_tq_refresh: &std::sync::Mutex<Option<TqRefreshPlan>>,
    failed_plan: Option<TqRefreshPlan>,
) {
    match failed_plan {
        Some(failed_plan) if !failed_plan.refresh_all => {
            merge_pending_tq_refresh_plan(pending_tq_refresh, failed_plan);
        }
        failed_plan => set_full_tq_refresh_plan(pending_tq_refresh, failed_plan),
    }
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
        EventRefreshHarness, blocker, branch_key, cache_with_fetchers, event_refresh_harness,
        metadata, prime_event_refresh_harness_sessions, session, session_with_branch,
        session_with_branch_name, wait_for_refresh,
    };
    use super::*;
    use crate::commands::agent::tq_session_tasks::task_priority_metadata;
    use crate::commands::agent::watch_web::blockers::{SessionBlockerState, blocker_from_target};
    use crate::infra::github::{PrCiState, PrInfo, PrProgressInfo, PrState};
    use crate::infra::tq::{TqGithubLink, TqTaskSummary};
    use rstest::rstest;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;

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

    fn head_info(number: u64) -> PrProgressInfo {
        PrProgressInfo {
            pull_request: PrInfo {
                number,
                title: "Example change".to_string(),
                state: PrState::Open,
                url: format!("https://example.test/pull/{number}"),
                merged_at: None,
            },
            ci_state: PrCiState::Successful,
            head_sha: Some("sample-head".to_string()),
            mergeable: None,
            closed_at: None,
            ready_to_merge_since: None,
        }
    }

    fn task(id: &str, priority: Option<i32>) -> TqTaskSummary {
        TqTaskSummary {
            id: id.to_string(),
            number: 1,
            title: "example task".to_string(),
            status: None,
            status_reason: None,
            updated_at: None,
            priority,
            labels: Vec::new(),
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
    async fn a_waited_approval_reads_as_the_only_blocker_of_its_task() {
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
        let target = "approved:https://github.com/sample-org/sample-repo/pull/17".to_string();
        let view = blocker_from_target(&target);
        cache.seed_approvals("task-session-a", vec![view.clone()]);
        cache
            .seed_blockers_for_task("task-session-a", std::slice::from_ref(&target))
            .await;

        let actual = cache.task_metadata(std::slice::from_ref(&session)).await;

        let mut expected = metadata(HashSet::from([session.session_id]));
        expected
            .blockers
            .insert("task-session-a".to_string(), vec![view]);
        assert_eq!(actual, expected);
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

    #[rstest]
    #[case::delegate_sharing_task_with_ancestor(
        "delegate",
        &["owner"],
        "task-shared",
        &[("owner", "task-shared")],
        &[("task-shared", &[29_u64, 31][..])],
        &[],
    )]
    #[case::owner_without_task_ancestor(
        "owner",
        &[],
        "task-owned",
        &[],
        &[("task-owned", &[29_u64, 31][..])],
        &[29, 31],
    )]
    #[case::ancestor_linked_to_another_task(
        "delegate",
        &["owner"],
        "task-owned",
        &[("owner", "task-other")],
        &[("task-owned", &[41_u64][..]), ("task-other", &[29_u64][..])],
        &[41],
    )]
    #[tokio::test]
    async fn task_linked_prs_belong_to_the_session_without_a_linked_task_ancestor(
        #[case] session_id: &str,
        #[case] ancestor_session_ids: &[&str],
        #[case] session_task_id: &str,
        #[case] ancestor_task_links: &[(&str, &str)],
        #[case] task_pr_numbers: &[(&str, &[u64])],
        #[case] expected_pr_numbers: &[u64],
    ) {
        assert_eq!(
            run_task_linked_pr_case(
                session_id,
                ancestor_session_ids,
                session_task_id,
                ancestor_task_links,
                task_pr_numbers,
            )
            .await,
            (
                expected_task_prs(session_id, expected_pr_numbers),
                expected_pr_numbers
                    .iter()
                    .map(|number| pr_query(*number))
                    .collect(),
                !expected_pr_numbers.is_empty(),
            ),
        );
    }

    async fn run_task_linked_pr_case(
        session_id: &str,
        ancestor_session_ids: &[&str],
        session_task_id: &str,
        ancestor_task_links: &[(&str, &str)],
        task_pr_numbers: &[(&str, &[u64])],
    ) -> (
        HashMap<String, Vec<SessionPullRequestInfo>>,
        Vec<PrNumberQuery>,
        bool,
    ) {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let requested_number_queries = Arc::new(std::sync::Mutex::new(Vec::new()));
        let requested_queries = Arc::clone(&requested_number_queries);
        let fetch_started = Arc::new(Notify::new());
        let fetch_started_by_worker = Arc::clone(&fetch_started);
        let pull_request_fetcher: PullRequestFetcher = Arc::new(move |_, number_queries| {
            let requested_queries = Arc::clone(&requested_queries);
            let fetch_started = Arc::clone(&fetch_started_by_worker);
            Box::pin(async move {
                fetch_started.notify_one();
                *requested_queries
                    .lock()
                    .expect("query recorder lock should not be poisoned") = number_queries.clone();
                Ok(number_queries
                    .into_iter()
                    .map(|query| {
                        (
                            PullRequestKey::Number(query.key()),
                            Some(head_info(query.number)),
                        )
                    })
                    .collect())
            })
        });
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let mut current_session = session(session_id, None);
        current_session.ancestor_session_ids = ancestor_session_ids
            .iter()
            .map(|session_id| (*session_id).to_string())
            .collect();

        let mut links =
            HashMap::from([(session_id.to_string(), vec![linked_task(session_task_id)])]);
        for (ancestor_session_id, task_id) in ancestor_task_links {
            links.insert(
                (*ancestor_session_id).to_string(),
                vec![linked_task(task_id)],
            );
        }
        let github_links = task_pr_numbers
            .iter()
            .map(|(task_id, numbers)| {
                (
                    (*task_id).to_string(),
                    numbers
                        .iter()
                        .map(|number| tq_pr_link(&format!("pr-{number}"), *number))
                        .collect(),
                )
            })
            .collect();
        let task_metadata = SessionTaskMetadata {
            links,
            github_links,
            ..SessionTaskMetadata::default()
        };

        let initial = cache
            .pull_requests(std::slice::from_ref(&current_session), &task_metadata)
            .await;
        let fetch_was_started =
            tokio::time::timeout(Duration::from_secs(1), fetch_started.notified())
                .await
                .is_ok();
        let pull_requests = if fetch_was_started {
            wait_for_refresh(&mut receiver).await;
            cache
                .pull_requests(std::slice::from_ref(&current_session), &task_metadata)
                .await
        } else {
            initial
        };

        (
            pull_requests,
            requested_number_queries
                .lock()
                .expect("query recorder lock should not be poisoned")
                .clone(),
            fetch_was_started,
        )
    }

    fn expected_task_prs(
        session_id: &str,
        expected_pr_numbers: &[u64],
    ) -> HashMap<String, Vec<SessionPullRequestInfo>> {
        let expected_pull_requests = expected_pr_numbers
            .iter()
            .map(|number| SessionPullRequestInfo {
                owner: "example-owner".to_string(),
                repo: "example-repository".to_string(),
                progress: head_info(*number),
                from_cwd_branch: false,
            })
            .collect::<Vec<_>>();
        if expected_pull_requests.is_empty() {
            HashMap::new()
        } else {
            HashMap::from([(session_id.to_string(), expected_pull_requests)])
        }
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
