//! Lookup answers kept for a short while, including "this does not exist".

use std::collections::HashMap;
use std::hash::Hash;
use std::time::Duration;

use serde::Serialize;
use tokio::sync::Mutex;
use tokio::time::Instant;

const TTL: Duration = Duration::from_secs(60);

/// The answer for a set of keys. A key in neither list does not exist.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) struct Lookup<K, V> {
    pub(super) found: Vec<V>,
    /// Keys that could not be answered.
    pub(super) failed: Vec<K>,
}

pub(super) struct AnswerCache<K, V> {
    answers: Mutex<HashMap<K, (Instant, Option<V>)>>,
}

impl<K, V> Default for AnswerCache<K, V> {
    fn default() -> Self {
        Self {
            answers: Mutex::new(HashMap::new()),
        }
    }
}

impl<K: Clone + Eq + Hash, V: Clone> AnswerCache<K, V> {
    /// Answers `keys` from the cache, asking `fetch` for the others when `wait` is set.
    ///
    /// `fetch` maps a key to `None` when it does not exist, and leaves out a key it could not
    /// look up. Only what it returns is kept.
    pub(super) async fn lookup<F>(
        &self,
        keys: &[K],
        wait: bool,
        fetch: impl FnOnce(Vec<K>) -> F,
    ) -> Lookup<K, V>
    where
        F: Future<Output = HashMap<K, Option<V>>>,
    {
        let mut answers = HashMap::new();
        let mut unknown = Vec::new();
        {
            let mut cached = self.answers.lock().await;
            cached.retain(|_, (answered_at, _)| answered_at.elapsed() < TTL);
            for key in keys {
                match cached.get(key) {
                    Some((_, answer)) => {
                        answers.insert(key.clone(), answer.clone());
                    }
                    None => unknown.push(key.clone()),
                }
            }
        }

        if wait && !unknown.is_empty() {
            let fetched = fetch(unknown).await;
            let now = Instant::now();
            self.answers.lock().await.extend(
                fetched
                    .iter()
                    .map(|(key, answer)| (key.clone(), (now, answer.clone()))),
            );
            answers.extend(fetched);
        }

        let mut lookup = Lookup {
            found: Vec::new(),
            failed: Vec::new(),
        };
        for key in keys {
            match answers.get(key) {
                Some(Some(value)) => lookup.found.push(value.clone()),
                Some(None) => {}
                None => lookup.failed.push(key.clone()),
            }
        }
        lookup
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the keys passed to `fetch` along with the answer.
    async fn ask(
        cache: &AnswerCache<u32, String>,
        keys: &[u32],
        wait: bool,
        answers: &[(u32, Option<&str>)],
    ) -> (Vec<u32>, Lookup<u32, String>) {
        let mut asked = Vec::new();
        let lookup = cache
            .lookup(keys, wait, |unknown| {
                asked = unknown;
                std::future::ready(
                    answers
                        .iter()
                        .map(|(key, answer)| (*key, answer.map(str::to_string)))
                        .collect::<HashMap<_, _>>(),
                )
            })
            .await;
        (asked, lookup)
    }

    fn lookup(found: &[&str], failed: &[u32]) -> Lookup<u32, String> {
        Lookup {
            found: found.iter().map(|value| value.to_string()).collect(),
            failed: failed.to_vec(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_found_and_missing_answers_for_a_minute_but_not_failures() {
        let cache = AnswerCache::default();

        let first = ask(&cache, &[1, 2, 3], true, &[(1, Some("one")), (2, None)]).await;
        tokio::time::advance(Duration::from_secs(59)).await;
        let within_a_minute = ask(&cache, &[1, 2, 3], true, &[]).await;
        tokio::time::advance(Duration::from_secs(1)).await;
        let a_minute_later = ask(&cache, &[1, 2, 3], true, &[]).await;

        assert_eq!(
            (first, within_a_minute, a_minute_later),
            (
                (vec![1, 2, 3], lookup(&["one"], &[3])),
                (vec![3], lookup(&["one"], &[3])),
                (vec![1, 2, 3], lookup(&[], &[1, 2, 3])),
            ),
        );
    }

    #[tokio::test]
    async fn answers_only_from_the_cache_without_wait() {
        let cache = AnswerCache::default();

        assert_eq!(
            ask(&cache, &[1], false, &[(1, Some("one"))]).await,
            (Vec::new(), lookup(&[], &[1])),
        );
    }
}
