use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;
use std::time::Duration;

use super::{
    CacheOperations, CacheState, PullRequestKey, RefreshingCache, SessionEnrichmentCache,
    SessionTaskMetadata,
};
use crate::commands::agent::tq_session_tasks::order_tasks_by_priority;
use crate::commands::agent::watch_web::approvals;
use crate::commands::agent::watch_web::blockers::{
    SessionBlockerView, blocker_from_target, blockers_from_task_details,
};
use crate::infra::github::PrProgressInfo;
use futures_util::stream::{self, StreamExt};

use super::EnrichmentUpdates;

pub(super) const BLOCKER_FETCH_TIMEOUT: Duration = Duration::from_secs(12);
const BLOCKER_FETCH_CONCURRENCY: usize = 8;
pub(super) type BlockerMetadata = HashMap<String, Vec<SessionBlockerView>>;
pub(super) type BlockerFetchResult = super::CacheRefresh<BlockerMetadata, String>;
pub(super) type BlockerFetcher = Arc<
    dyn Fn(HashSet<String>, BlockerMetadata) -> super::FetchFuture<BlockerFetchResult>
        + Send
        + Sync,
>;

impl SessionEnrichmentCache {
    pub(super) async fn task_blockers_with_fresh_keys(
        &self,
        task_ids: HashSet<String>,
    ) -> (BlockerMetadata, HashSet<String>) {
        let fetcher = Arc::clone(&self.blocker_fetcher);
        let fetch_timeout = blocker_fetch_timeout(task_ids.len());
        self.blockers
            .get_or_refresh_with_partial_fresh_keys(
                "tq task blockers",
                task_ids,
                Some(fetch_timeout),
                move |previous, task_ids, _| fetcher(task_ids, previous),
                CacheOperations {
                    merge: merge_blocker_results,
                    prune: prune_blocker_results,
                    can_refresh: |_, _| true,
                    fetched_keys: Arc::new(|_, expired, _| expired.clone()),
                    on_discarded_result: Arc::new(|_, _| {}),
                },
            )
            .await
    }

    pub(in crate::commands::agent::watch_web) async fn seed_blockers_for_task(
        &self,
        task_id: &str,
        targets: &[String],
    ) {
        // Approval targets are not tq blockers, so refetching tq cannot confirm them.
        let targets = targets
            .iter()
            .filter(|target| approvals::parse(target).is_none())
            .collect::<Vec<_>>();
        if targets.is_empty() {
            return;
        }
        let mut state = self.blockers.state.lock().await;
        let cached = state.value.entry(task_id.to_string()).or_default();
        for target in targets {
            if !cached
                .iter()
                .any(|blocker| blocker.references.contains(target))
            {
                cached.push(blocker_from_target(target));
            }
        }
        invalidate_key(&mut state, &task_id.to_string());
        drop(state);
        self.blockers.updates.notify();
    }

    pub(in crate::commands::agent::watch_web) async fn invalidate_blocker_parents_for_reference(
        &self,
        reference: &str,
    ) {
        let mut state = self.blockers.state.lock().await;
        let task_ids = state
            .value
            .iter()
            .filter(|(_, blockers)| {
                blockers
                    .iter()
                    .any(|blocker| blocker.references.iter().any(|value| value == reference))
            })
            .map(|(task_id, _)| task_id.clone())
            .collect::<Vec<_>>();
        for task_id in task_ids {
            invalidate_key(&mut state, &task_id);
        }
        drop(state);
        self.blockers.updates.notify();
    }

    pub(in crate::commands::agent::watch_web) async fn invalidate_all_blockers(&self) {
        self.blockers.invalidate(false).await;
    }
}

pub(super) async fn fetch_task_blockers(
    task_ids: HashSet<String>,
    mut previous: BlockerMetadata,
) -> Result<BlockerFetchResult, String> {
    let Some(client) = super::detected_tq_client().await? else {
        return Err("tq CLI is unavailable".to_string());
    };
    let mut failed_task_ids = HashSet::new();
    let mut detail_results = stream::iter(task_ids.into_iter().map(|task_id| {
        let client = &client;
        async move { (task_id.clone(), client.task_details(&task_id).await) }
    }))
    .buffer_unordered(BLOCKER_FETCH_CONCURRENCY);
    while let Some((task_id, result)) = detail_results.next().await {
        match result {
            Ok(details) => {
                previous.insert(task_id, blockers_from_task_details(&details));
            }
            Err(error) => {
                tracing::warn!(%error, task_id, "Failed to fetch agent watch tq task blockers");
                failed_task_ids.insert(task_id);
            }
        }
    }
    Ok(super::CacheRefresh {
        value: previous,
        failed_keys: failed_task_ids,
        merge_failed_keys: HashSet::new(),
    })
}

fn blocker_fetch_timeout(task_count: usize) -> Duration {
    let waves = task_count.div_ceil(BLOCKER_FETCH_CONCURRENCY).max(1);
    BLOCKER_FETCH_TIMEOUT.saturating_mul(waves.min(u32::MAX as usize) as u32)
}

