use crate::commands::agent::types::{Session, SessionPrContext};
use crate::infra::github::{BranchPrQuery, GitHubClient, PrNumberQuery, PrProgressInfo};
use crate::infra::tq::TqGithubLink;
use std::collections::{HashMap, HashSet};

use super::{
    CacheOperations, FETCH_TIMEOUT, PullRequestKey, SessionEnrichmentCache, SessionPullRequestInfo,
    SessionTaskMetadata,
    cache::{merge_pull_request_results, prune_pull_request_results},
    pull_request_can_refresh,
};

impl SessionEnrichmentCache {
    pub(in crate::commands::agent::watch_web) async fn invalidate_pull_request(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) {
        let keys = HashSet::from([PullRequestKey::Number((
            owner.to_string(),
            repo.to_string(),
            number,
        ))]);
        self.invalidate_pull_request_keys(keys).await;
        self.pull_requests.updates.notify();
    }

    pub(super) async fn invalidate_pull_request_keys(&self, keys: HashSet<PullRequestKey>) {
        let pull_request_identities = keys
            .iter()
            .filter_map(|key| match key {
                PullRequestKey::Number((owner, repo, number)) => {
                    Some(normalized_pull_request_key(owner, repo, *number))
                }
                PullRequestKey::Branch(_) => None,
            })
            .collect::<HashSet<_>>();
        let mut state = self.pull_requests.state.lock().await;
        let mut keys_to_invalidate = keys;
        keys_to_invalidate.extend(state.value.iter().filter_map(|(key, cached)| {
            pull_request_key_identity(key, cached.as_ref())
                .filter(|identity| pull_request_identities.contains(identity))
                .map(|_| key.clone())
        }));
        keys_to_invalidate.extend(
            state
                .refreshing_keys
                .iter()
                .chain(state.last_requested.keys())
                .filter(|key| {
                    pull_request_key_identity(key, state.value.get(*key).and_then(Option::as_ref))
                        .is_some_and(|identity| pull_request_identities.contains(&identity))
                })
                .cloned(),
        );
        for key in &keys_to_invalidate {
            super::cache::invalidate_key(&mut state, key);
        }
    }

    pub(in crate::commands::agent::watch_web) async fn pull_requests(
        &self,
        sessions: &[Session],
        task_metadata: &SessionTaskMetadata,
    ) -> HashMap<String, Vec<SessionPullRequestInfo>> {
        self.invalidate_changed_session_pr_branches(sessions).await;

        let task_queries = linked_task_pr_queries(sessions, task_metadata);
        let number_queries = number_pr_queries(sessions, &task_queries);
        let query_keys = pull_request_keys(sessions, &number_queries);
        if query_keys.is_empty() {
            return HashMap::new();
        }

        let fetcher = std::sync::Arc::clone(&self.pull_request_fetcher);
        let cached = self
            .pull_requests
            .get_or_refresh(
                "GitHub",
                query_keys,
                None,
                {
                    let sessions = sessions.to_vec();
                    move |_, refresh_keys| {
                        let (sessions, number_queries) =
                            queries_for_keys(sessions, number_queries, &refresh_keys);
                        fetcher(sessions, number_queries)
                    }
                },
                CacheOperations {
                    merge: merge_pull_request_results,
                    prune: prune_pull_request_results,
                    can_refresh: pull_request_can_refresh,
                    fetched_keys: std::sync::Arc::new(|_, refresh_keys, _| refresh_keys.clone()),
                    on_discarded_result: std::sync::Arc::new(|_, _| {}),
                },
            )
            .await;

        pull_requests_by_session(sessions, task_metadata, &cached)
    }

    /// The pull requests the cache holds for the sessions, without asking GitHub.
    pub(in crate::commands::agent::watch_web) async fn cached_pull_requests(
        &self,
        sessions: &[Session],
        task_metadata: &SessionTaskMetadata,
    ) -> HashMap<String, Vec<SessionPullRequestInfo>> {
        let state = self.pull_requests.state.lock().await;
        pull_requests_by_session(sessions, task_metadata, &state.value)
    }

