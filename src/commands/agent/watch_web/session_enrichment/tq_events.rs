use std::collections::HashSet;

use crate::infra::tq::{TqChangeEvent, TqChangeResource, TqEvent};

use super::task_metadata_fetch::{TqRefreshPlan, task_ids_from_tq_event};
use super::task_pull_requests::task_pull_request_keys;
use super::{CacheState, SessionEnrichmentCache, SessionTaskMetadata};

impl SessionEnrichmentCache {
    pub(in crate::commands::agent::watch_web) async fn apply_tq_event(&self, event: &TqEvent) {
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
                    resource:
                        TqChangeResource::Task
                        | TqChangeResource::Github
                        | TqChangeResource::AgentSession,
                    ..
                },
            ) => {
                if reports_unchanged_links(&*self.tq.state.lock().await, event) {
                    return;
                }
                let event_task_ids = task_ids_from_tq_event(event);
                let blocker_task_ids = if event.resource == TqChangeResource::AgentSession {
                    HashSet::new()
                } else {
                    let state = self.blockers.state.lock().await;
                    event_task_ids
                        .iter()
                        .filter(|task_id| state.last_requested.contains_key(*task_id))
                        .cloned()
                        .collect::<HashSet<_>>()
                };
                let event_session_ids = event.provider_session_ids.as_ref().map(|session_ids| {
                    session_ids
                        .iter()
                        .map(|session_id| session_id.session_id.clone())
                        .collect::<HashSet<_>>()
                });
                let (
                    linked_task_ids,
                    linked_session_ids,
                    requested_session_ids,
                    unreliable_session_ids,
                    cached_session_task_ids,
                    linked_pull_request_keys,
                ) = {
                    let state = self.tq.state.lock().await;
                    let (linked_task_ids, linked_session_ids) =
                        cached_task_scope(&state.value, &event_task_ids);
                    let linked_pull_request_keys = if event.resource == TqChangeResource::Task {
                        task_pull_request_keys(&event_task_ids, &state.value)
                    } else {
                        HashSet::new()
                    };
                    let requested_session_ids =
                        state.last_requested.keys().cloned().collect::<HashSet<_>>();
                    let unreliable_session_ids = requested_session_ids
                        .iter()
                        .filter(|session_id| !has_reliable_links(&state, session_id))
                        .cloned()
                        .collect::<HashSet<_>>();
                    let cached_session_task_ids = event_session_ids
                        .as_ref()
                        .map(|session_ids| cached_task_ids_for_sessions(&state.value, session_ids))
                        .unwrap_or_default();
                    (
                        linked_task_ids,
                        linked_session_ids,
                        requested_session_ids,
                        unreliable_session_ids,
                        cached_session_task_ids,
                        linked_pull_request_keys,
                    )
                };
                let mut should_notify = false;
                let refresh_all_requested_sessions = event.provider_session_ids.is_none()
                    && event_task_ids.is_empty()
                    && matches!(
                        event.resource,
                        TqChangeResource::Task | TqChangeResource::Github
                    );
                let session_ids = if let Some(event_session_ids) = event_session_ids {
                    let mut session_ids = linked_session_ids;
                    session_ids.extend(
                        event_session_ids
                            .intersection(&requested_session_ids)
                            .cloned(),
                    );
                    session_ids
                } else if refresh_all_requested_sessions {
                    requested_session_ids
                } else {
                    let mut session_ids = linked_session_ids;
                    // Link changes name their sessions, so an unlinked task cannot change trusted
                    // links. Untrusted ones are retried here because tq events disable the TTL.
                    if !event_task_ids.is_subset(&linked_task_ids) {
                        session_ids.extend(unreliable_session_ids);
                    }
                    session_ids
                };
                if !session_ids.is_empty() {
                    let mut plan = TqRefreshPlan::default();
                    plan.include_event(event);
                    if event.provider_session_ids.is_some() {
                        plan.task_ids.extend(cached_session_task_ids);
                    }
                    self.tq
                        .invalidate_keys_with_owned(session_ids, |session_ids| {
                            plan.session_ids = session_ids;
                            self.pending_tq_refresh
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .get_or_insert_with(TqRefreshPlan::default)
                                .include_plan(plan);
                        })
                        .await;
                    should_notify = true;
                }
                if !blocker_task_ids.is_empty() {
                    self.blockers.invalidate_keys(&blocker_task_ids).await;
                    should_notify = true;
                }
                if event.resource == TqChangeResource::Github {
                    self.pull_requests.invalidate(false).await;
                    should_notify = true;
                }
                if !linked_pull_request_keys.is_empty() {
                    self.invalidate_pull_request_keys(linked_pull_request_keys)
                        .await;
                    should_notify = true;
                }
                if should_notify {
                    self.tq.updates.notify();
                }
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
                    resource: TqChangeResource::Project,
                    ..
                },
            ) => {
                let state = self.tq.state.lock().await;
                let session_ids = sessions_linked_to_project(&state.value, event.id.as_deref());
                drop(state);
                if session_ids.is_empty() {
                    return;
                }
                let mut plan = TqRefreshPlan::default();
                plan.include_event(event);
                plan.session_ids = session_ids.clone();
                self.tq
                    .invalidate_keys_with(&session_ids, || {
                        self.pending_tq_refresh
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .get_or_insert_with(TqRefreshPlan::default)
                            .include_plan(plan);
                    })
                    .await;
                self.tq.updates.notify();
            }
            TqEvent::Change(_) => {}
        }
    }
}

fn has_reliable_links(state: &CacheState<SessionTaskMetadata, String>, session_id: &str) -> bool {
    state.value.links.contains_key(session_id)
        && state.attempted_at.contains_key(session_id)
        && !state.failed_at.contains_key(session_id)
        && !state.refreshing_keys.contains(session_id)
}

/// Agent hooks report a session on every run, mostly with the links it already has.
fn reports_unchanged_links(
    state: &CacheState<SessionTaskMetadata, String>,
    event: &TqChangeEvent,
) -> bool {
    // An `id` marks an edit or removal, where `task_ids` can be the links from before it.
    if event.resource != TqChangeResource::AgentSession || event.id.is_some() {
        return false;
    }
    let (Some([session]), Some(task_ids)) =
        (event.provider_session_ids.as_deref(), &event.task_ids)
    else {
        return false;
    };
    // With the TTL disabled, a failed lookup is retried only along with another refetch,
    // so no report can be skipped while any session has one.
    state.failed_at.is_empty()
        && has_reliable_links(state, &session.session_id)
        && state
            .value
            .links
            .get(&session.session_id)
            .is_some_and(|tasks| {
                tasks
                    .iter()
                    .map(|task| &task.task_id)
                    .collect::<HashSet<_>>()
                    == task_ids.iter().collect()
            })
}

