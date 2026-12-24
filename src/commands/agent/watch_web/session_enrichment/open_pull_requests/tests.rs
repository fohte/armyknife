use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rstest::rstest;
use tokio::sync::{Notify, watch};
use tokio::time::Instant;

use super::super::test_support::{
    PullRequestFetcherHarness, branch_key, cache_with_fetchers, pull_request_fetcher_harness,
    pull_request_progress, session, session_with_branch, wait_for_refresh,
};
use super::super::{
    EnrichmentUpdates, FETCH_TIMEOUT, PullRequestFetcher, PullRequestKey, SessionEnrichmentCache,
    SessionTaskMetadata, TaskMetadataFetcher,
};
use super::PullRequests;
use crate::commands::agent::types::{Session, SessionStatus};
use crate::infra::github::{PrCiState, PrMergeableState, PrProgressInfo, PrState};

fn cache(updates: EnrichmentUpdates, fetcher: PullRequestFetcher) -> SessionEnrichmentCache {
    let task_fetcher: TaskMetadataFetcher =
        Arc::new(|_, previous, _| Box::pin(async move { Ok(previous) }));
    cache_with_fetchers(updates, FETCH_TIMEOUT, task_fetcher, fetcher)
}

fn creator(session_id: &str, numbers: &[u64]) -> Session {
    let mut session = session(session_id, None);
    session.created_pr_urls = numbers
        .iter()
        .map(|number| format!("https://github.com/example-owner/example-repository/pull/{number}"))
        .collect();
    session
}

fn number_key(number: u64) -> PullRequestKey {
    PullRequestKey::Number((
        "example-owner".to_string(),
        "example-repository".to_string(),
        number,
    ))
}

fn cached(entries: &[(PullRequestKey, u64, PrState)]) -> PullRequests {
    entries
        .iter()
        .map(|(key, number, state)| {
            (
                key.clone(),
                Some(pull_request_progress(*number, state.clone())),
            )
        })
        .collect()
}

async fn seed(cache: &SessionEnrichmentCache, value: PullRequests) {
    cache.pull_requests.state.lock().await.value = value;
}

async fn value(cache: &SessionEnrichmentCache) -> PullRequests {
    cache.pull_requests.state.lock().await.value.clone()
}

#[rstest]
#[tokio::test]
async fn only_open_pull_requests_created_by_living_sessions_are_fetched(
    pull_request_fetcher_harness: PullRequestFetcherHarness,
) {
    let cache = cache(
        EnrichmentUpdates::new(),
        pull_request_fetcher_harness.fetcher,
    );
    seed(
        &cache,
        cached(&[
            (number_key(12), 12, PrState::Merged),
            (branch_key("feature/closed"), 13, PrState::Closed),
        ]),
    )
    .await;
    let mut ended = creator("session-ended", &[14]);
    ended.status = SessionStatus::Ended;
    let sessions = [
        creator("session-a", &[11, 12, 13]),
        ended,
        session_with_branch("session-branch-only"),
    ];

    cache.refresh_open_pull_requests(&sessions).await;
    cache.refresh_open_pull_requests(&sessions[1..]).await;

    assert_eq!(
        *pull_request_fetcher_harness.fetched_scopes.lock().unwrap(),
        vec![(
            HashSet::new(),
            HashSet::from([(
                "example-owner".to_string(),
                "example-repository".to_string(),
                11,
            )]),
        )],
    );
}

#[rstest]
#[tokio::test]
async fn every_key_gets_the_new_state_and_screens_hear_only_of_changes(
    pull_request_fetcher_harness: PullRequestFetcherHarness,
) {
    let updates = EnrichmentUpdates::new();
    let mut receiver = updates.subscribe();
    let cache = cache(updates, pull_request_fetcher_harness.fetcher);
    let both_keys = |state: PrState| {
        cached(&[
            (number_key(11), 11, state.clone()),
            (branch_key("feature/example"), 11, state),
        ])
    };
    seed(&cache, both_keys(PrState::Open)).await;
    let sessions = [creator("session-a", &[11])];

    let mut observed = Vec::new();
    // The harness answers open first and merged afterwards.
    for _ in 0..3 {
        cache.refresh_open_pull_requests(&sessions).await;
        let notified = receiver.has_changed().unwrap();
        receiver.mark_unchanged();
        observed.push((value(&cache).await, notified));
    }

    assert_eq!(
        (
            observed,
            pull_request_fetcher_harness.calls.load(Ordering::SeqCst),
        ),
        (
            vec![
                (both_keys(PrState::Open), false),
                (both_keys(PrState::Merged), true),
                (both_keys(PrState::Merged), false),
            ],
            2,
        ),
    );
}