    /// Like [`Self::pull_requests`], but fetches before returning. Cached values stand in when
    /// the fetch fails, and the cache itself is left alone.
    pub(in crate::commands::agent::watch_web) async fn pull_requests_now(
        &self,
        sessions: &[Session],
        task_metadata: &SessionTaskMetadata,
    ) -> HashMap<String, Vec<SessionPullRequestInfo>> {
        let task_queries = linked_task_pr_queries(sessions, task_metadata);
        let number_queries = number_pr_queries(sessions, &task_queries);
        let mut known = self.pull_requests.state.lock().await.value.clone();
        let keys: HashSet<PullRequestKey> = pull_request_keys(sessions, &number_queries)
            .into_iter()
            .filter(|key| pull_request_can_refresh(&known, key))
            .collect();
        let (sessions_to_fetch, number_queries) =
            queries_for_keys(sessions.to_vec(), number_queries, &keys);
        let fetch = (self.pull_request_fetcher)(sessions_to_fetch, number_queries);
        match tokio::time::timeout(FETCH_TIMEOUT, fetch).await {
            Ok(Ok(fetched)) => known.extend(fetched),
            Ok(Err(error)) => {
                tracing::warn!(%error, "failed to fetch pull requests of referenced sessions")
            }
            Err(_) => tracing::warn!("timed out fetching pull requests of referenced sessions"),
        }
        pull_requests_by_session(sessions, task_metadata, &known)
    }
}

fn pull_requests_by_session(
    sessions: &[Session],
    task_metadata: &SessionTaskMetadata,
    known: &HashMap<PullRequestKey, Option<PrProgressInfo>>,
) -> HashMap<String, Vec<SessionPullRequestInfo>> {
    sessions
        .iter()
        .filter(|session| {
            session.pr_context.is_some()
                || !session.created_pr_urls.is_empty()
                || !linked_task_pr_queries_for_session(session, task_metadata).is_empty()
        })
        .map(|session| {
            let mut seen_pull_requests = HashSet::new();
            let mut pull_requests = Vec::new();
            if let Some(context) = &session.pr_context {
                let key = PullRequestKey::Branch(branch_query(context).key());
                if let Some(pull_request) = known.get(&key).cloned().flatten() {
                    let pull_request_key = normalized_pull_request_key(
                        &context.owner,
                        &context.repo,
                        pull_request.pull_request.number,
                    );
                    if seen_pull_requests.insert(pull_request_key) {
                        pull_requests.push(SessionPullRequestInfo {
                            owner: context.owner.clone(),
                            repo: context.repo.clone(),
                            progress: pull_request,
                            from_cwd_branch: true,
                        });
                    }
                }
            }
            append_numbered_pull_requests(
                submitted_pr_queries(&session.created_pr_urls),
                known,
                &mut seen_pull_requests,
                &mut pull_requests,
            );
            append_numbered_pull_requests(
                linked_task_pr_queries_for_session(session, task_metadata),
                known,
                &mut seen_pull_requests,
                &mut pull_requests,
            );
            (session.session_id.clone(), pull_requests)
        })
        .collect()
}

fn append_numbered_pull_requests(
    queries: impl IntoIterator<Item = PrNumberQuery>,
    cached: &HashMap<PullRequestKey, Option<PrProgressInfo>>,
    seen_pull_requests: &mut HashSet<(String, String, u64)>,
    pull_requests: &mut Vec<SessionPullRequestInfo>,
) {
    for query in queries {
        let Some(pull_request) = cached
            .get(&PullRequestKey::Number(query.key()))
            .cloned()
            .flatten()
        else {
            continue;
        };
        if seen_pull_requests.insert(normalized_pull_request_key(
            &query.owner,
            &query.repo,
            query.number,
        )) {
            pull_requests.push(SessionPullRequestInfo {
                owner: query.owner,
                repo: query.repo,
                progress: pull_request,
                from_cwd_branch: false,
            });
        }
    }
}

/// GitHub ignores the case of owners and repositories.
pub(in crate::commands::agent::watch_web) fn normalized_pull_request_key(
    owner: &str,
    repo: &str,
    number: u64,
) -> (String, String, u64) {
    (
        owner.to_ascii_lowercase(),
        repo.to_ascii_lowercase(),
        number,
    )
}

pub(super) fn pull_request_key_identity(
    key: &PullRequestKey,
    progress: Option<&PrProgressInfo>,
) -> Option<(String, String, u64)> {
    match key {
        PullRequestKey::Number((owner, repo, number)) => {
            Some(normalized_pull_request_key(owner, repo, *number))
        }
        PullRequestKey::Branch((owner, repo, _)) => progress
            .map(|progress| normalized_pull_request_key(owner, repo, progress.pull_request.number)),
    }
}

fn pull_request_keys(
    sessions: &[Session],
    number_queries: &[PrNumberQuery],
) -> HashSet<PullRequestKey> {
    let mut keys = branch_pr_queries(sessions)
        .into_iter()
        .map(|query| PullRequestKey::Branch(query.key()))
        .collect::<HashSet<_>>();
    keys.extend(
        number_queries
            .iter()
            .map(|query| PullRequestKey::Number(query.key())),
    );
    keys
}