fn cached_task_scope(
    metadata: &SessionTaskMetadata,
    task_ids: &HashSet<String>,
) -> (HashSet<String>, HashSet<String>) {
    let mut linked_task_ids = HashSet::new();
    let mut session_ids = HashSet::new();
    for (session_id, tasks) in &metadata.links {
        let mut session_is_linked = false;
        for task in tasks {
            if task_ids.contains(&task.task_id) {
                linked_task_ids.insert(task.task_id.clone());
                session_is_linked = true;
            }
        }
        if session_is_linked {
            session_ids.insert(session_id.clone());
        }
    }
    (linked_task_ids, session_ids)
}

fn cached_task_ids_for_sessions(
    metadata: &SessionTaskMetadata,
    session_ids: &HashSet<String>,
) -> HashSet<String> {
    session_ids
        .iter()
        .filter_map(|session_id| metadata.links.get(session_id))
        .flatten()
        .map(|task| task.task_id.clone())
        .collect()
}

fn sessions_linked_to_project(
    metadata: &SessionTaskMetadata,
    project_id: Option<&str>,
) -> HashSet<String> {
    let task_ids = metadata
        .task_project_ids
        .iter()
        .filter(|(_, cached_project_id)| {
            project_id.is_none_or(|project_id| cached_project_id.as_str() == project_id)
        })
        .map(|(task_id, _)| task_id.clone())
        .collect::<HashSet<_>>();
    metadata
        .links
        .iter()
        .filter(|(_, tasks)| tasks.iter().any(|task| task_ids.contains(&task.task_id)))
        .map(|(session_id, _)| session_id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{
        CacheFactory, EventRefreshHarness, PullRequestFetcherHarness, blocker, cache_factory,
        event_refresh_harness, event_refresh_harness_with_unlinked_task, linked_task, metadata,
        prime_event_refresh_harness, prime_event_refresh_harness_sessions,
        pull_request_fetcher_harness, session, session_pull_request_info, session_with_branch,
        wait_for_refresh,
    };
    use super::super::{
        BlockerFetcher, CACHE_TTL, CacheRefresh, EnrichmentUpdates, FETCH_TIMEOUT,
        PullRequestFetcher, SessionEnrichmentCache, SessionTaskMetadata, TaskMetadataFetcher,
        TqRefreshPlan,
    };
    use crate::commands::agent::types::Session;
    use crate::commands::agent::watch_web::blockers::{SessionBlockerState, blocker_from_target};
    use crate::infra::github::PrState;
    use crate::infra::tq::{
        TqChangeEvent, TqChangeResource, TqEvent, TqGithubLink, TqProviderSessionId,
        TqSessionProvider,
    };
    use rstest::{fixture, rstest};
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::sync::Notify;

    fn tq_change(resource: TqChangeResource) -> TqEvent {
        TqEvent::Change(TqChangeEvent {
            resource,
            id: Some("task-sample".to_string()),
            origin: None,
            task_ids: Some(vec!["task-sample".to_string()]),
            provider_session_ids: None,
        })
    }

    type BlockerCacheFactory = fn(BlockerFetcher) -> super::super::test_support::CacheHarness;

    #[fixture]
    fn blocker_cache_factory() -> BlockerCacheFactory {
        build_blocker_cache
    }

    fn build_blocker_cache(
        blocker_fetcher: BlockerFetcher,
    ) -> super::super::test_support::CacheHarness {
        let updates = EnrichmentUpdates::new();
        let receiver = updates.subscribe();
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = SessionEnrichmentCache::with_blocker_fetcher(
            updates,
            FETCH_TIMEOUT,
            task_fetcher,
            blocker_fetcher,
            pull_request_fetcher,
        );
        super::super::test_support::CacheHarness { cache, receiver }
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

    fn event_refresh_output<T>(
        harness: &EventRefreshHarness,
        result: T,
    ) -> (Vec<TqRefreshPlan>, Vec<HashSet<String>>, T) {
        (
            harness
                .plans
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
            harness
                .session_sets
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
            result,
        )
    }

    struct CountingTaskCache {
        cache: SessionEnrichmentCache,
        calls: Arc<AtomicUsize>,
        receiver: tokio::sync::watch::Receiver<()>,
    }

    #[fixture]
    fn counting_task_cache(cache_factory: CacheFactory) -> CountingTaskCache {
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |_session_ids, _, _| {
            let calls = Arc::clone(&fetch_calls);
            Box::pin(async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(SessionTaskMetadata::default())
            })
        });
        let super::super::test_support::CacheHarness { cache, receiver } =
            cache_factory(task_fetcher, None);
        CountingTaskCache {
            cache,
            calls,
            receiver,
        }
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
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = blocker_cache_factory(blocker_fetcher);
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
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = blocker_cache_factory(blocker_fetcher);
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
                provider_session_ids: None,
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
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = blocker_cache_factory(blocker_fetcher);
        let task_ids = HashSet::from(["task-a".to_string(), "task-b".to_string()]);

        let _ = cache.task_blockers_with_fresh_keys(task_ids.clone()).await;
        started.notified().await;
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-a".to_string()),
                origin: None,
                task_ids: None,
                provider_session_ids: None,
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
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = blocker_cache_factory(blocker_fetcher);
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
                provider_session_ids: None,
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

    #[rstest]
    #[tokio::test]
    async fn seeding_a_blocker_during_fetch_keeps_the_posted_target(
        blocker_cache_factory: BlockerCacheFactory,
    ) {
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
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = blocker_cache_factory(blocker_fetcher);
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
                provider_session_ids: None,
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
    #[case::connected(TqEvent::Connected, true)]
    #[case::task(tq_change(TqChangeResource::Task), true)]
    #[case::task_without_ids(TqEvent::Change(TqChangeEvent {
        resource: TqChangeResource::Task,
        id: None,
        origin: None,
        task_ids: None,
        provider_session_ids: None,
    }), true)]
    #[case::project(tq_change(TqChangeResource::Project), false)]
    #[case::agent_session_route_id_is_not_a_session_id(TqEvent::Change(TqChangeEvent {
        resource: TqChangeResource::AgentSession,
        id: Some("provider-placeholder".to_string()),
        origin: None,
        task_ids: None,
        provider_session_ids: None,
    }), false)]
    #[case::agent_session_without_id(TqEvent::Change(TqChangeEvent {
        resource: TqChangeResource::AgentSession,
        id: None,
        origin: None,
        task_ids: None,
        provider_session_ids: None,
    }), false)]
    #[case::github(tq_change(TqChangeResource::Github), true)]
    #[case::github_without_ids(TqEvent::Change(TqChangeEvent {
        resource: TqChangeResource::Github,
        id: None,
        origin: None,
        task_ids: None,
        provider_session_ids: None,
    }), true)]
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
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        if should_invalidate {
            let _ = receiver.changed().await;
            wait_for_refresh(&mut receiver).await;
        }

        assert_eq!(
            calls.load(Ordering::SeqCst),
            if should_invalidate { 2 } else { 1 },
        );
    }

    #[rstest]
    #[tokio::test]
    async fn task_event_without_ids_does_not_notify_when_no_sessions_are_requested(
        counting_task_cache: CountingTaskCache,
    ) {
        let CountingTaskCache {
            cache,
            calls,
            receiver,
        } = counting_task_cache;

        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: None,
                origin: None,
                task_ids: None,
                provider_session_ids: None,
            }))
            .await;

        assert_eq!(
            (
                calls.load(Ordering::SeqCst),
                receiver.has_changed().is_ok_and(|changed| changed),
            ),
            (0, false),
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

    #[rstest]
    #[tokio::test(start_paused = true)]
    async fn failed_refresh_waits_for_a_tq_event_when_ttl_is_disabled(cache_factory: CacheFactory) {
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
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = cache_factory(task_fetcher, None);
        let session = session("session-a", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        cache.apply_tq_event(&TqEvent::Connected).await;
        let _ = receiver.changed().await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        tokio::time::advance(CACHE_TTL * 2).await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        let calls_after_delay = calls.load(Ordering::SeqCst);
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-session-a".to_string()),
                origin: None,
                task_ids: None,
                provider_session_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        let actual = cache.task_metadata(std::slice::from_ref(&session)).await;

        assert_eq!(
            (
                calls.load(Ordering::SeqCst),
                calls_after_delay,
                actual,
                cache.tq.state.lock().await.cache_ttl,
            ),
            (
                3,
                2,
                metadata(HashSet::from(["session-a".to_string()])),
                None
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn agent_session_event_refreshes_links_and_only_event_task_details(
        mut event_refresh_harness: EventRefreshHarness,
    ) {
        let session = prime_event_refresh_harness(&mut event_refresh_harness).await;
        let plan = TqRefreshPlan {
            refresh_session_links: true,
            session_ids: HashSet::from(["session-a".to_string()]),
            task_ids: HashSet::from(["task-session-a".to_string()]),
            ..TqRefreshPlan::default()
        };
        let actual = apply_event_and_refresh(
            &mut event_refresh_harness,
            &session,
            TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::AgentSession,
                id: None,
                origin: None,
                task_ids: Some(vec!["task-session-a".to_string()]),
                provider_session_ids: None,
            }),
        )
        .await;

        assert_eq!(
            event_refresh_output(&event_refresh_harness, actual),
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
            session_ids: HashSet::from(["session-a".to_string()]),
            task_ids: HashSet::from(["task-b".to_string(), "task-session-a".to_string()]),
            ..TqRefreshPlan::default()
        };
        let actual = apply_event_and_refresh(
            &mut event_refresh_harness,
            &session,
            TqEvent::Change(TqChangeEvent {
                resource,
                id: Some("task-session-a".to_string()),
                origin: None,
                task_ids: Some(vec!["task-b".to_string()]),
                provider_session_ids: None,
            }),
        )
        .await;

        assert_eq!(
            event_refresh_output(&event_refresh_harness, actual),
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
            session_ids: HashSet::from(["session-a".to_string()]),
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
                provider_session_ids: None,
            }),
        )
        .await;

        assert_eq!(
            event_refresh_output(&event_refresh_harness, actual),
            (
                vec![plan],
                vec![HashSet::new()],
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
    async fn event_refresh_is_scoped_to_related_sessions_across_request_sets(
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

        let event_id = match resource {
            TqChangeResource::AgentSession => Some("provider-placeholder"),
            TqChangeResource::Task | TqChangeResource::Github => Some("task-session-a"),
            TqChangeResource::Project => Some("project-a"),
            _ => Some("unused"),
        };
        let event_task_id = match resource {
            TqChangeResource::AgentSession => "task-session-a",
            TqChangeResource::Task | TqChangeResource::Github => "task-session-a",
            TqChangeResource::Project => "unused",
            _ => "unused",
        };
        let event_task_ids = refresh_task_details.then(|| vec![event_task_id.to_string()]);
        event_refresh_harness
            .cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource,
                id: event_id.map(str::to_string),
                origin: None,
                task_ids: event_task_ids,
                provider_session_ids: None,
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
            HashSet::from([event_task_id.to_string()])
        } else {
            HashSet::new()
        };
        let expected_event_session_ids = if refresh_session_links || refresh_projects {
            HashSet::from(["session-a".to_string()])
        } else {
            HashSet::new()
        };

        assert_eq!(
            event_refresh_output(&event_refresh_harness, actual),
            (
                vec![TqRefreshPlan {
                    refresh_session_links,
                    refresh_projects,
                    session_ids: expected_event_session_ids.clone(),
                    task_ids: expected_task_ids,
                    ..TqRefreshPlan::default()
                }],
                vec![if refresh_session_links {
                    expected_event_session_ids
                } else {
                    HashSet::new()
                }],
                expected,
            ),
        );
    }

    #[derive(Debug, Clone, Copy)]
    enum CachedLinks {
        Reliable,
        Empty,
        Missing,
        Failed,
        Invalidated,
        InFlight,
    }

    /// Returns the sessions that `event` marks for a refetch when `session-a` and `session-b`
    /// are cached, with `session_id` in the `cached` state.
    async fn refetched_sessions(
        cache_factory: CacheFactory,
        session_id: &str,
        cached: CachedLinks,
        event: TqChangeEvent,
    ) -> Option<HashSet<String>> {
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let cache = cache_factory(task_fetcher, None).cache;
        {
            let now = tokio::time::Instant::now();
            let session_ids = session_set(&["session-a", "session-b"]);
            let mut state = cache.tq.state.lock().await;
            state.value = metadata(session_ids.clone());
            for id in session_ids {
                state.last_requested.insert(id.clone(), now);
                state.attempted_at.insert(id, now);
            }
            let session_id = session_id.to_string();
            match cached {
                CachedLinks::Reliable => {}
                CachedLinks::Empty => {
                    state.value.links.insert(session_id, Vec::new());
                }
                CachedLinks::Missing => {
                    state.value.links.remove(&session_id);
                }
                CachedLinks::Failed => {
                    state.failed_at.insert(session_id, now);
                }
                CachedLinks::Invalidated => {
                    state.attempted_at.remove(&session_id);
                }
                CachedLinks::InFlight => {
                    state.refreshing_keys.insert(session_id);
                }
            }
        }

        cache.apply_tq_event(&TqEvent::Change(event)).await;

        cache
            .pending_tq_refresh
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|plan| plan.session_ids.clone())
    }

    fn session_set(session_ids: &[&str]) -> HashSet<String> {
        session_ids.iter().map(|id| (*id).to_string()).collect()
    }

    #[rstest]
    #[case::same_links(CachedLinks::Reliable, None, &["session-a"], Some(&["task-session-a"][..]), None)]
    #[case::no_links(CachedLinks::Empty, None, &["session-a"], Some(&[][..]), None)]
    #[case::link_added(CachedLinks::Reliable, None, &["session-a"], Some(&["task-session-a", "task-new"][..]), Some(&["session-a"][..]))]
    #[case::link_removed(CachedLinks::Reliable, None, &["session-a"], Some(&[][..]), Some(&["session-a"][..]))]
    #[case::route_id(CachedLinks::Reliable, Some("record-a"), &["session-a"], Some(&["task-session-a"][..]), Some(&["session-a"][..]))]
    #[case::two_sessions(CachedLinks::Reliable, None, &["session-a", "session-b"], Some(&["task-session-a"][..]), Some(&["session-a", "session-b"][..]))]
    #[case::no_task_ids(CachedLinks::Reliable, None, &["session-a"], None, Some(&["session-a"][..]))]
    #[case::links_not_cached(CachedLinks::Missing, None, &["session-a"], Some(&[][..]), Some(&["session-a"][..]))]
    #[case::fetch_failed(CachedLinks::Failed, None, &["session-a"], Some(&["task-session-a"][..]), Some(&["session-a"][..]))]
    #[case::invalidated(CachedLinks::Invalidated, None, &["session-a"], Some(&["task-session-a"][..]), Some(&["session-a"][..]))]
    #[case::in_flight(CachedLinks::InFlight, None, &["session-a"], Some(&["task-session-a"][..]), Some(&["session-a"][..]))]
    #[tokio::test]
    async fn agent_session_report_refetches_unless_it_restates_reliable_links(
        #[case] cached: CachedLinks,
        #[case] id: Option<&str>,
        #[case] reported_session_ids: &[&str],
        #[case] task_ids: Option<&[&str]>,
        #[case] expected: Option<&[&str]>,
        cache_factory: CacheFactory,
    ) {
        let event = TqChangeEvent {
            resource: TqChangeResource::AgentSession,
            id: id.map(str::to_string),
            origin: None,
            task_ids: task_ids.map(|ids| ids.iter().map(|id| (*id).to_string()).collect()),
            provider_session_ids: Some(
                reported_session_ids
                    .iter()
                    .map(|session_id| TqProviderSessionId {
                        provider: TqSessionProvider::ClaudeCode,
                        session_id: (*session_id).to_string(),
                    })
                    .collect(),
            ),
        };

        assert_eq!(
            refetched_sessions(cache_factory, "session-a", cached, event).await,
            expected.map(session_set),
        );
    }

    #[rstest]
    #[case::task(TqChangeResource::Task)]
    #[case::github(TqChangeResource::Github)]
    #[tokio::test]
    async fn only_agent_session_reports_are_skipped_for_restating_reliable_links(
        #[case] resource: TqChangeResource,
        cache_factory: CacheFactory,
    ) {
        let event = TqChangeEvent {
            resource,
            id: None,
            origin: None,
            task_ids: Some(vec!["task-session-a".to_string()]),
            provider_session_ids: Some(vec![TqProviderSessionId {
                provider: TqSessionProvider::ClaudeCode,
                session_id: "session-a".to_string(),
            }]),
        };

        assert_eq!(
            refetched_sessions(cache_factory, "session-a", CachedLinks::Reliable, event).await,
            Some(session_set(&["session-a"])),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn unchanged_report_retries_another_sessions_failed_lookup(cache_factory: CacheFactory) {
        let fetched = Arc::new(Mutex::new(Vec::new()));
        let recorded_fetches = Arc::clone(&fetched);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, _| {
            let mut fetches = recorded_fetches.lock().unwrap();
            fetches.push(session_ids.clone());
            let fails = fetches.len() == 2;
            Box::pin(async move {
                if fails {
                    Err("temporary failure".to_string())
                } else {
                    Ok(metadata(session_ids))
                }
            })
        });
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = cache_factory(task_fetcher, None);
        let sessions = [session("session-a", None), session("session-b", None)];
        let _ = cache.task_metadata(&sessions).await;
        wait_for_refresh(&mut receiver).await;

        let events = [
            TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-session-a".to_string()),
                origin: None,
                task_ids: None,
                provider_session_ids: None,
            },
            TqChangeEvent {
                resource: TqChangeResource::AgentSession,
                id: None,
                origin: None,
                task_ids: Some(vec!["task-session-b".to_string()]),
                provider_session_ids: Some(vec![TqProviderSessionId {
                    provider: TqSessionProvider::ClaudeCode,
                    session_id: "session-b".to_string(),
                }]),
            },
        ];
        for event in events {
            cache.apply_tq_event(&TqEvent::Change(event)).await;
            wait_for_refresh(&mut receiver).await;
            let _ = cache.task_metadata(&sessions).await;
            wait_for_refresh(&mut receiver).await;
        }

        assert_eq!(
            fetched.lock().unwrap().clone(),
            vec![
                session_set(&["session-a", "session-b"]),
                session_set(&["session-a"]),
                session_set(&["session-a", "session-b"]),
            ],
        );
    }

    #[rstest]
    #[case::task(TqChangeResource::Task, CachedLinks::Reliable, "task-unlinked", None)]
    #[case::github(TqChangeResource::Github, CachedLinks::Reliable, "task-unlinked", None)]
    #[case::agent_session(
        TqChangeResource::AgentSession,
        CachedLinks::Reliable,
        "task-unlinked",
        None
    )]
    #[case::links_not_cached(TqChangeResource::Task, CachedLinks::Missing, "task-unlinked", Some(&["session-b"][..]))]
    #[case::fetch_failed(TqChangeResource::Task, CachedLinks::Failed, "task-unlinked", Some(&["session-b"][..]))]
    #[case::invalidated(TqChangeResource::Task, CachedLinks::Invalidated, "task-unlinked", Some(&["session-b"][..]))]
    #[case::in_flight(TqChangeResource::Task, CachedLinks::InFlight, "task-unlinked", Some(&["session-b"][..]))]
    #[case::linked_task_skips_failed_session(TqChangeResource::Task, CachedLinks::Failed, "task-session-a", Some(&["session-a"][..]))]
    #[tokio::test]
    async fn event_without_session_ids_refetches_linked_and_unreliable_sessions(
        #[case] resource: TqChangeResource,
        #[case] cached: CachedLinks,
        #[case] task_id: &str,
        #[case] expected: Option<&[&str]>,
        cache_factory: CacheFactory,
    ) {
        let event = TqChangeEvent {
            resource,
            id: None,
            origin: None,
            task_ids: Some(vec![task_id.to_string()]),
            provider_session_ids: None,
        };

        assert_eq!(
            refetched_sessions(cache_factory, "session-b", cached, event).await,
            expected.map(session_set),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn provider_session_event_scopes_an_uncached_task_to_the_affected_session(
        mut event_refresh_harness_with_unlinked_task: EventRefreshHarness,
    ) {
        let sessions = [
            session("session-a", None),
            session("session-b", None),
            session("session-c", None),
        ];
        prime_event_refresh_harness_sessions(
            &mut event_refresh_harness_with_unlinked_task,
            &sessions,
        )
        .await;
        let request_sets = [
            vec![sessions[0].clone(), sessions[1].clone()],
            vec![sessions[1].clone(), sessions[2].clone()],
            vec![sessions[2].clone()],
        ];
        for request in &request_sets {
            let _ = event_refresh_harness_with_unlinked_task
                .cache
                .task_metadata(request)
                .await;
        }

        event_refresh_harness_with_unlinked_task
            .cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-unlinked".to_string()),
                origin: None,
                task_ids: Some(vec!["task-unlinked".to_string()]),
                provider_session_ids: Some(vec![TqProviderSessionId {
                    provider: TqSessionProvider::ClaudeCode,
                    session_id: "session-a".to_string(),
                }]),
            }))
            .await;
        let _ = event_refresh_harness_with_unlinked_task
            .receiver
            .changed()
            .await;
        let _ = event_refresh_harness_with_unlinked_task
            .cache
            .task_metadata(&request_sets[0])
            .await;
        wait_for_refresh(&mut event_refresh_harness_with_unlinked_task.receiver).await;
        for request in &request_sets[1..] {
            let _ = event_refresh_harness_with_unlinked_task
                .cache
                .task_metadata(request)
                .await;
        }
        let actual_metadata = event_refresh_harness_with_unlinked_task
            .cache
            .task_metadata(&request_sets[2])
            .await;
        let mut expected_links = metadata(HashSet::from([
            "session-a".to_string(),
            "session-b".to_string(),
            "session-c".to_string(),
        ]))
        .links;
        expected_links
            .entry("session-a".to_string())
            .or_default()
            .push(linked_task("task-unlinked"));
        let expected_metadata = SessionTaskMetadata {
            links: expected_links,
            task_projects: HashMap::from([("task-session-a".to_string(), "Old name".to_string())]),
            task_project_ids: HashMap::from([(
                "task-session-a".to_string(),
                "project-a".to_string(),
            )]),
            project_names: HashMap::from([("project-a".to_string(), "Old name".to_string())]),
            ..SessionTaskMetadata::default()
        };

        assert_eq!(
            event_refresh_output(&event_refresh_harness_with_unlinked_task, actual_metadata),
            (
                vec![TqRefreshPlan {
                    refresh_session_links: true,
                    session_ids: HashSet::from(["session-a".to_string()]),
                    task_ids: HashSet::from([
                        "task-session-a".to_string(),
                        "task-unlinked".to_string(),
                    ]),
                    ..TqRefreshPlan::default()
                }],
                vec![HashSet::from(["session-a".to_string()])],
                expected_metadata,
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn provider_session_event_includes_sessions_linked_to_a_cached_task(
        mut event_refresh_harness: EventRefreshHarness,
    ) {
        let session_a = session("session-a", None);
        let session_b = session("session-b", None);
        let session_c = session("session-c", None);
        let sessions = [session_a, session_b, session_c];
        prime_event_refresh_harness_sessions(&mut event_refresh_harness, &sessions).await;
        let requests = vec![sessions[0].clone(), sessions[1].clone()];

        event_refresh_harness
            .cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-session-a".to_string()),
                origin: None,
                task_ids: Some(vec!["task-session-a".to_string()]),
                provider_session_ids: Some(vec![TqProviderSessionId {
                    provider: TqSessionProvider::Codex,
                    session_id: "session-b".to_string(),
                }]),
            }))
            .await;
        let _ = event_refresh_harness.receiver.changed().await;
        let _ = event_refresh_harness.cache.task_metadata(&requests).await;
        wait_for_refresh(&mut event_refresh_harness.receiver).await;
        let actual = event_refresh_harness.cache.task_metadata(&requests).await;

        assert_eq!(
            event_refresh_output(&event_refresh_harness, actual),
            (
                vec![TqRefreshPlan {
                    refresh_session_links: true,
                    session_ids: HashSet::from(["session-a".to_string(), "session-b".to_string(),]),
                    task_ids: HashSet::from([
                        "task-session-a".to_string(),
                        "task-session-b".to_string(),
                    ]),
                    ..TqRefreshPlan::default()
                }],
                vec![HashSet::from([
                    "session-a".to_string(),
                    "session-b".to_string(),
                ])],
                SessionTaskMetadata {
                    links: metadata(HashSet::from([
                        "session-a".to_string(),
                        "session-b".to_string(),
                        "session-c".to_string(),
                    ]))
                    .links,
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
    async fn uncached_task_event_during_initial_fetch_is_refetched(cache_factory: CacheFactory) {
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
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = cache_factory(task_fetcher, None);
        let session = session("session-a", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        started.notified().await;
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-session-a".to_string()),
                origin: None,
                task_ids: None,
                provider_session_ids: None,
            }))
            .await;
        release.notify_one();
        wait_for_refresh(&mut receiver).await;

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        let actual = cache.task_metadata(std::slice::from_ref(&session)).await;
        let pending_plan = cache
            .pending_tq_refresh
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        assert_eq!(
            (
                calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                actual,
                pending_plan,
            ),
            (
                vec![
                    (
                        HashSet::from(["session-a".to_string()]),
                        TqRefreshPlan::default(),
                    ),
                    (
                        HashSet::from(["session-a".to_string()]),
                        TqRefreshPlan {
                            refresh_session_links: true,
                            session_ids: HashSet::from(["session-a".to_string()]),
                            task_ids: HashSet::from(["task-session-a".to_string()]),
                            ..TqRefreshPlan::default()
                        },
                    ),
                ],
                metadata(HashSet::from(["session-a".to_string()])),
                None,
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn event_during_refresh_keeps_unrelated_session_results(cache_factory: CacheFactory) {
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded_calls = Arc::clone(&calls);
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let fetch_started = Arc::clone(&started);
        let fetch_release = Arc::clone(&release);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, _| {
            let recorded_calls = Arc::clone(&recorded_calls);
            let started = Arc::clone(&fetch_started);
            let release = Arc::clone(&fetch_release);
            Box::pin(async move {
                let call_index = {
                    let mut calls = recorded_calls
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let call_index = calls.len();
                    calls.push(session_ids.clone());
                    call_index
                };
                if call_index == 1 {
                    started.notify_one();
                    release.notified().await;
                }
                let mut refreshed = metadata(session_ids);
                for tasks in refreshed.links.values_mut() {
                    for task in tasks {
                        task.task_title = format!("fetch-{call_index}");
                    }
                }
                Ok(refreshed)
            })
        });
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = cache_factory(task_fetcher, None);
        let first_session = session("session-a", None);
        let second_session = session("session-b", None);
        let requested_sessions = [first_session.clone(), second_session.clone()];

        let _ = cache.task_metadata(&requested_sessions).await;
        wait_for_refresh(&mut receiver).await;
        cache.apply_tq_event(&TqEvent::Connected).await;
        let _ = receiver.changed().await;
        let _ = cache.task_metadata(&requested_sessions).await;
        started.notified().await;
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::AgentSession,
                id: None,
                origin: None,
                task_ids: Some(vec!["task-session-a".to_string()]),
                provider_session_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;
        release.notify_one();
        wait_for_refresh(&mut receiver).await;

        let _ = cache.task_metadata(&requested_sessions).await;
        wait_for_refresh(&mut receiver).await;
        let actual = cache.task_metadata(&requested_sessions).await;
        let state = cache.tq.state.lock().await;
        let attempted_session_ids = state.attempted_at.keys().cloned().collect::<HashSet<_>>();

        let expected_sessions = HashSet::from(["session-a".to_string(), "session-b".to_string()]);
        let mut expected = metadata(expected_sessions);
        if let Some(tasks) = expected.links.get_mut("session-a") {
            tasks[0].task_title = "fetch-2".to_string();
        }
        if let Some(tasks) = expected.links.get_mut("session-b") {
            tasks[0].task_title = "fetch-1".to_string();
        }
        assert_eq!(
            (
                calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                actual.links,
                attempted_session_ids,
            ),
            (
                vec![
                    HashSet::from(["session-a".to_string(), "session-b".to_string()]),
                    HashSet::from(["session-a".to_string(), "session-b".to_string()]),
                    HashSet::from(["session-a".to_string()]),
                ],
                expected.links,
                HashSet::from(["session-a".to_string(), "session-b".to_string()]),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn stale_partial_fetch_requeues_its_plan_with_events_received_in_flight(
        cache_factory: CacheFactory,
    ) {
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
            let should_block = plan.task_ids == HashSet::from(["task-session-a".to_string()])
                && !plan.refresh_projects;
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
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = cache_factory(task_fetcher, None);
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
            .tq
            .state
            .lock()
            .await
            .value
            .task_project_ids
            .insert("task-session-a".to_string(), "project-a".to_string());

        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-session-a".to_string()),
                origin: None,
                task_ids: None,
                provider_session_ids: None,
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
                provider_session_ids: None,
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
                        session_ids: HashSet::from(["session-a".to_string()]),
                        task_ids: HashSet::from(["task-session-a".to_string()]),
                        ..TqRefreshPlan::default()
                    },
                    TqRefreshPlan {
                        refresh_session_links: true,
                        refresh_projects: true,
                        session_ids: HashSet::from(["session-a".to_string()]),
                        task_ids: HashSet::from(["task-session-a".to_string()]),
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
        cache_factory: CacheFactory,
    ) {
        let plans = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded_plans = Arc::clone(&plans);
        let calls = Arc::new(AtomicUsize::new(0));
        let project_fetch = first_resource == TqChangeResource::Project;
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, plan| {
            let recorded_plans = Arc::clone(&recorded_plans);
            let call = calls.fetch_add(1, Ordering::SeqCst);
            let return_fetch_error = return_fetch_error;
            let project_fetch = project_fetch;
            Box::pin(async move {
                recorded_plans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(plan);
                if call == 1 && return_fetch_error {
                    return Err("task metadata fetch failed".to_string());
                }
                let mut refreshed = metadata(session_ids);
                if project_fetch {
                    refreshed
                        .task_project_ids
                        .insert("task-session-a".to_string(), "project-a".to_string());
                }
                if call == 1 {
                    refreshed.task_details_refresh_failed = true;
                }
                Ok(refreshed)
            })
        });
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = cache_factory(task_fetcher, None);
        let session = session("session-a", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        plans
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();

        let first_event = TqChangeEvent {
            resource: first_resource,
            id: Some(
                if first_resource == TqChangeResource::Project {
                    "project-a"
                } else {
                    "task-session-a"
                }
                .to_string(),
            ),
            origin: None,
            task_ids: None,
            provider_session_ids: None,
        };
        let mut first_plan = TqRefreshPlan::default();
        first_plan.include_event(&first_event);
        first_plan.session_ids.insert("session-a".to_string());
        cache.apply_tq_event(&TqEvent::Change(first_event)).await;
        let _ = receiver.changed().await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;

        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-session-a".to_string()),
                origin: None,
                task_ids: None,
                provider_session_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;
        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;

        let mut retry_plan = first_plan.clone();
        let mut second_plan = TqRefreshPlan::default();
        second_plan.include_event(&TqChangeEvent {
            resource: TqChangeResource::Task,
            id: Some("task-session-a".to_string()),
            origin: None,
            task_ids: None,
            provider_session_ids: None,
        });
        second_plan.session_ids.insert("session-a".to_string());
        retry_plan.include_plan(second_plan);
        assert_eq!(
            plans
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
            vec![first_plan, retry_plan],
        );
    }

    #[rstest]
    #[tokio::test]
    async fn invalidation_during_fetch_causes_another_refresh(cache_factory: CacheFactory) {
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
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = cache_factory(task_fetcher, None);
        let session = session("session-a", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        started.notified().await;
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::AgentSession,
                id: None,
                origin: None,
                task_ids: Some(vec!["task-session-a".to_string()]),
                provider_session_ids: None,
            }))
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

    #[rstest]
    #[tokio::test]
    async fn uncached_task_event_does_not_extend_requested_session_keys(
        cache_factory: CacheFactory,
    ) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let recorded_calls = Arc::clone(&calls);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, mut previous, plan| {
            let recorded_calls = Arc::clone(&recorded_calls);
            Box::pin(async move {
                recorded_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push((session_ids.clone(), plan.clone()));
                if session_ids
                    .iter()
                    .any(|session_id| !previous.links.contains_key(session_id))
                    || plan.refresh_all
                    || plan.refresh_session_links
                {
                    let mut refreshed = metadata(session_ids);
                    let task_title = if plan.refresh_session_links {
                        "Updated session link"
                    } else {
                        "Initial session link"
                    };
                    for task in refreshed.links.values_mut().flatten() {
                        task.task_title = task_title.to_string();
                    }
                    previous.links.extend(refreshed.links);
                }
                Ok(previous)
            })
        });
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = cache_factory(task_fetcher, None);
        let cached_session = session("session-a", None);

        let _ = cache
            .task_metadata(std::slice::from_ref(&cached_session))
            .await;
        wait_for_refresh(&mut receiver).await;
        let session_b_requested_at = tokio::time::Instant::now();
        {
            let mut state = cache.tq.state.lock().await;
            state
                .last_requested
                .insert("session-b".to_string(), session_b_requested_at);
            // Only untrusted sessions are refetched, so session-a has to be one too.
            state.attempted_at.remove("session-a");
        }

        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-unlinked".to_string()),
                origin: None,
                task_ids: None,
                provider_session_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;

        let _ = cache
            .task_metadata(std::slice::from_ref(&cached_session))
            .await;
        wait_for_refresh(&mut receiver).await;

        let actual_metadata = cache
            .task_metadata(std::slice::from_ref(&cached_session))
            .await;
        let session_b_requested_at_after_fetch = cache
            .tq
            .state
            .lock()
            .await
            .last_requested
            .get("session-b")
            .cloned();
        let actual = (
            calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
            actual_metadata,
            cache
                .pending_tq_refresh
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
            session_b_requested_at_after_fetch,
        );
        let mut expected_metadata = metadata(HashSet::from([
            "session-a".to_string(),
            "session-b".to_string(),
        ]));
        for task in expected_metadata.links.values_mut().flatten() {
            task.task_title = "Updated session link".to_string();
        }
        assert_eq!(
            actual,
            (
                vec![
                    (
                        HashSet::from(["session-a".to_string()]),
                        TqRefreshPlan::default(),
                    ),
                    (
                        HashSet::from(["session-a".to_string(), "session-b".to_string()]),
                        TqRefreshPlan {
                            refresh_session_links: true,
                            session_ids: HashSet::from([
                                "session-a".to_string(),
                                "session-b".to_string(),
                            ]),
                            task_ids: HashSet::from(["task-unlinked".to_string()]),
                            ..TqRefreshPlan::default()
                        },
                    ),
                ],
                expected_metadata,
                None,
                Some(session_b_requested_at),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn uncached_task_event_merges_with_pending_full_refresh(cache_factory: CacheFactory) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let recorded_calls = Arc::clone(&calls);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, _, plan| {
            let recorded_calls = Arc::clone(&recorded_calls);
            Box::pin(async move {
                recorded_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push((session_ids.clone(), plan));
                Ok(metadata(session_ids))
            })
        });
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = cache_factory(task_fetcher, None);
        let session_a = session("session-a", None);
        let session_ids = HashSet::from(["session-a".to_string(), "session-b".to_string()]);
        {
            let mut state = cache.tq.state.lock().await;
            for session_id in &session_ids {
                state
                    .last_requested
                    .insert(session_id.clone(), tokio::time::Instant::now());
            }
        }

        cache.apply_tq_event(&TqEvent::Connected).await;
        let _ = receiver.changed().await;
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-unlinked".to_string()),
                origin: None,
                task_ids: None,
                provider_session_ids: None,
            }))
            .await;
        let _ = cache.task_metadata(std::slice::from_ref(&session_a)).await;
        wait_for_refresh(&mut receiver).await;

        let state = cache.tq.state.lock().await;
        let pending_plan = cache
            .pending_tq_refresh
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        assert_eq!(
            (
                calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                state.value.clone(),
                pending_plan,
            ),
            (
                vec![(
                    session_ids.clone(),
                    TqRefreshPlan {
                        refresh_all: true,
                        refresh_session_links: true,
                        session_ids: session_ids.clone(),
                        task_ids: HashSet::from(["task-unlinked".to_string()]),
                        ..TqRefreshPlan::default()
                    },
                )],
                metadata(session_ids),
                None,
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn cached_task_event_refreshes_only_linked_session(cache_factory: CacheFactory) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let recorded_calls = Arc::clone(&calls);
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |session_ids, mut previous, plan| {
            let recorded_calls = Arc::clone(&recorded_calls);
            Box::pin(async move {
                recorded_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push((session_ids.clone(), plan.clone()));
                if plan.refresh_session_links {
                    for session_id in &session_ids {
                        if let Some(tasks) = previous.links.get_mut(session_id) {
                            for task in tasks {
                                task.task_title = "Updated session link".to_string();
                            }
                        }
                    }
                }
                Ok(previous)
            })
        });
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = cache_factory(task_fetcher, None);
        let task_id = "task-session-b".to_string();
        let session_id = "session-b".to_string();
        let unrelated_session_id = "session-a".to_string();
        let mut unrelated_task = linked_task("task-session-a");
        unrelated_task.task_title = "Unchanged session link".to_string();
        let mut cached_task = linked_task(&task_id);
        cached_task.task_title = "Stale session link".to_string();
        let requested_at = tokio::time::Instant::now();
        {
            let mut state = cache.tq.state.lock().await;
            state
                .value
                .links
                .insert(unrelated_session_id.clone(), vec![unrelated_task.clone()]);
            state
                .value
                .links
                .insert(session_id.clone(), vec![cached_task]);
            for requested_session_id in [&unrelated_session_id, &session_id] {
                state
                    .last_requested
                    .insert(requested_session_id.clone(), requested_at);
                state
                    .attempted_at
                    .insert(requested_session_id.clone(), requested_at);
            }
        }
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some(task_id.clone()),
                origin: None,
                task_ids: Some(vec![task_id.clone()]),
                provider_session_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;

        let unrelated_session = session(&unrelated_session_id, None);
        let _ = cache
            .task_metadata(std::slice::from_ref(&unrelated_session))
            .await;
        let state = cache.tq.state.lock().await;
        let unrelated_request_snapshot = (
            calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
            cache
                .pending_tq_refresh
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
            state.last_requested.get(&session_id).cloned(),
        );
        drop(state);

        let sessions = [unrelated_session, session(&session_id, None)];
        let _ = cache.task_metadata(&sessions).await;
        wait_for_refresh(&mut receiver).await;
        let actual_links = cache.tq.state.lock().await.value.links.clone();
        let pending_plan = cache
            .pending_tq_refresh
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        let mut expected_task = linked_task(&task_id);
        expected_task.task_title = "Updated session link".to_string();
        assert_eq!(
            (
                unrelated_request_snapshot,
                calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                actual_links,
                pending_plan,
            ),
            (
                (
                    Vec::new(),
                    Some(TqRefreshPlan {
                        refresh_session_links: true,
                        session_ids: HashSet::from([session_id.clone()]),
                        task_ids: HashSet::from([task_id.clone()]),
                        ..TqRefreshPlan::default()
                    }),
                    Some(requested_at),
                ),
                vec![(
                    HashSet::from([session_id.clone()]),
                    TqRefreshPlan {
                        refresh_session_links: true,
                        session_ids: HashSet::from([session_id.clone()]),
                        task_ids: HashSet::from([task_id.clone()]),
                        ..TqRefreshPlan::default()
                    },
                )],
                HashMap::from([
                    (unrelated_session_id.clone(), vec![unrelated_task]),
                    (session_id.clone(), vec![expected_task]),
                ]),
                None,
            ),
        );
    }

    #[rstest]
    #[case::connected(TqEvent::Connected)]
    #[case::github(tq_change(TqChangeResource::Github))]
    #[case::unknown(tq_change(TqChangeResource::Unknown))]
    #[tokio::test]
    async fn pull_request_cache_refreshes_after_tq_event(
        #[case] event: TqEvent,
        cache_factory: CacheFactory,
    ) {
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let pull_request_fetcher: PullRequestFetcher = Arc::new(move |_, _| {
            fetch_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move { Ok(HashMap::new()) })
        });
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = cache_factory(task_fetcher, Some(pull_request_fetcher));
        let session = session_with_branch("session-a");
        let metadata = SessionTaskMetadata::default();

        let before_event = cache
            .pull_requests(std::slice::from_ref(&session), &metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let cached_before_event = cache
            .pull_requests(std::slice::from_ref(&session), &metadata)
            .await;
        cache.apply_tq_event(&event).await;
        let _ = receiver.changed().await;
        let cached_after_event = cache
            .pull_requests(std::slice::from_ref(&session), &metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let after_event = cache
            .pull_requests(std::slice::from_ref(&session), &metadata)
            .await;

        let empty = HashMap::from([("session-a".to_string(), Vec::new())]);
        assert_eq!(
            (
                before_event,
                cached_before_event,
                cached_after_event,
                after_event,
                calls.load(Ordering::SeqCst),
            ),
            (empty.clone(), empty.clone(), empty.clone(), empty, 2),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn task_event_refreshes_only_linked_pull_requests(
        cache_factory: CacheFactory,
        pull_request_fetcher_harness: PullRequestFetcherHarness,
    ) {
        let PullRequestFetcherHarness {
            fetcher: pull_request_fetcher,
            calls,
            fetched_scopes: fetched_queries,
        } = pull_request_fetcher_harness;
        let metadata = SessionTaskMetadata {
            links: HashMap::from([(
                "session-a".to_string(),
                vec![linked_task("task-a"), linked_task("task-b")],
            )]),
            github_links: HashMap::from([
                ("task-a".to_string(), vec![github_pull_request_link(11)]),
                ("task-b".to_string(), vec![github_pull_request_link(12)]),
            ]),
            ..SessionTaskMetadata::default()
        };
        let initial_metadata = metadata.clone();
        let task_fetcher: TaskMetadataFetcher = Arc::new(move |_, _, _| {
            let metadata = initial_metadata.clone();
            Box::pin(async move { Ok(metadata) })
        });
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = cache_factory(task_fetcher, Some(pull_request_fetcher));
        let session = session_with_branch("session-a");

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        let cached_metadata = cache.task_metadata(std::slice::from_ref(&session)).await;
        let _ = cache
            .pull_requests(std::slice::from_ref(&session), &cached_metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let initially_open = cache
            .pull_requests(std::slice::from_ref(&session), &cached_metadata)
            .await;

        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-a".to_string()),
                origin: None,
                task_ids: Some(vec!["task-a".to_string()]),
                provider_session_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;
        let _ = cache
            .pull_requests(std::slice::from_ref(&session), &cached_metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let refreshed = cache
            .pull_requests(std::slice::from_ref(&session), &cached_metadata)
            .await;

        let expected = HashMap::from([(
            "session-a".to_string(),
            vec![
                session_pull_request_info(11, PrState::Merged, true),
                session_pull_request_info(12, PrState::Open, false),
            ],
        )]);
        assert_eq!(
            (
                initially_open,
                refreshed,
                fetched_queries
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                calls.load(Ordering::SeqCst),
            ),
            (
                HashMap::from([(
                    "session-a".to_string(),
                    vec![
                        session_pull_request_info(11, PrState::Open, true),
                        session_pull_request_info(12, PrState::Open, false),
                    ],
                )]),
                expected,
                vec![
                    (
                        HashSet::from([(
                            "example-owner".to_string(),
                            "example-repository".to_string(),
                            "feature/example".to_string(),
                        )]),
                        HashSet::from([
                            (
                                "example-owner".to_string(),
                                "example-repository".to_string(),
                                11,
                            ),
                            (
                                "example-owner".to_string(),
                                "example-repository".to_string(),
                                12,
                            ),
                        ]),
                    ),
                    (
                        HashSet::from([(
                            "example-owner".to_string(),
                            "example-repository".to_string(),
                            "feature/example".to_string(),
                        )]),
                        HashSet::from([(
                            "example-owner".to_string(),
                            "example-repository".to_string(),
                            11,
                        )]),
                    ),
                ],
                2,
            ),
        );
    }

    fn github_pull_request_link(number: u64) -> TqGithubLink {
        TqGithubLink {
            id: format!("link-{number}"),
            kind: Some("pull_request".to_string()),
            owner: Some("example-owner".to_string()),
            repo: Some("example-repository".to_string()),
            number: Some(number),
            title: None,
            url: None,
            state: Some("open".to_string()),
        }
    }

    #[rstest]
    #[tokio::test]
    async fn github_event_retries_failed_pull_request_lookup(cache_factory: CacheFactory) {
        let calls = Arc::new(AtomicUsize::new(0));
        let fetch_calls = Arc::clone(&calls);
        let pull_request_fetcher: PullRequestFetcher = Arc::new(move |_, _| {
            let call = fetch_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if call == 0 {
                    Err("temporary failure".to_string())
                } else {
                    Ok(HashMap::new())
                }
            })
        });
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let super::super::test_support::CacheHarness {
            cache,
            mut receiver,
        } = cache_factory(task_fetcher, Some(pull_request_fetcher));
        let session = session_with_branch("session-a");
        let metadata = SessionTaskMetadata::default();

        let before_event = cache
            .pull_requests(std::slice::from_ref(&session), &metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let cached_before_event = cache
            .pull_requests(std::slice::from_ref(&session), &metadata)
            .await;
        cache
            .apply_tq_event(&tq_change(TqChangeResource::Github))
            .await;
        let _ = receiver.changed().await;
        let cached_after_event = cache
            .pull_requests(std::slice::from_ref(&session), &metadata)
            .await;
        wait_for_refresh(&mut receiver).await;
        let after_event = cache
            .pull_requests(std::slice::from_ref(&session), &metadata)
            .await;

        let empty = HashMap::from([("session-a".to_string(), Vec::new())]);
        assert_eq!(
            (
                before_event,
                cached_before_event,
                cached_after_event,
                after_event,
                calls.load(Ordering::SeqCst),
            ),
            (empty.clone(), empty.clone(), empty.clone(), empty, 2),
        );
    }
}