impl<T, K> RefreshingCache<T, K>
where
    T: Default,
    K: Clone + Eq + Hash,
{
    pub(super) fn new(
        updates: EnrichmentUpdates,
        fetch_timeout: Duration,
        cache_ttl: Option<Duration>,
        failed_retry_after: Option<Duration>,
    ) -> Self {
        Self {
            state: tokio::sync::Mutex::new(super::CacheState {
                value: T::default(),
                attempted_at: HashMap::new(),
                failed_at: HashMap::new(),
                last_requested: HashMap::new(),
                refresh_in_flight: false,
                refreshing_keys: HashSet::new(),
                cache_ttl,
                failed_retry_after,
                generation: 0,
                key_generations: HashMap::new(),
                invalidated_since_poll: HashSet::new(),
            }),
            updates,
            fetch_timeout,
        }
    }

    pub(super) async fn invalidate(&self, stop_ttl: bool) {
        self.invalidate_with(stop_ttl, || {}).await;
    }

    pub(super) async fn invalidate_with<F>(&self, stop_ttl: bool, update_context: F)
    where
        F: FnOnce(),
    {
        let mut state = self.state.lock().await;
        update_context();
        state.attempted_at.clear();
        state.failed_at.clear();
        state.generation = state.generation.wrapping_add(1);
        if stop_ttl {
            state.cache_ttl = None;
            state.failed_retry_after = None;
        }
    }

    pub(super) async fn invalidate_keys(&self, keys: &HashSet<K>) {
        self.invalidate_keys_with(keys, || {}).await;
    }

    pub(super) async fn invalidate_keys_with<F>(&self, keys: &HashSet<K>, update_context: F)
    where
        F: FnOnce(),
    {
        let mut state = self.state.lock().await;
        update_context();
        for key in keys {
            invalidate_key(&mut state, key);
        }
    }

    pub(super) async fn invalidate_keys_with_owned<F>(&self, keys: HashSet<K>, update_context: F)
    where
        F: FnOnce(HashSet<K>),
    {
        let mut state = self.state.lock().await;
        for key in &keys {
            invalidate_key(&mut state, key);
        }
        update_context(keys);
    }
}

pub(super) fn invalidate_key<T, K>(state: &mut CacheState<T, K>, key: &K)
where
    K: Clone + Eq + Hash,
{
    state.attempted_at.remove(key);
    state.failed_at.remove(key);
    state.invalidated_since_poll.insert(key.clone());
    if state.refreshing_keys.contains(key) {
        let generation = state.key_generations.entry(key.clone()).or_default();
        *generation = generation.wrapping_add(1);
    }
}

pub(super) fn merge_pull_request_results(
    cached: &mut HashMap<PullRequestKey, Option<PrProgressInfo>>,
    refreshed: HashMap<PullRequestKey, Option<PrProgressInfo>>,
    requested_keys: &HashSet<PullRequestKey>,
) {
    for key in requested_keys {
        if let Some(pull_request) = refreshed.get(key) {
            cached.insert(key.clone(), pull_request.clone());
        }
    }
}

pub(super) fn prune_pull_request_results(
    cached: &mut HashMap<PullRequestKey, Option<PrProgressInfo>>,
    stale_keys: &HashSet<PullRequestKey>,
) {
    cached.retain(|key, _| !stale_keys.contains(key));
}

pub(super) fn merge_blocker_results(
    cached: &mut BlockerMetadata,
    refreshed: BlockerMetadata,
    requested_task_ids: &HashSet<String>,
) {
    for task_id in requested_task_ids {
        if let Some(blockers) = refreshed.get(task_id) {
            cached.insert(task_id.clone(), blockers.clone());
        }
    }
}

pub(super) fn prune_blocker_results(
    cached: &mut BlockerMetadata,
    stale_task_ids: &HashSet<String>,
) {
    cached.retain(|task_id, _| !stale_task_ids.contains(task_id));
}

pub(super) fn merge_session_task_metadata(
    cached: &mut SessionTaskMetadata,
    mut refreshed: SessionTaskMetadata,
    requested_session_ids: &HashSet<String>,
) {
    let previous_task_ids = replace_session_links(cached, &mut refreshed, requested_session_ids);
    prune_unlinked_task_metadata(cached, &previous_task_ids);

    let linked_task_ids = cached
        .links
        .iter()
        .filter(|(session_id, _)| requested_session_ids.contains(*session_id))
        .flat_map(|(_, tasks)| tasks.iter().map(|task| task.task_id.clone()))
        .collect::<HashSet<_>>();
    let refreshed_task_ids = refreshed
        .refreshed_task_ids
        .as_ref()
        .unwrap_or(&linked_task_ids)
        .intersection(&linked_task_ids)
        .cloned()
        .collect::<HashSet<_>>();
    merge_refreshed_task_metadata(cached, &refreshed, &refreshed_task_ids);
    cached.refreshed_task_ids = None;
    order_tasks_by_priority(&mut cached.links, &cached.priority_order);
}

fn replace_session_links(
    cached: &mut SessionTaskMetadata,
    refreshed: &mut SessionTaskMetadata,
    requested_session_ids: &HashSet<String>,
) -> HashSet<String> {
    let previous_task_ids = cached
        .links
        .iter()
        .filter(|(session_id, _)| requested_session_ids.contains(*session_id))
        .flat_map(|(_, tasks)| tasks.iter().map(|task| task.task_id.clone()))
        .collect::<HashSet<_>>();

    for session_id in requested_session_ids {
        cached.links.remove(session_id);
        if let Some(tasks) = refreshed.links.remove(session_id) {
            cached.links.insert(session_id.clone(), tasks);
        }
    }

    previous_task_ids
}

fn prune_unlinked_task_metadata(
    cached: &mut SessionTaskMetadata,
    previous_task_ids: &HashSet<String>,
) {
    let remaining_task_ids = cached
        .links
        .values()
        .flatten()
        .map(|task| task.task_id.clone())
        .collect::<HashSet<_>>();
    for task_id in previous_task_ids.difference(&remaining_task_ids) {
        cached.priorities.remove(task_id);
        cached.updated_at.remove(task_id);
        cached.priority_order.remove(task_id);
        cached.task_projects.remove(task_id);
        cached.task_project_ids.remove(task_id);
        cached.github_links.remove(task_id);
    }
}

