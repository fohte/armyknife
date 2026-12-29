use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::{DateTime, TimeZone, Utc};
use rstest::{fixture, rstest};
use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::commands::agent::wait::testing::{
    approved_pull_request, changes_requested_pull_request, issue, pull_request,
};
use crate::commands::agent::watch_web::EnrichmentUpdates;
use crate::commands::agent::watch_web::blockers::SessionBlockerKind;
use crate::infra::github::{IssueOrPrProgress, IssueOrPrState};

const URL: &str = "https://github.com/example-org/sample/pull/1";
const TARGET: &str = "approved:https://github.com/example-org/sample/pull/1";

/// `None` stands for a failed lookup.
type Answer = Option<Option<IssueOrPrProgress>>;

fn query() -> PrNumberQuery {
    crate::commands::agent::wait::testing::query(1)
}

fn enrichment(answer: Answer, calls: Arc<AtomicUsize>) -> SessionEnrichmentCache {
    let github = answer
        .map(|item| (query(), item))
        .into_iter()
        .collect::<HashMap<_, _>>();
    SessionEnrichmentCache::new(EnrichmentUpdates::new()).with_approval_lookup(Arc::new(
        move |_: Vec<PrNumberQuery>| -> ApprovalFuture {
            calls.fetch_add(1, Ordering::SeqCst);
            let lookup = Lookup {
                github: github.clone(),
                tasks: HashMap::new(),
            };
            Box::pin(async move { lookup })
        },
    ))
}

fn expected_view(
    title: &str,
    state: SessionBlockerState,
    condition: WatchWebTargetCondition,
) -> SessionBlockerView {
    SessionBlockerView {
        kind: SessionBlockerKind::GithubPullRequest,
        title: title.to_owned(),
        url: Some(URL.to_owned()),
        state,
        condition: Some(condition),
        references: vec![TARGET.to_owned()],
    }
}

fn at(hour: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 1, hour, 0, 0).unwrap()
}

fn save_wait(sessions_dir: &Path, target: &str) {
    save_session_wait(sessions_dir, "fixture-session", target, Some(at(0)), &[]);
}

async fn poll_from(sessions_dir: &Path, enrichment: &SessionEnrichmentCache) -> Option<bool> {
    let read_store = store::WatchWebReadStore::open(sessions_dir);
    poll(&read_store, enrichment).await
}

fn save_session_wait(
    sessions_dir: &Path,
    session_id: &str,
    target: &str,
    registered_at: Option<DateTime<Utc>>,
    created_pr_urls: &[&str],
) {
    let session = serde_json::from_value(json!({
        "session_id": session_id,
        "cwd": "/workspace/sample",
        "status": "stopped",
        "created_at": "2026-01-01T00:00:00Z",
        "updated_at": "2026-01-01T00:00:00Z",
        "created_pr_urls": created_pr_urls,
    }))
    .expect("test session should deserialize");
    store::save_session_to(sessions_dir, &session).expect("test session should save");
    store::set_watch_web_later_after_until_done_in(
        sessions_dir,
        session_id,
        "sample-task",
        &[target.to_owned()],
        at(0),
        registered_at.unwrap_or_else(|| at(0)),
    )
    .expect("until-done wait should save");
    if registered_at.is_none() {
        let mut saved = store::watch_web_session_state_from(sessions_dir, session_id)
            .expect("state should load")
            .expect("state should exist");
        saved.until_done_registered_at = None;
        store::restore_watch_web_later_in(sessions_dir, session_id, Some(&saved))
            .expect("wait without a registration time should save");
    }
}

#[rstest]
#[case::requested_after_registration(
    &[Some(1)],
    2,
    SessionBlockerState::Resolved,
    WatchWebTargetCondition::ChangesRequested
)]
#[case::requested_before_registration(
    &[Some(3)],
    2,
    SessionBlockerState::Waiting,
    WatchWebTargetCondition::Approved
)]
#[case::saved_without_registration_time(
    &[None],
    2,
    SessionBlockerState::Waiting,
    WatchWebTargetCondition::Approved
)]
#[case::requested_before_the_latest_registration(
    &[Some(1), Some(3)],
    2,
    SessionBlockerState::Waiting,
    WatchWebTargetCondition::Approved
)]
#[case::requested_after_the_latest_registration(
    &[Some(3), Some(1)],
    4,
    SessionBlockerState::Resolved,
    WatchWebTargetCondition::ChangesRequested
)]
#[tokio::test]
async fn poll_counts_changes_requested_after_the_wait_was_registered(
    sessions_dir: TempDir,
    #[case] registrations: &[Option<u32>],
    #[case] requested_hour: u32,
    #[case] state: SessionBlockerState,
    #[case] condition: WatchWebTargetCondition,
) {
    for (index, hour) in registrations.iter().enumerate() {
        save_session_wait(
            sessions_dir.path(),
            &format!("fixture-session-{index}"),
            TARGET,
            hour.map(at),
            &[],
        );
    }
    let enrichment = enrichment(
        Some(changes_requested_pull_request(at(requested_hour))),
        Arc::default(),
    );

    poll_from(sessions_dir.path(), &enrichment).await;

    assert_eq!(
        enrichment.approvals(),
        HashMap::from([(
            "sample-task".to_owned(),
            vec![expected_view("Sample change", state, condition)],
        )])
    );
}

