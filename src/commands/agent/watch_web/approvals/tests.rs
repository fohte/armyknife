use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::{TimeZone, Utc};
use rstest::{fixture, rstest};
use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::commands::agent::wait::testing::{approved_pull_request, issue, pull_request};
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

fn save_wait(sessions_dir: &Path, target: &str) {
    let session = serde_json::from_value(json!({
        "session_id": "fixture-session",
        "cwd": "/workspace/sample",
        "status": "stopped",
        "created_at": "2026-01-01T00:00:00Z",
        "updated_at": "2026-01-01T00:00:00Z",
    }))
    .expect("test session should deserialize");
    store::save_session_to(sessions_dir, &session).expect("test session should save");
    store::set_watch_web_later_after_until_done_in(
        sessions_dir,
        "fixture-session",
        "sample-task",
        &[target.to_owned()],
        Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
    )
    .expect("until-done wait should save");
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

    let settled = poll(sessions_dir.path(), &enrichment).await;

    assert_eq!(
        (settled, enrichment.approvals()),
        (
            state != SessionBlockerState::Waiting,
            HashMap::from([(
                "sample-task".to_owned(),
                vec![expected_view(title, state, condition)],
            )]),
        )
    );
}

#[rstest]
#[tokio::test]
async fn poll_does_not_ask_github_without_an_approval_wait(sessions_dir: TempDir) {
    save_wait(sessions_dir.path(), URL);
    let calls = Arc::new(AtomicUsize::new(0));
    let enrichment = enrichment(Some(approved_pull_request()), calls.clone());

    let settled = poll(sessions_dir.path(), &enrichment).await;

    assert_eq!(
        (
            settled,
            calls.load(Ordering::SeqCst),
            enrichment.approvals()
        ),
        (false, 0, HashMap::new())
    );
}