fn merge_refreshed_task_metadata(
    cached: &mut SessionTaskMetadata,
    refreshed: &SessionTaskMetadata,
    refreshed_task_ids: &HashSet<String>,
) {
    cached.project_names = refreshed.project_names.clone();

    let mut order_by_priority = cached
        .priorities
        .iter()
        .filter_map(|(task_id, priority)| Some((*priority, *cached.priority_order.get(task_id)?)))
        .collect::<HashMap<_, _>>();
    let mut next_priority_order = cached
        .priority_order
        .values()
        .copied()
        .max()
        .map_or(0, |order| order + 1);

    for task_id in refreshed_task_ids {
        if let Some(updated_at) = refreshed.updated_at.get(task_id) {
            cached.updated_at.insert(task_id.clone(), *updated_at);
        } else {
            cached.updated_at.remove(task_id);
        }
        cached.priority_order.remove(task_id);
        if let Some(priority) = refreshed.priorities.get(task_id) {
            cached.priorities.insert(task_id.clone(), *priority);
        } else {
            cached.priorities.remove(task_id);
        }
        if let Some(project) = refreshed.task_projects.get(task_id) {
            cached
                .task_projects
                .insert(task_id.clone(), project.clone());
        } else {
            cached.task_projects.remove(task_id);
        }
        if let Some(project_id) = refreshed.task_project_ids.get(task_id) {
            cached
                .task_project_ids
                .insert(task_id.clone(), project_id.clone());
        } else if refreshed
            .refreshed_task_ids
            .as_ref()
            .is_none_or(|task_ids| task_ids.contains(task_id))
        {
            cached.task_project_ids.remove(task_id);
        }
        if let Some(github_links) = refreshed.github_links.get(task_id) {
            cached
                .github_links
                .insert(task_id.clone(), github_links.clone());
        } else {
            cached.github_links.remove(task_id);
        }
    }

    for (task_id, project_id) in &cached.task_project_ids {
        if let Some(name) = cached.project_names.get(project_id) {
            cached.task_projects.insert(task_id.clone(), name.clone());
        } else {
            cached.task_projects.remove(task_id);
        }
    }

    let mut refreshed_order = refreshed
        .priority_order
        .iter()
        .filter(|(task_id, _)| refreshed_task_ids.contains(*task_id))
        .collect::<Vec<_>>();
    refreshed_order.sort_by_key(|(task_id, order)| (**order, (*task_id).clone()));
    for (task_id, _) in refreshed_order {
        let Some(priority) = refreshed.priorities.get(task_id) else {
            continue;
        };
        let order = *order_by_priority.entry(*priority).or_insert_with(|| {
            let order = next_priority_order;
            next_priority_order += 1;
            order
        });
        cached.priority_order.insert(task_id.clone(), order);
    }
}