/// Narrows the inputs of the pull request fetcher to the ones behind `keys`.
fn queries_for_keys(
    sessions: Vec<Session>,
    number_queries: Vec<PrNumberQuery>,
    keys: &HashSet<PullRequestKey>,
) -> (Vec<Session>, Vec<PrNumberQuery>) {
    let sessions = sessions
        .into_iter()
        .filter(|session| {
            session.pr_context.as_ref().is_some_and(|context| {
                keys.contains(&PullRequestKey::Branch(branch_query(context).key()))
            })
        })
        .collect();
    let number_queries = number_queries
        .into_iter()
        .filter(|query| keys.contains(&PullRequestKey::Number(query.key())))
        .collect();
    (sessions, number_queries)
}

fn number_pr_queries(sessions: &[Session], task_queries: &[PrNumberQuery]) -> Vec<PrNumberQuery> {
    let mut queries = submitted_pr_queries_for_sessions(sessions);
    let mut seen = queries
        .iter()
        .map(PrNumberQuery::key)
        .collect::<HashSet<_>>();
    for query in task_queries {
        if seen.insert(query.key()) {
            queries.push(query.clone());
        }
    }
    queries
}

fn linked_task_pr_queries(
    sessions: &[Session],
    task_metadata: &SessionTaskMetadata,
) -> Vec<PrNumberQuery> {
    let mut queries = Vec::new();
    let mut seen = HashSet::new();
    for session in sessions {
        for query in linked_task_pr_queries_for_session(session, task_metadata) {
            if seen.insert(query.key()) {
                queries.push(query);
            }
        }
    }
    queries
}

fn linked_task_pr_queries_for_session(
    session: &Session,
    task_metadata: &SessionTaskMetadata,
) -> Vec<PrNumberQuery> {
    let mut seen = HashSet::new();
    task_metadata
        .links
        .get(&session.session_id)
        .into_iter()
        .flatten()
        .filter(|task| !task_is_linked_to_ancestor(session, &task.task_id, task_metadata))
        .filter_map(|task| task_metadata.github_links.get(&task.task_id))
        .flatten()
        .filter_map(task_pr_query)
        .filter(|query| seen.insert(query.key()))
        .collect()
}

fn task_is_linked_to_ancestor(
    session: &Session,
    task_id: &str,
    task_metadata: &SessionTaskMetadata,
) -> bool {
    session
        .ancestor_session_ids
        .iter()
        .any(|ancestor_session_id| {
            task_metadata
                .links
                .get(ancestor_session_id)
                .is_some_and(|ancestor_tasks| {
                    ancestor_tasks
                        .iter()
                        .any(|ancestor_task| ancestor_task.task_id == task_id)
                })
        })
}

pub(super) fn task_pull_request_keys(
    task_ids: &HashSet<String>,
    task_metadata: &SessionTaskMetadata,
) -> HashSet<PullRequestKey> {
    task_ids
        .iter()
        .filter_map(|task_id| task_metadata.github_links.get(task_id))
        .flatten()
        .filter_map(task_pr_query)
        .map(|query| PullRequestKey::Number(query.key()))
        .collect()
}

fn task_pr_query(link: &TqGithubLink) -> Option<PrNumberQuery> {
    match link.kind.as_deref() {
        Some("pull_request") => match (&link.owner, &link.repo, link.number) {
            (Some(owner), Some(repo), Some(number))
                if !owner.is_empty() && !repo.is_empty() && number > 0 =>
            {
                Some(PrNumberQuery {
                    owner: owner.clone(),
                    repo: repo.clone(),
                    number,
                })
            }
            _ => link.url.as_deref().and_then(PrNumberQuery::from_github_url),
        },
        Some(_) => None,
        None => link.url.as_deref().and_then(PrNumberQuery::from_github_url),
    }
}

fn branch_pr_queries(sessions: &[Session]) -> Vec<BranchPrQuery> {
    let mut queries = Vec::new();
    let mut seen = HashSet::new();
    for session in sessions {
        if let Some(context) = &session.pr_context {
            let query = branch_query(context);
            if seen.insert(query.key()) {
                queries.push(query);
            }
        }
    }
    queries
}

fn branch_query(context: &SessionPrContext) -> BranchPrQuery {
    BranchPrQuery {
        owner: context.owner.clone(),
        repo: context.repo.clone(),
        branch: context.branch.clone(),
    }
}