#[rstest]
#[case::invalidated_before_the_refresh(PrState::Open, true)]
#[case::only_one_key_left_open(PrState::Merged, false)]
#[tokio::test]
async fn a_refresh_brings_every_key_up_to_date(
    #[case] number_state: PrState,
    #[case] invalidate: bool,
) {
    let fetcher: PullRequestFetcher =
        Arc::new(|_, _| Box::pin(async { Ok(cached(&[(number_key(11), 11, PrState::Merged)])) }));
    let cache = cache(EnrichmentUpdates::new(), fetcher);
    seed(
        &cache,
        cached(&[
            (number_key(11), 11, number_state),
            (branch_key("feature/example"), 11, PrState::Open),
        ]),
    )
    .await;
    if invalidate {
        cache
            .invalidate_pull_request("example-owner", "example-repository", 11)
            .await;
    }

    cache
        .refresh_open_pull_requests(&[creator("session-a", &[11])])
        .await;

    assert_eq!(
        value(&cache).await,
        cached(&[
            (number_key(11), 11, PrState::Merged),
            (branch_key("feature/example"), 11, PrState::Merged),
        ]),
    );
}

fn judged(head: &str, mergeable: PrMergeableState) -> PrProgressInfo {
    PrProgressInfo {
        head_sha: Some(head.to_string()),
        mergeable: Some(mergeable),
        ..pull_request_progress(11, PrState::Open)
    }
}

#[rstest]
#[case::same_head_keeps_the_judgment(
    PrMergeableState::Conflicting,
    PrMergeableState::Conflicting,
    judged("sample-head", PrMergeableState::Unknown),
    judged("sample-head", PrMergeableState::Conflicting),
    false
)]
#[case::one_key_holds_the_judgment(
    PrMergeableState::Unknown,
    PrMergeableState::Conflicting,
    judged("sample-head", PrMergeableState::Unknown),
    judged("sample-head", PrMergeableState::Conflicting),
    true
)]
#[case::other_values_are_new(
    PrMergeableState::Conflicting,
    PrMergeableState::Conflicting,
    PrProgressInfo {
        ci_state: PrCiState::Failed,
        ..judged("sample-head", PrMergeableState::Unknown)
    },
    PrProgressInfo {
        ci_state: PrCiState::Failed,
        ..judged("sample-head", PrMergeableState::Conflicting)
    },
    true
)]
#[case::a_kept_conflict_is_not_ready_to_merge(
    PrMergeableState::Conflicting,
    PrMergeableState::Conflicting,
    PrProgressInfo {
        ready_to_merge_since: chrono::DateTime::from_timestamp(0, 0),
        ..judged("sample-head", PrMergeableState::Unknown)
    },
    judged("sample-head", PrMergeableState::Conflicting),
    false
)]
#[case::a_kept_mergeable_stays_ready_to_merge(
    PrMergeableState::Mergeable,
    PrMergeableState::Mergeable,
    PrProgressInfo {
        ready_to_merge_since: chrono::DateTime::from_timestamp(0, 0),
        ..judged("sample-head", PrMergeableState::Unknown)
    },
    PrProgressInfo {
        ready_to_merge_since: chrono::DateTime::from_timestamp(0, 0),
        ..judged("sample-head", PrMergeableState::Mergeable)
    },
    true
)]
#[case::new_head(
    PrMergeableState::Conflicting,
    PrMergeableState::Conflicting,
    judged("next-head", PrMergeableState::Unknown),
    judged("next-head", PrMergeableState::Unknown),
    true
)]
#[case::merged(
    PrMergeableState::Conflicting,
    PrMergeableState::Conflicting,
    PrProgressInfo {
        pull_request: pull_request_progress(11, PrState::Merged).pull_request,
        ..judged("sample-head", PrMergeableState::Unknown)
    },
    PrProgressInfo {
        pull_request: pull_request_progress(11, PrState::Merged).pull_request,
        ..judged("sample-head", PrMergeableState::Unknown)
    },
    true
)]
#[case::never_judged(
    PrMergeableState::Unknown,
    PrMergeableState::Unknown,
    judged("sample-head", PrMergeableState::Unknown),
    judged("sample-head", PrMergeableState::Unknown),
    false
)]
#[tokio::test]
async fn an_unknown_mergeability_does_not_replace_the_judgment_of_the_same_head(
    #[case] number_held: PrMergeableState,
    #[case] branch_held: PrMergeableState,
    #[case] fetched: PrProgressInfo,
    #[case] expected: PrProgressInfo,
    #[case] notified: bool,
) {
    let fetcher: PullRequestFetcher = Arc::new(move |_, _| {
        let fetched = fetched.clone();
        Box::pin(async move { Ok(HashMap::from([(number_key(11), Some(fetched))])) })
    });
    let updates = EnrichmentUpdates::new();
    let receiver = updates.subscribe();
    let cache = cache(updates, fetcher);
    seed(
        &cache,
        HashMap::from([
            (number_key(11), Some(judged("sample-head", number_held))),
            (
                branch_key("feature/example"),
                Some(judged("sample-head", branch_held)),
            ),
        ]),
    )
    .await;

    cache
        .refresh_open_pull_requests(&[creator("session-a", &[11])])
        .await;

    assert_eq!(
        (value(&cache).await, receiver.has_changed().unwrap()),
        (
            HashMap::from([
                (number_key(11), Some(expected.clone())),
                (branch_key("feature/example"), Some(expected)),
            ]),
            notified,
        ),
    );
}

