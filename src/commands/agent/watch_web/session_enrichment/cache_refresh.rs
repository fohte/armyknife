use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::hash::Hash;
use std::sync::Arc;
use std::time::Duration;

use super::EnrichmentUpdates;
use tokio::time::Instant;

pub(super) const CACHE_TTL: Duration = Duration::from_secs(30);
pub(super) const FAILED_RETRY_INTERVAL: Duration = CACHE_TTL;
const CACHE_KEY_RETENTION: Duration = Duration::from_secs(10 * 60);
type CacheFetchedKeys<K> =
    dyn Fn(&HashSet<K>, &HashSet<K>, &HashSet<K>) -> HashSet<K> + Send + Sync;
type CacheDiscardedResult<K> = Arc<dyn Fn(DiscardReason, &HashSet<K>) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DiscardReason {
    StaleResult,
    Invalidated,
    FetchFailed,
}

pub(super) struct RefreshingCache<T, K> {
    pub(super) state: tokio::sync::Mutex<CacheState<T, K>>,
    pub(super) updates: EnrichmentUpdates,
    pub(super) fetch_timeout: Duration,
}

pub(super) struct CacheOperations<T, K> {
    pub(super) merge: fn(&mut T, T, &HashSet<K>),
    pub(super) prune: fn(&mut T, &HashSet<K>),
    pub(super) can_refresh: fn(&T, &K) -> bool,
    pub(super) fetched_keys: Arc<CacheFetchedKeys<K>>,
    pub(super) on_discarded_result: CacheDiscardedResult<K>,
}

pub(super) struct CacheRefresh<T, K> {
    pub(super) value: T,
    pub(super) failed_keys: HashSet<K>,
    pub(super) merge_failed_keys: HashSet<K>,
}

pub(super) struct CacheState<T, K> {
    pub(super) value: T,
    pub(super) attempted_at: HashMap<K, Instant>,
    pub(super) failed_at: HashMap<K, Instant>,
    pub(super) last_requested: HashMap<K, Instant>,
    pub(super) refresh_in_flight: bool,
    pub(super) refreshing_keys: HashSet<K>,
    pub(super) cache_ttl: Option<Duration>,
    pub(super) failed_retry_after: Option<Duration>,
    pub(super) last_requested_generation: u64,
    pub(super) generation: u64,
    pub(super) key_generations: HashMap<K, u64>,
}