#[rstest]
fn a_poll_overtaken_by_a_registration_drops_its_changes_requested() {
    let enrichment = enrichment(None, Arc::default());
    let registered = expected_view(
        "Sample change",
        SessionBlockerState::Waiting,
        WatchWebTargetCondition::Approved,
    );
    let stale = expected_view(
        "Sample change",
        SessionBlockerState::Resolved,
        WatchWebTargetCondition::ChangesRequested,
    );
    let seeds_when_the_poll_started = enrichment.approval_seeds();
    enrichment.seed_approvals("sample-task", vec![registered.clone()]);

    enrichment.replace_approvals(
        HashMap::from([("sample-task".to_owned(), vec![stale])]),
        seeds_when_the_poll_started,
    );

    assert_eq!(
        enrichment.approvals(),
        HashMap::from([("sample-task".to_owned(), vec![registered])])
    );
}

#[fixture]
fn sessions_dir() -> TempDir {
    TempDir::new().expect("temporary sessions directory should be created")
}

#[rstest]
#[case::approval_of_pull_request(TARGET, Some(URL))]
#[case::pull_request_without_prefix(URL, None)]
#[case::issue("approved:https://github.com/example-org/sample/issues/1", None)]
#[case::tq_task("approved:42", None)]
#[case::trailing_path("approved:https://github.com/example-org/sample/pull/1/files", None)]
fn parses_only_approvals_of_pull_requests(#[case] target: &str, #[case] expected: Option<&str>) {
    assert_eq!(parse(target).map(|approval| approval.url), expected);
}

#[rstest]
#[case::pull_request(
    Some(pull_request(IssueOrPrState::Open)),
    Ok(vec![expected_view(
        "Sample change",
        SessionBlockerState::Waiting,
        WatchWebTargetCondition::Approved,
    )])
)]
#[case::issue(Some(issue(IssueOrPrState::Open)), Err(CheckError::NotAPullRequest))]
#[case::missing(Some(None), Err(CheckError::NotAPullRequest))]
#[case::failed_lookup(None, Err(CheckError::Unavailable))]
#[tokio::test]
async fn checks_that_an_approval_target_names_a_pull_request(
    #[case] answer: Answer,
    #[case] expected: Result<Vec<SessionBlockerView>, CheckError>,
) {
    let enrichment = enrichment(answer, Arc::default());

    assert_eq!(
        check(Some(&enrichment), &[TARGET.to_owned()]).await,
        expected
    );
}

#[rstest]
#[case::approved(
    Some(approved_pull_request()),
    "Sample change",
    SessionBlockerState::Resolved,
    WatchWebTargetCondition::Approved
)]
#[case::merged_before_approval(
    Some(pull_request(IssueOrPrState::Merged)),
    "Sample change",
    SessionBlockerState::Resolved,
    WatchWebTargetCondition::Merged
)]
#[case::merged_after_approval(
    Some(approved_pull_request().map(|item| IssueOrPrProgress {
        state: IssueOrPrState::Merged,
        ..item
    })),
    "Sample change",
    SessionBlockerState::Resolved,
    WatchWebTargetCondition::Approved
)]
#[case::closed_without_merging(
    Some(pull_request(IssueOrPrState::Closed)),
    "Sample change",
    SessionBlockerState::Failed,
    WatchWebTargetCondition::Approved
)]
#[case::open(
    Some(pull_request(IssueOrPrState::Open)),
    "Sample change",
    SessionBlockerState::Waiting,
    WatchWebTargetCondition::Approved
)]
#[case::missing(
    Some(None),
    URL,
    SessionBlockerState::Waiting,
    WatchWebTargetCondition::Approved
)]
#[case::failed_lookup(
    None,
    URL,
    SessionBlockerState::Waiting,
    WatchWebTargetCondition::Approved
)]
#[tokio::test]
async fn poll_records_the_state_of_a_waited_approval(
    sessions_dir: TempDir,
    #[case] answer: Answer,
    #[case] title: &str,
    #[case] state: SessionBlockerState,
    #[case] condition: WatchWebTargetCondition,
) {
    save_wait(sessions_dir.path(), TARGET);
    let enrichment = enrichment(answer, Arc::default());

    let settled = poll_from(sessions_dir.path(), &enrichment).await;

    assert_eq!(
        (settled, enrichment.approvals()),
        (
            Some(state != SessionBlockerState::Waiting),
            HashMap::from([(
                "sample-task".to_owned(),
                vec![expected_view(title, state, condition)],
            )]),
        )
    );
}

