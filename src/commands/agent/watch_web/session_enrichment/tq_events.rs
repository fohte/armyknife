use std::collections::HashSet;

use crate::infra::tq::{TqChangeEvent, TqChangeResource, TqEvent};

use super::cache::invalidate_key;
use super::task_metadata_fetch::{TqRefreshPlan, task_ids_from_tq_event};
use super::{SessionEnrichmentCache, SessionTaskMetadata};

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
                let task_ids = task_ids_from_tq_event(event);
                if event.resource == TqChangeResource::AgentSession && task_ids.is_empty() {
                    return;
                }
                let mut plan = TqRefreshPlan::default();
                plan.include_event(event);
                let (linked_task_ids, session_ids) = if task_ids.is_empty() {
                    (HashSet::new(), HashSet::new())
                } else {
                    let state = self.tq.state.lock().await;
                    cached_task_scope(&state.value, &task_ids)
                };
                plan.session_ids = session_ids.clone();
                plan.unresolved_task_ids = if event.resource == TqChangeResource::Task {
                    task_ids.clone()
                } else {
                    task_ids.difference(&linked_task_ids).cloned().collect()
                };
                plan.needs_task_session_resolution = !plan.unresolved_task_ids.is_empty();
                if plan.refresh_all {
                    self.tq
                        .invalidate_with(false, || {
                            self.pending_tq_refresh
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .get_or_insert_with(TqRefreshPlan::default)
                                .include_plan(plan);
                        })
                        .await;
                } else {
                    self.tq
                        .invalidate_keys_with(&session_ids, || {
                            self.pending_tq_refresh
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .get_or_insert_with(TqRefreshPlan::default)
                                .include_plan(plan);
                        })
                        .await;
                }
                if !task_ids.is_empty() && event.resource != TqChangeResource::AgentSession {
                    self.blockers.invalidate_keys(&task_ids).await;
                }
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