pub(super) fn submitted_pr_queries_for_sessions(sessions: &[Session]) -> Vec<PrNumberQuery> {
    let mut queries = Vec::new();
    let mut seen = HashSet::new();
    for session in sessions {
        for query in submitted_pr_queries(&session.created_pr_urls) {
            if seen.insert(query.key()) {
                queries.push(query);
            }
        }
    }
    queries
}

fn submitted_pr_queries(urls: &[String]) -> Vec<PrNumberQuery> {
    let mut seen = HashSet::new();
    urls.iter()
        .filter_map(|url| PrNumberQuery::from_github_url(url))
        .filter(|query| seen.insert(query.key()))
        .collect()
}

pub(super) async fn fetch_pull_requests(
    sessions: &[Session],
    number_queries: &[PrNumberQuery],
) -> Result<HashMap<PullRequestKey, Option<PrProgressInfo>>, String> {
    let branch_queries = branch_pr_queries(sessions);
    if branch_queries.is_empty() && number_queries.is_empty() {
        return Ok(HashMap::new());
    }

    let client = tokio::task::spawn_blocking(GitHubClient::get)
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    let (branch_prs, number_prs) = tokio::try_join!(
        client.get_pr_progress_for_branches_batch(&branch_queries),
        client.get_pr_progress_for_numbers_batch(number_queries),
    )
    .map_err(|error| error.to_string())?;

    let mut prs = branch_prs
        .into_iter()
        .map(|(key, value)| (PullRequestKey::Branch(key), value))
        .collect::<HashMap<_, _>>();
    prs.extend(
        number_prs
            .into_iter()
            .map(|(key, value)| (PullRequestKey::Number(key), value)),
    );

    Ok(prs)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{
        PullRequestFetcherHarness, branch_key, cache_with_fetchers, metadata,
        pull_request_fetcher_harness, pull_request_progress, session_pull_request_info,
        session_with_branch, wait_for_refresh_with_timeout,
    };
    use super::super::{
        EnrichmentUpdates, FETCH_TIMEOUT, PullRequestFetcher, SessionTaskMetadata,
        TaskMetadataFetcher,
    };
    use crate::commands::agent::watch_web::session_enrichment::SessionEnrichmentCache;
    use crate::infra::github::PrState;
    use rstest::rstest;
    use std::collections::{HashMap, HashSet};
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    #[rstest]
    #[tokio::test]
    async fn a_cached_lookup_asks_nothing_of_github(
        pull_request_fetcher_harness: PullRequestFetcherHarness,
    ) {
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|session_ids, _, _| Box::pin(async move { Ok(metadata(session_ids)) }));
        let cache = cache_with_fetchers(
            EnrichmentUpdates::new(),
            FETCH_TIMEOUT,
            task_fetcher,
            pull_request_fetcher_harness.fetcher,
        );
        cache.tq.state.lock().await.value = metadata(HashSet::from(["session-a".to_string()]));
        cache.pull_requests.state.lock().await.value = HashMap::from([(
            branch_key("feature/example"),
            Some(pull_request_progress(11, PrState::Open)),
        )]);
        let sessions = [session_with_branch("session-a")];

        let task_metadata = cache.cached_task_metadata().await;
        let pull_requests = cache.cached_pull_requests(&sessions, &task_metadata).await;
        let fetch_count = pull_request_fetcher_harness.calls.load(Ordering::SeqCst);

        assert_eq!(
            (task_metadata, pull_requests, fetch_count),
            (
                metadata(HashSet::from(["session-a".to_string()])),
                HashMap::from([(
                    "session-a".to_string(),
                    vec![session_pull_request_info(11, PrState::Open, true)],
                )]),
                0,
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn a_failed_lookup_answers_with_what_is_cached() {
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, _, _| Box::pin(async { Err("sample failure".to_string()) }));
        let pull_request_fetcher: PullRequestFetcher =
            Arc::new(|_, _| Box::pin(async { Err("sample failure".to_string()) }));
        let cache = cache_with_fetchers(
            EnrichmentUpdates::new(),
            FETCH_TIMEOUT,
            task_fetcher,
            pull_request_fetcher,
        );
        cache.tq.state.lock().await.value = metadata(HashSet::from(["session-a".to_string()]));
        cache.pull_requests.state.lock().await.value = HashMap::from([(
            branch_key("feature/example"),
            Some(pull_request_progress(11, PrState::Open)),
        )]);
        let sessions = [session_with_branch("session-a")];

        let task_metadata = cache.task_metadata_now(&sessions).await;
        let pull_requests = cache.pull_requests_now(&sessions, &task_metadata).await;

        assert_eq!(
            (task_metadata, pull_requests),
            (
                metadata(HashSet::from(["session-a".to_string()])),
                HashMap::from([(
                    "session-a".to_string(),
                    vec![session_pull_request_info(11, PrState::Open, true)],
                )]),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn a_lookup_does_not_ask_again_about_a_completed_pull_request(
        pull_request_fetcher_harness: PullRequestFetcherHarness,
    ) {
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|session_ids, _, _| Box::pin(async move { Ok(metadata(session_ids)) }));
        let cache = cache_with_fetchers(
            EnrichmentUpdates::new(),
            FETCH_TIMEOUT,
            task_fetcher,
            pull_request_fetcher_harness.fetcher,
        );
        cache.pull_requests.state.lock().await.value = HashMap::from([(
            branch_key("feature/example"),
            Some(pull_request_progress(12, PrState::Merged)),
        )]);

        let pull_requests = cache
            .pull_requests_now(
                &[session_with_branch("session-a")],
                &SessionTaskMetadata::default(),
            )
            .await;
        let fetched_scopes = pull_request_fetcher_harness
            .fetched_scopes
            .lock()
            .unwrap()
            .clone();

        assert_eq!(
            (pull_requests, fetched_scopes),
            (
                HashMap::from([(
                    "session-a".to_string(),
                    vec![session_pull_request_info(12, PrState::Merged, true)],
                )]),
                vec![(HashSet::new(), HashSet::new())],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn an_uncached_session_gets_tasks_and_pull_requests_without_waiting_for_a_refresh(
        pull_request_fetcher_harness: PullRequestFetcherHarness,
    ) {
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|session_ids, _, _| Box::pin(async move { Ok(metadata(session_ids)) }));
        let cache = cache_with_fetchers(
            EnrichmentUpdates::new(),
            FETCH_TIMEOUT,
            task_fetcher,
            pull_request_fetcher_harness.fetcher,
        );
        let sessions = [session_with_branch("session-a")];

        let task_metadata = cache.task_metadata_now(&sessions).await;
        let pull_requests = cache.pull_requests_now(&sessions, &task_metadata).await;

        assert_eq!(
            (task_metadata, pull_requests),
            (
                metadata(HashSet::from(["session-a".to_string()])),
                HashMap::from([(
                    "session-a".to_string(),
                    vec![session_pull_request_info(11, PrState::Open, true)],
                )]),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn merged_pull_request_invalidation_refreshes_matching_branch_and_number_keys(
        pull_request_fetcher_harness: PullRequestFetcherHarness,
    ) {
        let PullRequestFetcherHarness {
            fetcher: pull_request_fetcher,
            calls,
            fetched_scopes,
        } = pull_request_fetcher_harness;
        let task_fetcher: TaskMetadataFetcher =
            Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
        let updates = EnrichmentUpdates::new();
        let mut receiver = updates.subscribe();
        let cache: SessionEnrichmentCache =
            cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, pull_request_fetcher);
        let mut session = session_with_branch("session-a");
        let context = session.pr_context.as_mut().unwrap();
        context.owner = "example-owner".to_string();
        context.repo = "example-repository".to_string();
        session.created_pr_urls = vec![
            "https://github.com/example-owner/example-repository/pull/11".to_string(),
            "https://github.com/example-owner/example-repository/pull/12".to_string(),
        ];
        let metadata = SessionTaskMetadata::default();

        let _ = cache
            .pull_requests(std::slice::from_ref(&session), &metadata)
            .await;
        wait_for_refresh_with_timeout(&mut receiver, std::time::Duration::from_secs(5)).await;
        let initially_open = cache
            .pull_requests(std::slice::from_ref(&session), &metadata)
            .await;
        cache
            .invalidate_pull_request("EXAMPLE-OWNER", "EXAMPLE-REPOSITORY", 11)
            .await;
        let _ = receiver.changed().await;
        let _ = cache
            .pull_requests(std::slice::from_ref(&session), &metadata)
            .await;
        wait_for_refresh_with_timeout(&mut receiver, std::time::Duration::from_secs(5)).await;
        let refreshed = cache
            .pull_requests(std::slice::from_ref(&session), &metadata)
            .await;

        assert_eq!(
            (
                initially_open,
                refreshed,
                fetched_scopes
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
                HashMap::from([(
                    "session-a".to_string(),
                    vec![
                        session_pull_request_info(11, PrState::Merged, true),
                        session_pull_request_info(12, PrState::Open, false),
                    ],
                )]),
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
}