impl<T, K> RefreshingCache<T, K>
where
    T: Clone + Default + Send + 'static,
    K: Clone + Eq + Hash + Send + 'static,
{
    pub(super) async fn get_or_refresh<F, Fut>(
        self: &Arc<Self>,
        resource: &'static str,
        keys: HashSet<K>,
        fetch_timeout: Option<Duration>,
        fetch: F,
        operations: CacheOperations<T, K>,
    ) -> T
    where
        F: FnOnce(T, HashSet<K>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, String>> + Send + 'static,
    {
        self.get_or_refresh_with_fresh_keys(resource, keys, fetch_timeout, fetch, operations)
            .await
            .0
    }

    pub(super) async fn get_or_refresh_with_fresh_keys<F, Fut>(
        self: &Arc<Self>,
        resource: &'static str,
        keys: HashSet<K>,
        fetch_timeout: Option<Duration>,
        fetch: F,
        operations: CacheOperations<T, K>,
    ) -> (T, HashSet<K>)
    where
        F: FnOnce(T, HashSet<K>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, String>> + Send + 'static,
    {
        self.get_or_refresh_with_partial_fresh_keys(
            resource,
            keys,
            fetch_timeout,
            move |previous, fetched_keys, _| async move {
                fetch(previous, fetched_keys)
                    .await
                    .map(|value| CacheRefresh {
                        value,
                        failed_keys: HashSet::new(),
                        merge_failed_keys: HashSet::new(),
                    })
            },
            operations,
        )
        .await
    }

    pub(super) async fn get_or_refresh_with_partial_fresh_keys<F, Fut>(
        self: &Arc<Self>,
        resource: &'static str,
        keys: HashSet<K>,
        fetch_timeout: Option<Duration>,
        fetch: F,
        operations: CacheOperations<T, K>,
    ) -> (T, HashSet<K>)
    where
        F: FnOnce(T, HashSet<K>, HashSet<K>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<CacheRefresh<T, K>, String>> + Send + 'static,
    {
        let mut state = self.state.lock().await;
        let now = Instant::now();
        let mut requested_keys_changed = false;
        for key in &keys {
            if state.last_requested.insert(key.clone(), now).is_none() {
                requested_keys_changed = true;
            }
        }
        if requested_keys_changed {
            state.last_requested_generation = state.last_requested_generation.wrapping_add(1);
        }
        let stale_keys = state
            .last_requested
            .iter()
            .filter(|(_, last_requested)| last_requested.elapsed() >= CACHE_KEY_RETENTION)
            .map(|(key, _)| key.clone())
            .collect::<HashSet<_>>();
        for key in &stale_keys {
            state.last_requested.remove(key);
            state.attempted_at.remove(key);
            state.failed_at.remove(key);
        }
        if !stale_keys.is_empty() {
            state.last_requested_generation = state.last_requested_generation.wrapping_add(1);
        }
        (operations.prune)(&mut state.value, &stale_keys);
        let cached = state.value.clone();
        let all_requested_keys = state.last_requested.keys().cloned().collect::<HashSet<_>>();
        let fresh_keys = successful_cache_keys(&state, &keys);
        let expired_keys = keys
            .iter()
            .filter(|key| {
                (operations.can_refresh)(&state.value, key)
                    && state.attempted_at.get(*key).is_none_or(|last_attempt| {
                        state
                            .cache_ttl
                            .is_some_and(|ttl| last_attempt.elapsed() >= ttl)
                            || state
                                .failed_retry_after
                                .and_then(|retry_after| {
                                    state
                                        .failed_at
                                        .get(*key)
                                        .map(|failed_at| failed_at.elapsed() >= retry_after)
                                })
                                .unwrap_or(false)
                    })
            })
            .cloned()
            .collect::<HashSet<_>>();

        if !expired_keys.is_empty() && !state.refresh_in_flight {
            state.refresh_in_flight = true;
            let generation = state.generation;
            let fetched_keys = (operations.fetched_keys)(&keys, &expired_keys, &all_requested_keys);
            state.refreshing_keys = fetched_keys.clone();
            let key_generations = fetched_keys
                .iter()
                .map(|key| {
                    (
                        key.clone(),
                        state.key_generations.get(key).copied().unwrap_or(0),
                    )
                })
                .collect::<HashMap<_, _>>();
            let cache = Arc::clone(self);
            let previous = cached.clone();
            let expired_keys = expired_keys.clone();
            let all_requested_keys = all_requested_keys.clone();
            let fetch_timeout = fetch_timeout.unwrap_or(self.fetch_timeout);
            let fetch_future = fetch(previous, expired_keys, all_requested_keys);
            tokio::spawn(async move {
                let result = match tokio::time::timeout(fetch_timeout, fetch_future).await {
                    Ok(result) => result,
                    Err(_) => Err(format!("lookup exceeded {fetch_timeout:?}")),
                };
                let mut state = cache.state.lock().await;
                let generation_matches = state.generation == generation;
                let current_keys = if generation_matches {
                    fetched_keys
                        .iter()
                        .filter(|key| {
                            state.key_generations.get(*key).copied().unwrap_or(0)
                                == key_generations.get(*key).copied().unwrap_or(0)
                        })
                        .cloned()
                        .collect::<HashSet<_>>()
                } else {
                    HashSet::new()
                };
                let attempted_at = Instant::now();
                for key in &current_keys {
                    state.attempted_at.insert(key.clone(), attempted_at);
                    if result
                        .as_ref()
                        .is_ok_and(|refresh| !refresh.failed_keys.contains(key))
                    {
                        state.failed_at.remove(key);
                    } else {
                        state.failed_at.insert(key.clone(), attempted_at);
                    }
                }
                match result {
                    Ok(refresh) if generation_matches => {
                        let merge_keys = current_keys
                            .difference(&refresh.failed_keys)
                            .chain(current_keys.intersection(&refresh.merge_failed_keys))
                            .cloned()
                            .collect();
                        (operations.merge)(&mut state.value, refresh.value, &merge_keys);
                        let stale_keys = fetched_keys
                            .difference(&current_keys)
                            .cloned()
                            .collect::<HashSet<_>>();
                        if !stale_keys.is_empty() {
                            (operations.on_discarded_result)(
                                DiscardReason::StaleResult,
                                &stale_keys,
                            );
                        }
                    }
                    Ok(_) => {
                        (operations.on_discarded_result)(DiscardReason::Invalidated, &fetched_keys)
                    }
                    Err(error) => {
                        tracing::warn!(%error, resource, "Failed to refresh agent watch metadata; keeping cached values");
                        (operations.on_discarded_result)(DiscardReason::FetchFailed, &fetched_keys);
                    }
                };
                // Revisions are only needed while this single-flight refresh is running.
                state.key_generations.clear();
                state.refreshing_keys.clear();
                state.refresh_in_flight = false;
                drop(state);
                cache.updates.notify();
            });
        }

        (cached, fresh_keys)
    }
}

pub(super) fn successful_cache_keys<T, K>(state: &CacheState<T, K>, keys: &HashSet<K>) -> HashSet<K>
where
    K: Clone + Eq + Hash,
{
    keys.iter()
        .filter(|key| {
            state.attempted_at.get(*key).is_some_and(|attempted_at| {
                state
                    .cache_ttl
                    .is_none_or(|cache_ttl| attempted_at.elapsed() < cache_ttl)
            }) && !state.failed_at.contains_key(*key)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::fresh(Duration::from_secs(1), false, true)]
    #[case::expired(Duration::from_secs(31), false, false)]
    #[case::failed(Duration::from_secs(1), true, false)]
    fn successful_cache_keys_exclude_expired_and_failed_results(
        #[case] age: Duration,
        #[case] failed: bool,
        #[case] is_successful: bool,
    ) {
        let task_id = "task-sample".to_string();
        let attempted_at = Instant::now() - age;
        let state: CacheState<HashMap<String, Vec<()>>, String> = CacheState {
            value: HashMap::from([(task_id.clone(), Vec::new())]),
            attempted_at: HashMap::from([(task_id.clone(), attempted_at)]),
            failed_at: if failed {
                HashMap::from([(task_id.clone(), attempted_at)])
            } else {
                HashMap::new()
            },
            last_requested: HashMap::new(),
            refresh_in_flight: false,
            refreshing_keys: HashSet::new(),
            cache_ttl: Some(Duration::from_secs(30)),
            failed_retry_after: Some(FAILED_RETRY_INTERVAL),
            last_requested_generation: 0,
            generation: 0,
            key_generations: HashMap::new(),
        };
        let expected = if is_successful {
            HashSet::from([task_id.clone()])
        } else {
            HashSet::new()
        };

        assert_eq!(
            successful_cache_keys(&state, &HashSet::from([task_id])),
            expected,
        );
    }
}