pub(super) async fn resolve_pending_session_ids(cache: &SessionEnrichmentCache) -> HashSet<String> {
    let _resolution_guard = cache.task_session_resolution_lock.lock().await;
    let unresolved_task_ids = cache
        .pending_tq_refresh
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .filter(|plan| plan.needs_task_session_resolution)
        .map(|plan| plan.unresolved_task_ids.clone())
        .unwrap_or_default();

    let resolution = if unresolved_task_ids.is_empty() {
        Ok(HashSet::new())
    } else {
        (cache.task_session_resolver)(unresolved_task_ids.clone()).await
    };
    if let Err(error) = &resolution {
        tracing::warn!(%error, "Failed to resolve tq task sessions for event refresh");
    }

    if !unresolved_task_ids.is_empty() {
        let mut state = cache.tq.state.lock().await;
        let (cached_task_ids, cached_session_ids) =
            cached_task_scope(&state.value, &unresolved_task_ids);
        let mut pending = cache
            .pending_tq_refresh
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(plan) = pending.as_mut() {
            let session_ids = match resolution {
                Ok(resolved_session_ids) => {
                    plan.unresolved_task_ids
                        .retain(|task_id| !unresolved_task_ids.contains(task_id));
                    resolved_session_ids
                }
                Err(_) => {
                    plan.unresolved_task_ids
                        .retain(|task_id| !cached_task_ids.contains(task_id));
                    HashSet::new()
                }
            };
            let related_session_ids = session_ids
                .into_iter()
                .chain(cached_session_ids)
                .filter(|session_id| state.last_requested.contains_key(session_id))
                .collect::<HashSet<_>>();
            let newly_related_session_ids = related_session_ids
                .difference(&plan.session_ids)
                .cloned()
                .collect::<HashSet<_>>();
            plan.session_ids.extend(related_session_ids);
            plan.refresh_session_links |= !newly_related_session_ids.is_empty();
            plan.needs_task_session_resolution = !plan.unresolved_task_ids.is_empty();
            for session_id in &newly_related_session_ids {
                invalidate_key(&mut state, session_id);
            }
            let remove_pending = plan.session_ids.is_empty()
                && !plan.refresh_all
                && !plan.refresh_projects
                && !plan.needs_task_session_resolution;
            if remove_pending {
                *pending = None;
            }
        }
    }

    cache
        .pending_tq_refresh
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .map(|plan| plan.session_ids.clone())
        .unwrap_or_default()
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
        EventRefreshHarness, blocker, cache_with_fetchers, event_refresh_harness,
        event_refresh_harness_with_unlinked_task, linked_task, metadata,
        prime_event_refresh_harness, prime_event_refresh_harness_sessions, session,
        session_with_branch, wait_for_refresh,
    };
    use super::super::{
        BlockerFetcher, CACHE_TTL, CacheRefresh, EnrichmentUpdates, FAILED_RETRY_INTERVAL,
        FETCH_TIMEOUT, PullRequestFetcher, SessionEnrichmentCache, SessionTaskMetadata,
        TaskMetadataFetcher, TqRefreshPlan,
    };
    use crate::commands::agent::watch_web::blockers::{SessionBlockerState, blocker_from_target};
    use crate::infra::tq::{TqChangeEvent, TqChangeResource, TqEvent};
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
    #[case::connected(TqEvent::Connected, true)]
    #[case::task(tq_change(TqChangeResource::Task), false)]
    #[case::task_without_ids(TqEvent::Change(TqChangeEvent {
        resource: TqChangeResource::Task,
        id: None,
        origin: None,
        task_ids: None,
    }), true)]
    #[case::project(tq_change(TqChangeResource::Project), false)]
    #[case::agent_session_route_id_is_not_a_session_id(TqEvent::Change(TqChangeEvent {
        resource: TqChangeResource::AgentSession,
        id: Some("provider-placeholder".to_string()),
        origin: None,
        task_ids: None,
    }), false)]
    #[case::agent_session_without_id(TqEvent::Change(TqChangeEvent {
        resource: TqChangeResource::AgentSession,
        id: None,
        origin: None,
        task_ids: None,
    }), false)]
    #[case::github(tq_change(TqChangeResource::Github), false)]
    #[case::github_without_ids(TqEvent::Change(TqChangeEvent {
        resource: TqChangeResource::Github,
        id: None,
        origin: None,
        task_ids: None,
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
            session_ids: HashSet::from(["session-a".to_string()]),
            task_ids: HashSet::from(["task-session-a".to_string()]),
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

    #[rstest]
    #[tokio::test]
    async fn uncached_task_event_resolves_and_refreshes_only_linked_sessions(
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
        expected_links.insert("session-a".to_string(), vec![linked_task("task-unlinked")]);
        let expected = SessionTaskMetadata {
            links: expected_links,
            task_projects: HashMap::from([("task-session-a".to_string(), "Old name".to_string())]),
            task_project_ids: HashMap::from([(
                "task-session-a".to_string(),
                "project-a".to_string(),
            )]),
            project_names: HashMap::from([("project-a".to_string(), "Old name".to_string())]),
            refreshed_task_ids: Some(HashSet::from(["task-unlinked".to_string()])),
            ..SessionTaskMetadata::default()
        };

        assert_eq!(
            (
                event_refresh_harness_with_unlinked_task
                    .plans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                event_refresh_harness_with_unlinked_task
                    .session_sets
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                event_refresh_harness_with_unlinked_task
                    .task_session_lookups
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                actual_metadata,
            ),
            (
                vec![TqRefreshPlan {
                    refresh_session_links: true,
                    session_ids: HashSet::from(["session-a".to_string()]),
                    task_ids: HashSet::from(["task-unlinked".to_string()]),
                    ..TqRefreshPlan::default()
                }],
                vec![HashSet::from(["session-a".to_string()])],
                vec![HashSet::from(["task-unlinked".to_string()])],
                expected,
            ),
        );
    }

    #[tokio::test]
    async fn task_event_during_initial_fetch_refreshes_the_newly_linked_session() {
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
        let session = session("session-a", None);

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        started.notified().await;
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-session-a".to_string()),
                origin: None,
                task_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;
        release.notify_one();
        wait_for_refresh(&mut receiver).await;

        let _ = cache.task_metadata(std::slice::from_ref(&session)).await;
        wait_for_refresh(&mut receiver).await;
        let actual = cache.task_metadata(std::slice::from_ref(&session)).await;
        let event_plan = TqRefreshPlan {
            refresh_session_links: true,
            session_ids: HashSet::from(["session-a".to_string()]),
            task_ids: HashSet::from(["task-session-a".to_string()]),
            ..TqRefreshPlan::default()
        };

        assert_eq!(
            (
                calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                actual,
            ),
            (
                vec![
                    (
                        HashSet::from(["session-a".to_string()]),
                        TqRefreshPlan::default(),
                    ),
                    (HashSet::from(["session-a".to_string()]), event_plan,),
                ],
                metadata(HashSet::from(["session-a".to_string()])),
            ),
        );
    }

    #[tokio::test]
    async fn event_during_refresh_keeps_unrelated_session_results() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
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
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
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
                if call == 1 && return_fetch_error {
                    return Err("task metadata fetch failed".to_string());
                }
                let mut refreshed = metadata(session_ids);
                if call == 1 {
                    refreshed.task_details_refresh_failed = true;
                }
                Ok(refreshed)
            })
        });
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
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
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::AgentSession,
                id: None,
                origin: None,
                task_ids: Some(vec!["task-session-a".to_string()]),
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

    #[tokio::test]
    async fn unresolved_task_event_preserves_agent_session_refresh() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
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
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let cached_session = session("session-a", None);

        let _ = cache
            .task_metadata(std::slice::from_ref(&cached_session))
            .await;
        wait_for_refresh(&mut receiver).await;
        {
            let mut state = cache.tq.state.lock().await;
            state
                .last_requested
                .insert("session-b".to_string(), tokio::time::Instant::now());
        }

        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::Task,
                id: Some("task-unlinked".to_string()),
                origin: None,
                task_ids: None,
            }))
            .await;
        let _ = receiver.changed().await;
        cache
            .apply_tq_event(&TqEvent::Change(TqChangeEvent {
                resource: TqChangeResource::AgentSession,
                id: None,
                origin: None,
                task_ids: Some(vec!["task-session-a".to_string()]),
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
        );
        let mut expected_metadata = metadata(HashSet::from(["session-a".to_string()]));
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
                        HashSet::from(["session-a".to_string()]),
                        TqRefreshPlan {
                            refresh_session_links: true,
                            session_ids: HashSet::from(["session-a".to_string()]),
                            ..TqRefreshPlan::default()
                        },
                    ),
                ],
                expected_metadata,
                Some(TqRefreshPlan {
                    needs_task_session_resolution: true,
                    task_ids: HashSet::from(["task-unlinked".to_string()]),
                    unresolved_task_ids: HashSet::from(["task-unlinked".to_string()]),
                    ..TqRefreshPlan::default()
                }),
            ),
        );
    }

    #[tokio::test]
    async fn unresolved_task_event_preserves_pending_full_refresh() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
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
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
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
            }))
            .await;
        let _ = receiver.changed().await;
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
                        task_ids: HashSet::from(["task-unlinked".to_string()]),
                        ..TqRefreshPlan::default()
                    },
                )],
                metadata(session_ids),
                None,
            ),
        );
    }

    #[tokio::test]
    async fn resolved_task_event_refreshes_newly_linked_session() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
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
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Ok(HashMap::new()) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let task_id = "task-unlinked".to_string();
        let session_id = "session-b".to_string();
        let mut cached_task = linked_task(&task_id);
        cached_task.task_title = "Stale session link".to_string();
        cache
            .tq
            .state
            .lock()
            .await
            .value
            .links
            .insert(session_id.clone(), vec![cached_task]);
        cache
            .tq
            .state
            .lock()
            .await
            .last_requested
            .insert(session_id.clone(), tokio::time::Instant::now());
        *cache
            .pending_tq_refresh
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(TqRefreshPlan {
            needs_task_session_resolution: true,
            task_ids: HashSet::from([task_id.clone()]),
            unresolved_task_ids: HashSet::from([task_id.clone()]),
            ..TqRefreshPlan::default()
        });

        let session_a = session("session-a", None);
        let _ = cache.task_metadata(std::slice::from_ref(&session_a)).await;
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
                calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                actual_links,
                pending_plan,
            ),
            (
                vec![(
                    HashSet::from([session_id.clone()]),
                    TqRefreshPlan {
                        refresh_session_links: true,
                        session_ids: HashSet::from([session_id.clone()]),
                        task_ids: HashSet::from([task_id.clone()]),
                        ..TqRefreshPlan::default()
                    },
                )],
                HashMap::from([(session_id.clone(), vec![expected_task],)]),
                None,
            ),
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
            fetch_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move { Ok(HashMap::new()) })
        });
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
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

        let empty = HashMap::new();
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

    #[tokio::test]
    async fn github_event_retries_failed_pull_request_lookup() {
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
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
        let cache = cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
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

        let empty = HashMap::new();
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
