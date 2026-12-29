//! Keeps the open pull requests that living sessions created up to date while a
//! screen is connected. CI results, conflicts, and merges made elsewhere reach
//! this process through no event.

use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;

use super::task_pull_requests::{
    normalized_pull_request_key, pull_request_key_identity, submitted_pr_queries_for_sessions,
};
use super::{CacheState, PullRequestKey, SessionEnrichmentCache, pull_request_can_refresh};
use crate::commands::agent::types::Session;
use crate::infra::github::{PrMergeableState, PrProgressInfo, PrState};

const REFRESH_INTERVAL: Duration = Duration::from_secs(60);

type PullRequests = HashMap<PullRequestKey, Option<PrProgressInfo>>;

impl SessionEnrichmentCache {
    pub(in crate::commands::agent::watch_web) async fn poll_open_pull_requests<L, S>(
        self,
        load_sessions: L,
        mut shutdown: watch::Receiver<bool>,
    ) where
        L: Fn() -> anyhow::Result<Vec<S>> + Clone + Send + 'static,
        S: Borrow<Session> + Send + 'static,
    {
        let updates = self.pull_requests.updates.clone();
        let mut refreshed_at: Option<Instant> = None;
        while !*shutdown.borrow() {
            if updates.is_watched()
                && refreshed_at.is_none_or(|at| at.elapsed() >= REFRESH_INTERVAL)
            {
                refreshed_at = Some(Instant::now());
                match tokio::task::spawn_blocking(load_sessions.clone()).await {
                    Ok(Ok(sessions)) => self.refresh_open_pull_requests(&sessions).await,
                    Ok(Err(error)) => {
                        tracing::warn!(%error, "failed to load sessions to refresh pull requests")
                    }
                    Err(error) => {
                        tracing::warn!(%error, "failed to join the session load")
                    }
                }
            }
            let next = refreshed_at.map_or_else(Instant::now, |at| at + REFRESH_INTERVAL);
            // GitHub sends this process no event for these changes, so it has to ask.
            // ast-grep-ignore: no-polling-timer
            tokio::select! {
                _ = shutdown.changed() => break,
                () = updates.connected() => {}
                () = tokio::time::sleep_until(next), if updates.is_watched() => {}
            }
        }
    }

    /// Refetches the pull requests that the living ones of `sessions` created,
    /// except those known to be merged or closed. Screens are told only when a
    /// cached value changes.
    async fn refresh_open_pull_requests<S: Borrow<Session>>(&self, sessions: &[S]) {
        let living = sessions
            .iter()
            .map(|session| session.borrow())
            .filter(|session| session.is_living())
            .cloned()
            .collect::<Vec<_>>();
        let (queries, generation) = {
            let mut state = self.pull_requests.state.lock().await;
            state.invalidated_since_poll.clear();
            let mut queries = submitted_pr_queries_for_sessions(&living);
            queries.retain(|query| {
                let identity = normalized_pull_request_key(&query.owner, &query.repo, query.number);
                !is_completed(&state.value, &identity)
            });
            (queries, state.generation)
        };
        if queries.is_empty() {
            return;
        }

        let fetch_timeout = self.pull_requests.fetch_timeout;
        let fetch = (self.pull_request_fetcher)(Vec::new(), queries.clone());
        let fetched = match tokio::time::timeout(fetch_timeout, fetch).await {
            Ok(Ok(fetched)) => fetched,
            Ok(Err(error)) => {
                tracing::warn!(%error, "failed to refresh open pull requests");
                return;
            }
            Err(_) => {
                tracing::warn!("timed out refreshing open pull requests");
                return;
            }
        };

        let mut state = self.pull_requests.state.lock().await;
        if state.generation != generation {
            return;
        }
        // The answer may predate whatever invalidated these.
        let invalidated = state
            .invalidated_since_poll
            .iter()
            .filter_map(|key| {
                pull_request_key_identity(key, state.value.get(key).and_then(Option::as_ref))
            })
            .collect::<HashSet<_>>();
        let now = Instant::now();
        let mut changed = false;
        for query in queries {
            let identity = normalized_pull_request_key(&query.owner, &query.repo, query.number);
            let number_key = PullRequestKey::Number(query.key());
            // A lookup that found nothing keeps the cached value.
            let Some(Some(progress)) = fetched.get(&number_key) else {
                continue;
            };
            if invalidated.contains(&identity) {
                continue;
            }
            let mut keys = keys_holding(&state.value, &identity)
                .cloned()
                .collect::<HashSet<_>>();
            keys.insert(number_key.clone());
            let mut progress = progress.clone();
            if progress.pull_request.state == PrState::Open
                && progress.mergeable == Some(PrMergeableState::Unknown)
                && let Some(mergeable) = last_mergeability(&state, &keys, &progress)
            {
                progress.mergeable = Some(mergeable);
                // `ready_to_merge_since` was computed from `UNKNOWN`, which does not rule out merging.
                if mergeable == PrMergeableState::Conflicting {
                    progress.ready_to_merge_since = None;
                }
            }
            for key in keys {
                let previous = state.value.insert(key, Some(progress.clone()));
                changed |= previous.flatten().as_ref() != Some(&progress);
            }
            // Only the number was asked, so a branch key keeps its pending lookup of
            // which pull request the branch has.
            state.failed_at.remove(&number_key);
            state.attempted_at.insert(number_key.clone(), now);
            // Only requested keys are ever pruned.
            state.last_requested.entry(number_key).or_insert(now);
        }
        drop(state);
        if changed {
            self.pull_requests.updates.notify();
        }
    }
}

/// The mergeability last judged for the head of `fetched`. GitHub answers
/// `UNKNOWN` after the base branch moves, until it has recomputed.
fn last_mergeability(
    state: &CacheState<PullRequests, PullRequestKey>,
    keys: &HashSet<PullRequestKey>,
    fetched: &PrProgressInfo,
) -> Option<PrMergeableState> {
    keys.iter()
        .filter_map(|key| Some((key, state.value.get(key)?.as_ref()?)))
        .filter(|(_, held)| {
            held.head_sha == fetched.head_sha
                && matches!(
                    held.mergeable,
                    Some(PrMergeableState::Mergeable | PrMergeableState::Conflicting)
                )
        })
        // The most recently looked up key has the newest judgment.
        .max_by_key(|(key, _)| state.attempted_at.get(key))
        .and_then(|(_, held)| held.mergeable)
}

/// The keys whose cached value is the pull request `identity`.
fn keys_holding<'a>(
    cached: &'a PullRequests,
    identity: &'a (String, String, u64),
) -> impl Iterator<Item = &'a PullRequestKey> {
    cached
        .iter()
        .filter(move |(key, value)| {
            value.is_some()
                && pull_request_key_identity(key, value.as_ref()).as_ref() == Some(identity)
        })
        .map(|(key, _)| key)
}

/// A key left open by an older lookup does not count as completed, so that the
/// next refresh brings it up to date.
fn is_completed(cached: &PullRequests, identity: &(String, String, u64)) -> bool {
    let mut keys = keys_holding(cached, identity).peekable();
    keys.peek().is_some() && keys.all(|key| !pull_request_can_refresh(cached, key))
}

#[cfg(test)]
mod tests;