#[tokio::test]
async fn a_branch_invalidated_before_a_refresh_is_still_looked_up_by_the_next_list() {
    let scopes = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&scopes);
    let fetcher: PullRequestFetcher = Arc::new(move |sessions, queries| {
        let branches = sessions
            .iter()
            .filter_map(|session| session.pr_context.as_ref())
            .map(|context| context.branch.clone())
            .collect::<Vec<_>>();
        let numbers = queries.iter().map(|query| query.number).collect::<Vec<_>>();
        let fetched = branches
            .iter()
            .map(|branch| branch_key(branch))
            .chain(numbers.iter().map(|number| number_key(*number)))
            .map(|key| (key, Some(pull_request_progress(11, PrState::Open))))
            .collect::<HashMap<_, _>>();
        recorded.lock().unwrap().push((branches, numbers));
        Box::pin(async move { Ok(fetched) })
    });
    let updates = EnrichmentUpdates::new();
    let mut receiver = updates.subscribe();
    let cache = cache(updates, fetcher);
    let mut session = session_with_branch("session-a");
    session.created_pr_urls = creator("session-a", &[11]).created_pr_urls;
    let sessions = [session];
    let task_metadata = SessionTaskMetadata::default();

    cache.pull_requests(&sessions, &task_metadata).await;
    wait_for_refresh(&mut receiver).await;
    cache
        .invalidate_pull_request("example-owner", "example-repository", 11)
        .await;
    cache.refresh_open_pull_requests(&sessions).await;
    receiver.mark_unchanged();
    cache.pull_requests(&sessions, &task_metadata).await;
    wait_for_refresh(&mut receiver).await;

    let branches = vec!["feature/example".to_string()];
    assert_eq!(
        *scopes.lock().unwrap(),
        vec![
            (branches.clone(), vec![11]),
            (Vec::new(), vec![11]),
            (branches, Vec::new()),
        ],
    );
}

#[rstest]
#[case::number_key_newer(number_key(11), branch_key("feature/example"))]
#[case::branch_key_newer(branch_key("feature/example"), number_key(11))]
#[tokio::test]
async fn an_unknown_mergeability_keeps_the_newest_of_differing_judgments(
    #[case] newer: PullRequestKey,
    #[case] older: PullRequestKey,
) {
    let fetcher: PullRequestFetcher = Arc::new(|_, _| {
        Box::pin(async {
            Ok(HashMap::from([(
                number_key(11),
                Some(judged("sample-head", PrMergeableState::Unknown)),
            )]))
        })
    });
    let cache = cache(EnrichmentUpdates::new(), fetcher);
    let now = Instant::now();
    {
        let mut state = cache.pull_requests.state.lock().await;
        for (key, mergeable, attempted_at) in [
            (older, PrMergeableState::Mergeable, now),
            (
                newer,
                PrMergeableState::Conflicting,
                now + Duration::from_secs(1),
            ),
        ] {
            state
                .value
                .insert(key.clone(), Some(judged("sample-head", mergeable)));
            state.attempted_at.insert(key, attempted_at);
        }
    }

    cache
        .refresh_open_pull_requests(&[creator("session-a", &[11])])
        .await;

    let expected = Some(judged("sample-head", PrMergeableState::Conflicting));
    assert_eq!(
        value(&cache).await,
        HashMap::from([
            (number_key(11), expected.clone()),
            (branch_key("feature/example"), expected),
        ]),
    );
}

#[derive(Clone, Copy)]
enum Failure {
    Error,
    Timeout,
    NotFound,
}