#[rstest]
#[tokio::test]
async fn poll_keeps_the_known_title_when_the_lookup_fails(sessions_dir: TempDir) {
    save_wait(sessions_dir.path(), TARGET);
    let enrichment = enrichment(None, Arc::default());
    let known = expected_view(
        "Sample change",
        SessionBlockerState::Waiting,
        WatchWebTargetCondition::Approved,
    );
    enrichment.seed_approvals("sample-task", vec![known.clone()]);

    poll_from(sessions_dir.path(), &enrichment).await;

    assert_eq!(
        enrichment.approvals(),
        HashMap::from([("sample-task".to_owned(), vec![known])])
    );
}

#[rstest]
fn a_target_seeded_during_a_poll_survives_it() {
    let enrichment = enrichment(None, Arc::default());
    let view = expected_view(
        "Sample change",
        SessionBlockerState::Resolved,
        WatchWebTargetCondition::Approved,
    );
    let seeds_when_the_poll_started = enrichment.approval_seeds();
    enrichment.seed_approvals("sample-task", vec![view.clone()]);

    enrichment.replace_approvals(HashMap::new(), seeds_when_the_poll_started);

    assert_eq!(
        enrichment.approvals(),
        HashMap::from([("sample-task".to_owned(), vec![view])])
    );
}

#[rstest]
#[tokio::test]
async fn poll_ignores_the_wait_of_a_closed_session(sessions_dir: TempDir) {
    save_wait(sessions_dir.path(), TARGET);
    store::mark_session_closed_from(sessions_dir.path(), "fixture-session")
        .expect("test session should close");
    let calls = Arc::new(AtomicUsize::new(0));
    let enrichment = enrichment(Some(approved_pull_request()), calls.clone());

    let settled = poll_from(sessions_dir.path(), &enrichment).await;

    assert_eq!((settled, calls.load(Ordering::SeqCst)), (None, 0));
}

#[rstest]
#[case::session_change(true)]
#[case::store_not_watched(false)]
#[tokio::test(start_paused = true)]
async fn an_idle_poller_finds_a_wait_added_later(
    sessions_dir: TempDir,
    #[case] store_watched: bool,
) {
    let (wakeup, mut wakeups) = mpsc::channel(1);
    let (store_events, receiver) = broadcast::channel(8);
    // Dropping the sender closes the channel.
    let store_events = store_watched.then_some(store_events);
    let (_shutdown_sender, shutdown) = watch::channel(false);
    let poller = tokio::spawn(run_poller(
        store::WatchWebReadStore::open(sessions_dir.path()),
        enrichment(Some(approved_pull_request()), Arc::default()),
        wakeup,
        receiver,
        shutdown,
    ));
    // The paused clock advances only once the poller has nothing left to do.
    tokio::time::sleep(Duration::from_secs(1)).await;
    save_wait(sessions_dir.path(), TARGET);

    if let Some(store_events) = &store_events {
        store_events.send(()).expect("the poller should listen");
    }

    assert_eq!(wakeups.recv().await, Some(()));
    poller.abort();
}

/// Changes were requested at hour 2. The shared views stay empty, so that the
/// wait is still shown as a merge wait.
#[rstest]
#[case::requested_after_registration(Some(1), &[URL], Some(true), 1)]
#[case::requested_before_registration(Some(3), &[URL], Some(false), 1)]
#[case::saved_without_registration_time(None, &[URL], None, 0)]
#[case::anothers_pull_request(Some(1), &[], None, 0)]
#[tokio::test]
async fn poll_asks_about_a_merge_wait_only_on_the_sessions_own_pull_request(
    sessions_dir: TempDir,
    #[case] registered_hour: Option<u32>,
    #[case] created_pr_urls: &[&str],
    #[case] settled: Option<bool>,
    #[case] lookups: usize,
) {
    save_session_wait(
        sessions_dir.path(),
        "fixture-session",
        URL,
        registered_hour.map(at),
        created_pr_urls,
    );
    let calls = Arc::new(AtomicUsize::new(0));
    let enrichment = enrichment(Some(changes_requested_pull_request(at(2))), calls.clone());

    let actual = poll_from(sessions_dir.path(), &enrichment).await;

    // What the until-done worker reads to end the wait.
    let states = (lookups > 0)
        .then(|| (query(), changes_requested_pull_request(at(2))))
        .into_iter()
        .collect::<HashMap<_, _>>();
    assert_eq!(
        (
            actual,
            calls.load(Ordering::SeqCst),
            enrichment.approvals(),
            enrichment.pull_request_states().github.clone(),
        ),
        (settled, lookups, HashMap::new(), states)
    );
}