pub(super) fn prune_session_task_metadata(
    cached: &mut SessionTaskMetadata,
    stale_session_ids: &HashSet<String>,
) {
    let stale_task_ids = cached
        .links
        .iter()
        .filter(|(session_id, _)| stale_session_ids.contains(*session_id))
        .flat_map(|(_, tasks)| tasks.iter().map(|task| task.task_id.clone()))
        .collect::<HashSet<_>>();
    cached
        .links
        .retain(|session_id, _| !stale_session_ids.contains(session_id));
    prune_unlinked_task_metadata(cached, &stale_task_ids);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::{Session, SessionStatus};
    use crate::commands::agent::watch_web::blockers::{SessionBlockerKind, SessionBlockerState};
    use crate::infra::github::{PrCiState, PrInfo, PrProgressInfo, PrState};
    use crate::infra::tq::TqGithubLink;
    use rstest::{fixture, rstest};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use tokio::sync::watch;

    use super::super::super::EnrichmentUpdates;
    use super::super::test_support::{
        branch_key, cache_with_fetchers, linked_task, metadata, session, session_with_branch_name,
        wait_for_refresh,
    };
    use super::super::{
        FETCH_TIMEOUT, PullRequestFetcher, SessionPullRequestInfo, SessionTaskMetadata,
        TaskMetadataFetcher,
    };

    #[rstest]
    #[case::one_wave(8, Duration::from_secs(12))]
    #[case::two_waves(9, Duration::from_secs(24))]
    fn blocker_fetch_deadline_covers_all_concurrency_waves(
        #[case] task_count: usize,
        #[case] expected: Duration,
    ) {
        assert_eq!(blocker_fetch_timeout(task_count), expected);
    }

    #[rstest]
    #[tokio::test]
    async fn blocker_change_invalidates_cached_parent_tasks_that_reference_it(
        updates_and_receiver: (EnrichmentUpdates, watch::Receiver<()>),
    ) {
        let (updates, _receiver) = updates_and_receiver;
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|session_ids, _, _| Box::pin(async move { Ok(metadata(session_ids)) }));
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let mut state = cache.blockers.state.lock().await;
        state.value.insert(
            "task-parent".to_owned(),
            vec![SessionBlockerView {
                kind: SessionBlockerKind::TqTask,
                title: "Sample prerequisite".to_owned(),
                url: None,
                state: SessionBlockerState::Waiting,
                condition: None,
                references: vec!["task-target".to_owned()],
            }],
        );
        state.value.insert("task-other".to_owned(), Vec::new());
        state
            .attempted_at
            .insert("task-parent".to_owned(), tokio::time::Instant::now());
        state
            .attempted_at
            .insert("task-other".to_owned(), tokio::time::Instant::now());
        drop(state);

        cache
            .invalidate_blocker_parents_for_reference("task-target")
            .await;

        let state = cache.blockers.state.lock().await;
        assert_eq!(
            (
                state.attempted_at.contains_key("task-parent"),
                state.attempted_at.contains_key("task-other"),
                state.value.get("task-parent"),
                state.value.get("task-other"),
            ),
            (
                false,
                true,
                Some(&vec![SessionBlockerView {
                    kind: SessionBlockerKind::TqTask,
                    title: "Sample prerequisite".to_owned(),
                    url: None,
                    state: SessionBlockerState::Waiting,
                    condition: None,
                    references: vec!["task-target".to_owned()],
                }]),
                Some(&Vec::new()),
            ),
        );
    }

    fn head_info(number: u64, title: impl Into<String>, url: impl Into<String>) -> PrProgressInfo {
        PrProgressInfo {
            pull_request: PrInfo {
                number,
                title: title.into(),
                state: PrState::Open,
                url: url.into(),
                merged_at: None,
            },
            ci_state: PrCiState::Successful,
            head_sha: Some("sample-head".to_string()),
            mergeable: None,
            closed_at: None,
            ready_to_merge_since: None,
        }
    }

    fn session_pull_request(session: &Session, progress: PrProgressInfo) -> SessionPullRequestInfo {
        let context = session
            .pr_context
            .as_ref()
            .expect("session has a pull request context");
        SessionPullRequestInfo {
            owner: context.owner.clone(),
            repo: context.repo.clone(),
            progress,
            from_cwd_branch: true,
        }
    }

    #[fixture]
    fn updates_and_receiver() -> (EnrichmentUpdates, watch::Receiver<()>) {
        let updates = EnrichmentUpdates::new();
        (updates.clone(), updates.subscribe())
    }

    fn metadata_with_task_details(session_ids: HashSet<String>) -> SessionTaskMetadata {
        let mut result = metadata(session_ids.clone());
        for session_id in session_ids {
            let task_id = format!("task-{session_id}");
            let priority = if session_id == "session-a" { 0 } else { 1 };
            result.priorities.insert(task_id.clone(), Some(priority));
            result
                .priority_order
                .insert(task_id.clone(), priority as usize);
            result
                .task_projects
                .insert(task_id, format!("project-{session_id}"));
        }
        result
    }

    #[test]
    fn refreshed_task_github_links_replace_cached_values() {
        let mut cached = SessionTaskMetadata::default();
        let mut link = TqGithubLink {
            id: "link-a".to_string(),
            kind: Some("pull_request".to_string()),
            owner: Some("example-owner".to_string()),
            repo: Some("example-repository".to_string()),
            number: Some(29),
            title: None,
            url: None,
            state: None,
        };
        let refreshed = SessionTaskMetadata {
            links: HashMap::from([("session-a".to_string(), vec![linked_task("task-a")])]),
            github_links: HashMap::from([("task-a".to_string(), vec![link.clone()])]),
            ..SessionTaskMetadata::default()
        };

        merge_session_task_metadata(&mut cached, refreshed, &HashSet::from(["session-a".into()]));
        let after_link_refresh = cached.github_links.clone();
        link.number = Some(31);
        let refreshed = SessionTaskMetadata {
            links: HashMap::from([("session-a".to_string(), vec![linked_task("task-a")])]),
            github_links: HashMap::from([("task-a".to_string(), vec![link])]),
            ..SessionTaskMetadata::default()
        };
        merge_session_task_metadata(&mut cached, refreshed, &HashSet::from(["session-a".into()]));

        assert_eq!(
            (after_link_refresh, cached.github_links),
            (
                HashMap::from([(
                    "task-a".to_string(),
                    vec![TqGithubLink {
                        id: "link-a".to_string(),
                        kind: Some("pull_request".to_string()),
                        owner: Some("example-owner".to_string()),
                        repo: Some("example-repository".to_string()),
                        number: Some(29),
                        title: None,
                        url: None,
                        state: None,
                    }]
                )]),
                HashMap::from([(
                    "task-a".to_string(),
                    vec![TqGithubLink {
                        id: "link-a".to_string(),
                        kind: Some("pull_request".to_string()),
                        owner: Some("example-owner".to_string()),
                        repo: Some("example-repository".to_string()),
                        number: Some(31),
                        title: None,
                        url: None,
                        state: None,
                    }]
                )]),
            ),
        );
    }

    #[test]
    fn refreshed_task_timestamps_replace_and_clear_cached_values() {
        let previous_task_a_at = chrono::DateTime::parse_from_rfc3339("2026-10-01T00:00:00Z")
            .expect("valid timestamp")
            .with_timezone(&chrono::Utc);
        let previous_task_b_at = chrono::DateTime::parse_from_rfc3339("2026-10-02T00:00:00Z")
            .expect("valid timestamp")
            .with_timezone(&chrono::Utc);
        let refreshed_task_a_at = chrono::DateTime::parse_from_rfc3339("2026-10-03T00:00:00Z")
            .expect("valid timestamp")
            .with_timezone(&chrono::Utc);
        let mut cached = SessionTaskMetadata {
            links: HashMap::from([(
                "session-a".to_string(),
                vec![linked_task("task-a"), linked_task("task-b")],
            )]),
            updated_at: HashMap::from([
                ("task-a".to_string(), previous_task_a_at),
                ("task-b".to_string(), previous_task_b_at),
            ]),
            ..SessionTaskMetadata::default()
        };
        let refreshed = SessionTaskMetadata {
            links: HashMap::from([(
                "session-a".to_string(),
                vec![linked_task("task-a"), linked_task("task-b")],
            )]),
            updated_at: HashMap::from([("task-a".to_string(), refreshed_task_a_at)]),
            ..SessionTaskMetadata::default()
        };

        merge_session_task_metadata(
            &mut cached,
            refreshed,
            &HashSet::from(["session-a".to_string()]),
        );

        assert_eq!(
            cached.updated_at,
            HashMap::from([("task-a".to_string(), refreshed_task_a_at)]),
        );
    }

    #[test]
    fn partial_task_refresh_keeps_details_for_unrequested_tasks() {
        let previous_task_a_at = chrono::DateTime::parse_from_rfc3339("2026-10-01T00:00:00Z")
            .expect("valid timestamp")
            .with_timezone(&chrono::Utc);
        let previous_task_b_at = chrono::DateTime::parse_from_rfc3339("2026-10-02T00:00:00Z")
            .expect("valid timestamp")
            .with_timezone(&chrono::Utc);
        let refreshed_task_a_at = chrono::DateTime::parse_from_rfc3339("2026-10-03T00:00:00Z")
            .expect("valid timestamp")
            .with_timezone(&chrono::Utc);
        let mut cached = SessionTaskMetadata {
            links: HashMap::from([(
                "session-a".to_string(),
                vec![linked_task("task-a"), linked_task("task-b")],
            )]),
            updated_at: HashMap::from([
                ("task-a".to_string(), previous_task_a_at),
                ("task-b".to_string(), previous_task_b_at),
            ]),
            priorities: HashMap::from([
                ("task-a".to_string(), Some(1)),
                ("task-b".to_string(), Some(2)),
            ]),
            ..SessionTaskMetadata::default()
        };
        let refreshed = SessionTaskMetadata {
            links: cached.links.clone(),
            updated_at: HashMap::from([("task-a".to_string(), refreshed_task_a_at)]),
            priorities: HashMap::from([("task-a".to_string(), Some(3))]),
            refreshed_task_ids: Some(HashSet::from(["task-a".to_string()])),
            ..SessionTaskMetadata::default()
        };

        merge_session_task_metadata(
            &mut cached,
            refreshed,
            &HashSet::from(["session-a".to_string()]),
        );

        assert_eq!(
            cached,
            SessionTaskMetadata {
                links: HashMap::from([(
                    "session-a".to_string(),
                    vec![linked_task("task-a"), linked_task("task-b")],
                )]),
                updated_at: HashMap::from([
                    ("task-a".to_string(), refreshed_task_a_at),
                    ("task-b".to_string(), previous_task_b_at),
                ]),
                priorities: HashMap::from([
                    ("task-a".to_string(), Some(3)),
                    ("task-b".to_string(), Some(2)),
                ]),
                ..SessionTaskMetadata::default()
            },
        );
    }

    #[rstest]
    #[tokio::test]
    async fn alternating_session_sets_keep_each_sessions_task_metadata(
        updates_and_receiver: (EnrichmentUpdates, watch::Receiver<()>),
    ) {
        let (updates, mut receiver) = updates_and_receiver;
        let task_fetcher: TaskMetadataFetcher = Arc::new(|session_ids, _, _| {
            Box::pin(async move { Ok(metadata_with_task_details(session_ids)) })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session_a = session("session-a", None);
        let session_b = session("session-b", None);

        let initial = cache.task_metadata(std::slice::from_ref(&session_a)).await;
        wait_for_refresh(&mut receiver).await;
        let cached_a = cache.task_metadata(std::slice::from_ref(&session_a)).await;
        let cached_while_b_refreshes = cache.task_metadata(std::slice::from_ref(&session_b)).await;
        wait_for_refresh(&mut receiver).await;
        let cached_a_after_b_refresh = cache.task_metadata(std::slice::from_ref(&session_a)).await;

        assert_eq!(
            (
                initial,
                cached_a,
                cached_while_b_refreshes,
                cached_a_after_b_refresh,
            ),
            (
                SessionTaskMetadata::default(),
                metadata_with_task_details(HashSet::from(["session-a".to_string()])),
                metadata_with_task_details(HashSet::from(["session-a".to_string()])),
                metadata_with_task_details(HashSet::from([
                    "session-a".to_string(),
                    "session-b".to_string(),
                ])),
            )
        );
    }

    #[rstest]
    #[tokio::test]
    async fn refreshed_cache_keeps_unset_priority_between_regular_and_deferred(
        updates_and_receiver: (EnrichmentUpdates, watch::Receiver<()>),
    ) {
        let (updates, mut receiver) = updates_and_receiver;
        let task_fetcher: TaskMetadataFetcher = Arc::new(|_, _, _| {
            Box::pin(async {
                Ok(SessionTaskMetadata {
                    links: HashMap::from([(
                        "session-a".to_string(),
                        vec![
                            linked_task("deferred"),
                            linked_task("unset"),
                            linked_task("regular"),
                        ],
                    )]),
                    updated_at: HashMap::new(),
                    priorities: HashMap::from([
                        ("regular".to_string(), Some(0)),
                        ("unset".to_string(), None),
                        ("deferred".to_string(), Some(-1)),
                    ]),
                    priority_order: HashMap::from([
                        ("regular".to_string(), 0),
                        ("unset".to_string(), 1),
                        ("deferred".to_string(), 2),
                    ]),
                    task_projects: HashMap::new(),
                    task_project_ids: HashMap::new(),
                    project_names: HashMap::new(),
                    github_links: HashMap::new(),
                    blockers: HashMap::new(),
                    refreshed_task_ids: None,
                    task_details_refresh_failed: false,
                })
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session = session("session-a", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;

        assert_eq!(
            cache.task_metadata(std::slice::from_ref(&session)).await,
            SessionTaskMetadata {
                links: HashMap::from([(
                    "session-a".to_string(),
                    vec![
                        linked_task("regular"),
                        linked_task("unset"),
                        linked_task("deferred"),
                    ],
                )]),
                updated_at: HashMap::new(),
                priorities: HashMap::from([
                    ("regular".to_string(), Some(0)),
                    ("unset".to_string(), None),
                    ("deferred".to_string(), Some(-1)),
                ]),
                priority_order: HashMap::from([
                    ("regular".to_string(), 0),
                    ("unset".to_string(), 1),
                    ("deferred".to_string(), 2),
                ]),
                task_projects: HashMap::new(),
                task_project_ids: HashMap::new(),
                project_names: HashMap::new(),
                github_links: HashMap::new(),
                blockers: HashMap::new(),
                refreshed_task_ids: None,
                task_details_refresh_failed: false,
            },
        );
    }

    #[rstest]
    #[tokio::test]
    async fn alternating_branch_sets_keep_each_cached_pull_request(
        updates_and_receiver: (EnrichmentUpdates, watch::Receiver<()>),
    ) {
        let (updates, mut receiver) = updates_and_receiver;
        let pull_request_fetcher: PullRequestFetcher = Arc::new(|sessions, _| {
            Box::pin(async move {
                Ok(sessions
                    .iter()
                    .filter_map(|session| {
                        let context = session.pr_context.as_ref()?;
                        Some((
                            PullRequestKey::Branch((
                                context.owner.clone(),
                                context.repo.clone(),
                                context.branch.clone(),
                            )),
                            Some(head_info(
                                if context.branch == "branch-a" { 17 } else { 23 },
                                format!("Change for {}", context.branch),
                                format!("https://example.test/{}", context.branch),
                            )),
                        ))
                    })
                    .collect())
            })
        });
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session_a = session_with_branch_name("session-a", "branch-a");
        let session_b = session_with_branch_name("session-b", "branch-b");
        let task_metadata = SessionTaskMetadata::default();

        let initial = cache
            .pull_requests(std::slice::from_ref(&session_a), &task_metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let cached_a = cache
            .pull_requests(std::slice::from_ref(&session_a), &task_metadata)
            .await;
        let cached_while_b_refreshes = cache
            .pull_requests(std::slice::from_ref(&session_b), &task_metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let cached_a_after_b_refresh = cache
            .pull_requests(std::slice::from_ref(&session_a), &task_metadata)
            .await;
        let cached_b_after_refresh = cache
            .pull_requests(std::slice::from_ref(&session_b), &task_metadata)
            .await;

        assert_eq!(
            (
                initial,
                cached_a,
                cached_while_b_refreshes,
                cached_a_after_b_refresh,
                cached_b_after_refresh,
            ),
            (
                HashMap::from([("session-a".to_string(), Vec::new())]),
                HashMap::from([(
                    "session-a".to_string(),
                    vec![session_pull_request(
                        &session_a,
                        head_info(17, "Change for branch-a", "https://example.test/branch-a"),
                    )],
                )]),
                HashMap::from([("session-b".to_string(), Vec::new())]),
                HashMap::from([(
                    "session-a".to_string(),
                    vec![session_pull_request(
                        &session_a,
                        head_info(17, "Change for branch-a", "https://example.test/branch-a"),
                    )],
                )]),
                HashMap::from([(
                    "session-b".to_string(),
                    vec![session_pull_request(
                        &session_b,
                        head_info(23, "Change for branch-b", "https://example.test/branch-b"),
                    )],
                )]),
            )
        );
    }

    #[rstest]
    #[case::merged(PrState::Merged)]
    #[case::closed(PrState::Closed)]
    #[tokio::test(start_paused = true)]
    async fn pull_requests_are_not_refreshed_after_ttl_expiry(
        #[case] state: PrState,
        updates_and_receiver: (EnrichmentUpdates, watch::Receiver<()>),
    ) {
        let (updates, mut receiver) = updates_and_receiver;
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let scopes = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded_scopes = Arc::clone(&scopes);
        let fetch_state = state.clone();
        let pull_request_fetcher: PullRequestFetcher = Arc::new(move |sessions, _| {
            let calls = Arc::clone(&fetch_calls);
            let recorded_scopes = Arc::clone(&recorded_scopes);
            let state = fetch_state.clone();
            Box::pin(async move {
                let call = calls.fetch_add(1, Ordering::SeqCst);
                recorded_scopes.lock().unwrap().push(
                    sessions
                        .iter()
                        .filter_map(|session| session.pr_context.as_ref())
                        .map(|context| context.branch.clone())
                        .collect::<HashSet<_>>(),
                );
                Ok(sessions
                    .iter()
                    .filter_map(|session| {
                        let context = session.pr_context.as_ref()?;
                        let mut progress =
                            head_info(17, "Terminal change", "https://example.test/terminal");
                        progress.pull_request.state = if context.branch == "branch-a" {
                            state.clone()
                        } else if call == 0 {
                            PrState::Open
                        } else {
                            PrState::Merged
                        };
                        Some((
                            PullRequestKey::Branch((
                                context.owner.clone(),
                                context.repo.clone(),
                                context.branch.clone(),
                            )),
                            Some(progress),
                        ))
                    })
                    .collect())
            })
        });
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session_a = session_with_branch_name("session-a", "branch-a");
        let session_b = session_with_branch_name("session-b", "branch-b");
        let task_metadata = SessionTaskMetadata::default();

        let _ = cache
            .pull_requests(&[session_a.clone(), session_b.clone()], &task_metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        tokio::time::advance(super::super::CACHE_TTL + Duration::from_secs(1)).await;
        let after_ttl = cache
            .pull_requests(&[session_a.clone(), session_b.clone()], &task_metadata)
            .await;
        let refreshed = cache
            .pull_requests(&[session_a.clone(), session_b.clone()], &task_metadata)
            .await;
        let mut expected_a_progress =
            head_info(17, "Terminal change", "https://example.test/terminal");
        expected_a_progress.pull_request.state = state;
        let expected_b_progress = head_info(17, "Terminal change", "https://example.test/terminal");
        let expected = HashMap::from([
            (
                "session-a".to_string(),
                vec![session_pull_request(&session_a, expected_a_progress)],
            ),
            (
                "session-b".to_string(),
                vec![session_pull_request(&session_b, expected_b_progress)],
            ),
        ]);

        assert_eq!(
            (
                after_ttl,
                refreshed,
                calls.load(Ordering::SeqCst),
                scopes.lock().unwrap().clone(),
            ),
            (
                expected.clone(),
                expected,
                1,
                vec![HashSet::from([
                    "branch-a".to_string(),
                    "branch-b".to_string()
                ])],
            )
        );
    }

    #[tokio::test]
    async fn pull_requests_refresh_when_session_branch_or_status_changes() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let scopes = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded_scopes = Arc::clone(&scopes);
        let pull_request_fetcher: PullRequestFetcher = Arc::new(move |sessions, _| {
            let call = fetch_calls.fetch_add(1, Ordering::SeqCst);
            let recorded_scopes = Arc::clone(&recorded_scopes);
            Box::pin(async move {
                recorded_scopes.lock().unwrap().push(
                    sessions
                        .iter()
                        .filter_map(|session| session.pr_context.as_ref())
                        .map(|context| context.branch.clone())
                        .collect::<HashSet<_>>(),
                );
                Ok(sessions
                    .iter()
                    .filter_map(|session| {
                        let context = session.pr_context.as_ref()?;
                        Some((
                            PullRequestKey::Branch((
                                context.owner.clone(),
                                context.repo.clone(),
                                context.branch.clone(),
                            )),
                            Some(head_info(
                                if context.branch == "branch-a" { 17 } else { 23 },
                                format!("Fetch {call} for {}", context.branch),
                                format!("https://example.test/{}", context.branch),
                            )),
                        ))
                    })
                    .collect())
            })
        });
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let mut session_a = session_with_branch_name("session-a", "branch-a");
        let session_b = session_with_branch_name("session-b", "branch-b");
        let task_metadata = SessionTaskMetadata::default();

        let _ = cache
            .pull_requests(&[session_a.clone(), session_b.clone()], &task_metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let initial = cache
            .pull_requests(&[session_a.clone(), session_b.clone()], &task_metadata)
            .await;

        if let Some(context) = session_a.pr_context.as_mut() {
            context.branch = "branch-b".to_string();
        }
        let cached_after_branch_change = cache
            .pull_requests(&[session_a.clone(), session_b.clone()], &task_metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let refreshed_after_branch_change = cache
            .pull_requests(&[session_a.clone(), session_b.clone()], &task_metadata)
            .await;

        session_a.updated_at += chrono::Duration::seconds(1);
        let cached_after_timestamp_change = cache
            .pull_requests(&[session_a.clone(), session_b.clone()], &task_metadata)
            .await;
        let unchanged_after_timestamp_change = cache
            .pull_requests(&[session_a.clone(), session_b.clone()], &task_metadata)
            .await;

        session_a.status = SessionStatus::Running;
        let cached_after_status_change = cache
            .pull_requests(&[session_a.clone(), session_b.clone()], &task_metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let refreshed_after_status_change = cache
            .pull_requests(&[session_a.clone(), session_b.clone()], &task_metadata)
            .await;

        let expected_initial = HashMap::from([
            (
                "session-a".to_string(),
                vec![session_pull_request(
                    &session_a,
                    head_info(17, "Fetch 0 for branch-a", "https://example.test/branch-a"),
                )],
            ),
            (
                "session-b".to_string(),
                vec![session_pull_request(
                    &session_b,
                    head_info(23, "Fetch 0 for branch-b", "https://example.test/branch-b"),
                )],
            ),
        ]);
        let expected_cached_after_branch_change = HashMap::from([
            (
                "session-a".to_string(),
                vec![session_pull_request(
                    &session_a,
                    head_info(23, "Fetch 0 for branch-b", "https://example.test/branch-b"),
                )],
            ),
            (
                "session-b".to_string(),
                vec![session_pull_request(
                    &session_b,
                    head_info(23, "Fetch 0 for branch-b", "https://example.test/branch-b"),
                )],
            ),
        ]);
        let expected_branch_refreshed = HashMap::from([
            (
                "session-a".to_string(),
                vec![session_pull_request(
                    &session_a,
                    head_info(23, "Fetch 1 for branch-b", "https://example.test/branch-b"),
                )],
            ),
            (
                "session-b".to_string(),
                vec![session_pull_request(
                    &session_b,
                    head_info(23, "Fetch 1 for branch-b", "https://example.test/branch-b"),
                )],
            ),
        ]);
        let expected_after_status_change = HashMap::from([
            (
                "session-a".to_string(),
                vec![session_pull_request(
                    &session_a,
                    head_info(23, "Fetch 2 for branch-b", "https://example.test/branch-b"),
                )],
            ),
            (
                "session-b".to_string(),
                vec![session_pull_request(
                    &session_b,
                    head_info(23, "Fetch 2 for branch-b", "https://example.test/branch-b"),
                )],
            ),
        ]);

        assert_eq!(
            (
                initial,
                cached_after_branch_change,
                refreshed_after_branch_change,
                cached_after_timestamp_change,
                unchanged_after_timestamp_change,
                cached_after_status_change,
                refreshed_after_status_change,
                calls.load(Ordering::SeqCst),
                scopes.lock().unwrap().clone(),
            ),
            (
                expected_initial,
                expected_cached_after_branch_change,
                expected_branch_refreshed.clone(),
                expected_branch_refreshed.clone(),
                expected_branch_refreshed.clone(),
                expected_branch_refreshed,
                expected_after_status_change,
                3,
                vec![
                    HashSet::from(["branch-a".to_string(), "branch-b".to_string()]),
                    HashSet::from(["branch-b".to_string()]),
                    HashSet::from(["branch-b".to_string()]),
                ],
            )
        );
    }

    #[tokio::test]
    async fn newly_observed_session_refreshes_a_cached_branch_pr_after_snapshot_pruning() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let scopes = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded_scopes = Arc::clone(&scopes);
        let pull_request_fetcher: PullRequestFetcher = Arc::new(move |sessions, _| {
            let call = fetch_calls.fetch_add(1, Ordering::SeqCst);
            let recorded_scopes = Arc::clone(&recorded_scopes);
            Box::pin(async move {
                recorded_scopes.lock().unwrap().push(
                    sessions
                        .iter()
                        .filter_map(|session| session.pr_context.as_ref())
                        .map(|context| context.branch.clone())
                        .collect::<HashSet<_>>(),
                );
                Ok(sessions
                    .iter()
                    .filter_map(|session| {
                        let context = session.pr_context.as_ref()?;
                        Some((
                            PullRequestKey::Branch((
                                context.owner.clone(),
                                context.repo.clone(),
                                context.branch.clone(),
                            )),
                            Some(head_info(
                                23,
                                format!("Fetch {call}"),
                                "https://example.test/branch-b",
                            )),
                        ))
                    })
                    .collect())
            })
        });
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let session_a = session_with_branch_name("session-a", "branch-a");
        let session_b = session_with_branch_name("session-b", "branch-b");
        let task_metadata = SessionTaskMetadata::default();

        let _ = cache
            .pull_requests(&[session_a.clone(), session_b.clone()], &task_metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let _ = cache
            .pull_requests(&[session_a.clone(), session_b.clone()], &task_metadata)
            .await;
        cache
            .retain_session_pr_snapshots(std::slice::from_ref(&session_a))
            .await;
        let cached_after_snapshot_pruning = cache
            .pull_requests(std::slice::from_ref(&session_b), &task_metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let refreshed_after_snapshot_pruning = cache
            .pull_requests(std::slice::from_ref(&session_b), &task_metadata)
            .await;
        let expected_cached = HashMap::from([(
            "session-b".to_string(),
            vec![session_pull_request(
                &session_b,
                head_info(23, "Fetch 0", "https://example.test/branch-b"),
            )],
        )]);
        let expected_refreshed = HashMap::from([(
            "session-b".to_string(),
            vec![session_pull_request(
                &session_b,
                head_info(23, "Fetch 1", "https://example.test/branch-b"),
            )],
        )]);

        assert_eq!(
            (
                cached_after_snapshot_pruning,
                refreshed_after_snapshot_pruning,
                calls.load(Ordering::SeqCst),
                scopes.lock().unwrap().clone(),
            ),
            (
                expected_cached,
                expected_refreshed,
                2,
                vec![
                    HashSet::from(["branch-a".to_string(), "branch-b".to_string()]),
                    HashSet::from(["branch-b".to_string()]),
                ],
            )
        );
    }

    #[test]
    fn prunes_stale_session_links_and_unreferenced_task_metadata() {
        let mut cached = metadata(HashSet::from([
            "session-a".to_string(),
            "session-b".to_string(),
        ]));
        cached.priorities = HashMap::from([
            ("task-session-a".to_string(), Some(0)),
            ("task-session-b".to_string(), Some(1)),
        ]);
        cached.priority_order = HashMap::from([
            ("task-session-a".to_string(), 0),
            ("task-session-b".to_string(), 1),
        ]);
        cached.task_projects = HashMap::from([
            ("task-session-a".to_string(), "project-a".to_string()),
            ("task-session-b".to_string(), "project-b".to_string()),
        ]);
        cached
            .links
            .get_mut("session-a")
            .unwrap()
            .push(linked_task("task-stale"));
        cached.github_links = HashMap::from([
            ("task-session-a".to_string(), Vec::new()),
            ("task-session-b".to_string(), Vec::new()),
            ("task-stale".to_string(), Vec::new()),
        ]);
        cached.priorities.insert("task-stale".to_string(), Some(2));
        cached.priority_order.insert("task-stale".to_string(), 2);
        cached
            .task_projects
            .insert("task-stale".to_string(), "project-stale".to_string());
        cached
            .links
            .get_mut("session-b")
            .unwrap()
            .push(linked_task("task-session-a"));

        prune_session_task_metadata(&mut cached, &HashSet::from(["session-a".to_string()]));

        assert_eq!(
            cached,
            SessionTaskMetadata {
                links: HashMap::from([(
                    "session-b".to_string(),
                    vec![linked_task("task-session-b"), linked_task("task-session-a"),],
                )]),
                updated_at: HashMap::new(),
                priorities: HashMap::from([
                    ("task-session-a".to_string(), Some(0)),
                    ("task-session-b".to_string(), Some(1)),
                ]),
                priority_order: HashMap::from([
                    ("task-session-a".to_string(), 0),
                    ("task-session-b".to_string(), 1),
                ]),
                task_projects: HashMap::from([
                    ("task-session-a".to_string(), "project-a".to_string()),
                    ("task-session-b".to_string(), "project-b".to_string()),
                ]),
                task_project_ids: HashMap::new(),
                project_names: HashMap::new(),
                github_links: HashMap::from([
                    ("task-session-a".to_string(), Vec::new()),
                    ("task-session-b".to_string(), Vec::new()),
                ]),
                blockers: HashMap::new(),
                refreshed_task_ids: None,
                task_details_refresh_failed: false,
            }
        );
    }

    #[test]
    fn prunes_stale_pull_request_branch_results() {
        let branch_a = branch_key("branch-a");
        let branch_b = branch_key("branch-b");
        let mut cached = HashMap::from([
            (branch_a.clone(), None),
            (
                branch_b.clone(),
                Some(head_info(
                    23,
                    "Change for branch-b",
                    "https://example.test/branch-b",
                )),
            ),
        ]);

        prune_pull_request_results(&mut cached, &HashSet::from([branch_a.clone()]));

        assert_eq!(
            cached,
            HashMap::from([(
                branch_b,
                Some(head_info(
                    23,
                    "Change for branch-b",
                    "https://example.test/branch-b"
                ))
            )])
        );
    }
}