#[rstest]
#[case::error(Failure::Error)]
#[case::timeout(Failure::Timeout)]
#[case::not_found(Failure::NotFound)]
#[tokio::test(start_paused = true)]
async fn a_failed_refresh_keeps_the_value_and_is_retried(#[case] failure: Failure) {
    let calls = Arc::new(AtomicUsize::new(0));
    let fetcher: PullRequestFetcher = Arc::new(move |_, _| {
        let call = calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            match (call, failure) {
                (0, Failure::Error) => Err("sample failure".to_string()),
                (0, Failure::Timeout) => std::future::pending().await,
                (0, Failure::NotFound) => Ok(HashMap::from([(number_key(11), None)])),
                _ => Ok(cached(&[(number_key(11), 11, PrState::Merged)])),
            }
        })
    });
    let updates = EnrichmentUpdates::new();
    let receiver = updates.subscribe();
    let cache = cache(updates, fetcher);
    seed(&cache, cached(&[(number_key(11), 11, PrState::Open)])).await;
    let sessions = [creator("session-a", &[11])];

    cache.refresh_open_pull_requests(&sessions).await;
    let after_failure = (value(&cache).await, receiver.has_changed().unwrap());
    cache.refresh_open_pull_requests(&sessions).await;
    let after_retry = (value(&cache).await, receiver.has_changed().unwrap());

    assert_eq!(
        (after_failure, after_retry),
        (
            (cached(&[(number_key(11), 11, PrState::Open)]), false),
            (cached(&[(number_key(11), 11, PrState::Merged)]), true),
        ),
    );
}

#[derive(Clone, Copy)]
enum Invalidation {
    OnePullRequest,
    Everything,
}

#[rstest]
#[case::one_pull_request(Invalidation::OnePullRequest, PrState::Merged)]
#[case::everything(Invalidation::Everything, PrState::Open)]
#[tokio::test]
async fn a_refresh_does_not_overwrite_what_was_invalidated_meanwhile(
    #[case] invalidation: Invalidation,
    #[case] other_state: PrState,
) {
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let fetch_started = Arc::clone(&started);
    let fetch_release = Arc::clone(&release);
    let fetcher: PullRequestFetcher = Arc::new(move |_, _| {
        let started = Arc::clone(&fetch_started);
        let release = Arc::clone(&fetch_release);
        Box::pin(async move {
            started.notify_one();
            release.notified().await;
            Ok(cached(&[
                (number_key(11), 11, PrState::Merged),
                (number_key(12), 12, PrState::Merged),
            ]))
        })
    });
    let cache = cache(EnrichmentUpdates::new(), fetcher);
    seed(
        &cache,
        cached(&[
            (number_key(11), 11, PrState::Open),
            (number_key(12), 12, PrState::Open),
        ]),
    )
    .await;

    let refreshing = cache.clone();
    let refresh = tokio::spawn(async move {
        refreshing
            .refresh_open_pull_requests(&[creator("session-a", &[11, 12])])
            .await;
    });
    started.notified().await;
    match invalidation {
        Invalidation::OnePullRequest => {
            cache
                .invalidate_pull_request("EXAMPLE-OWNER", "EXAMPLE-REPOSITORY", 11)
                .await;
        }
        Invalidation::Everything => cache.pull_requests.invalidate(false).await,
    }
    release.notify_one();
    refresh.await.unwrap();

    assert_eq!(
        value(&cache).await,
        cached(&[
            (number_key(11), 11, PrState::Open),
            (number_key(12), 12, other_state),
        ]),
    );
}

#[tokio::test(start_paused = true)]
async fn github_is_asked_once_a_minute_and_only_while_a_screen_is_connected() {
    let start = Instant::now();
    let asked_at = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&asked_at);
    let fetcher: PullRequestFetcher = Arc::new(move |_, _| {
        recorded.lock().unwrap().push(start.elapsed().as_secs());
        Box::pin(async { Ok(HashMap::new()) })
    });
    let updates = EnrichmentUpdates::new();
    let cache = cache(updates.clone(), fetcher);
    let (shutdown, shutdown_receiver) = watch::channel(false);
    let poller = tokio::spawn(
        cache.poll_open_pull_requests(|| Ok(vec![creator("session-a", &[11])]), shutdown_receiver),
    );
    let pass = |seconds| tokio::time::sleep(Duration::from_secs(seconds));

    pass(90).await;
    let screen = updates.subscribe();
    pass(70).await;
    drop(screen);
    pass(100).await;
    let screen = updates.subscribe();
    pass(10).await;
    drop(screen);
    let _screen = updates.subscribe();
    pass(60).await;
    shutdown.send_replace(true);
    poller.await.unwrap();

    assert_eq!(*asked_at.lock().unwrap(), vec![90, 150, 260, 320]);
}
