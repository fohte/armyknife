use std::collections::HashMap;

use super::*;
use crate::commands::agent::wait::Lookup;
use crate::commands::agent::wait::testing::{issue, pull_request};
use crate::commands::agent::watch_web::approvals::ApprovalFuture;
use crate::commands::agent::watch_web::blockers::{
    SessionBlockerKind, SessionBlockerState, SessionBlockerView,
};
use crate::infra::github::{IssueOrPrProgress, IssueOrPrState, PrNumberQuery};

const PR_URL: &str = "https://github.com/example-team/sample-repo/pull/23";
const APPROVAL: &str = "approved:https://github.com/example-team/sample-repo/pull/23";

/// `None` stands for a failed lookup.
type Answer = Option<Option<IssueOrPrProgress>>;

struct Outcome {
    status: StatusCode,
    body: String,
    added: Vec<(String, Vec<String>)>,
    saved_targets: Vec<Option<Vec<String>>>,
    stopped_targets: Vec<Vec<store::WatchWebWaitTarget>>,
}

async fn request_later_until(dir: &Path, targets: &[&str], answer: Answer) -> Outcome {
    let added = Arc::new(Mutex::new(Vec::new()));
    let stops: RecordedStops = Arc::default();
    let stops_for_sender = Arc::clone(&stops);
    let github = answer
        .map(|item| {
            let query = PrNumberQuery {
                owner: "example-team".to_owned(),
                repo: "sample-repo".to_owned(),
                number: 23,
            };
            (query, item)
        })
        .into_iter()
        .collect::<HashMap<_, _>>();
    let enrichment = SessionEnrichmentCache::with_session_tasks(
        EnrichmentUpdates::new(),
        Default::default(),
        Default::default(),
        Default::default(),
    )
    .with_approval_lookup(Arc::new(move |_: Vec<PrNumberQuery>| -> ApprovalFuture {
        let lookup = Lookup {
            github: github.clone(),
            tasks: Default::default(),
        };
        Box::pin(async move { lookup })
    }));
    let app = router_with_store(SessionStateStore {
        sessions_dir: Some(dir.to_path_buf()),
        tq_blockers: Arc::new(RecordingTqBlockers {
            added: Arc::clone(&added),
            removed: None,
        }),
        enrichment: Some(enrichment),
        until_done_stopper: Arc::new(move |session, _sessions_dir, event_data| {
            stops_for_sender
                .lock()
                .unwrap()
                .push((session.session_id, event_data));
            Box::pin(async { Ok(()) })
        }),
        ..SessionStateStore::default()
    });

    let response = app
        .oneshot(
            Request::post("/sessions/test-session/later")
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({"preset": "until_done", "targets": targets}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body = String::from_utf8(
        to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();

    Outcome {
        status,
        body,
        added: added.lock().unwrap().clone(),
        saved_targets: store::watch_web_session_states_from(dir)
            .unwrap()
            .into_iter()
            .map(|saved| saved.until_done_targets)
            .collect(),
        stopped_targets: stops
            .lock()
            .unwrap()
            .iter()
            .map(|(_, event_data)| event_data.targets.clone())
            .collect(),
    }
}

#[rstest]
#[tokio::test]
async fn keeps_an_approval_target_out_of_tq_blockers(saved_session_dir: TempDir) {
    let outcome = request_later_until(
        saved_session_dir.path(),
        &[APPROVAL, "42"],
        Some(pull_request(IssueOrPrState::Open)),
    )
    .await;

    assert_eq!(
        (
            outcome.status,
            outcome.body,
            outcome.added,
            outcome.saved_targets,
            outcome.stopped_targets,
        ),
        (
            StatusCode::NO_CONTENT,
            String::new(),
            vec![(
                FIXTURE_PRIMARY_TASK_ID.to_owned(),
                vec!["sample-task-prerequisite-id".to_owned()],
            )],
            vec![Some(vec![
                APPROVAL.to_owned(),
                "sample-task-prerequisite-id".to_owned(),
            ])],
            vec![vec![
                store::WatchWebWaitTarget {
                    id: PR_URL.to_owned(),
                    kind: store::WatchWebWaitTargetKind::GithubPullRequest,
                    reference: APPROVAL.to_owned(),
                    title: "Sample change".to_owned(),
                    url: Some(PR_URL.to_owned()),
                    state: "waiting".to_owned(),
                    condition: Some(store::WatchWebTargetCondition::Approved),
                },
                test_wait_target("sample-task-prerequisite-id"),
            ]],
        ),
    );
}

#[rstest]
#[case::missing_pull_request(
    Some(None),
    StatusCode::BAD_REQUEST,
    r#"{"error":"An approval target must name an existing pull request."}"#
)]
#[case::number_of_an_issue(
    Some(issue(IssueOrPrState::Open)),
    StatusCode::BAD_REQUEST,
    r#"{"error":"An approval target must name an existing pull request."}"#
)]
#[case::failed_lookup(
    None,
    StatusCode::BAD_GATEWAY,
    r#"{"error":"Could not get the pull request's state from GitHub."}"#
)]
#[tokio::test]
async fn changes_nothing_when_an_approval_target_cannot_be_confirmed(
    saved_session_dir: TempDir,
    #[case] answer: Answer,
    #[case] expected_status: StatusCode,
    #[case] expected_body: &str,
) {
    let outcome = request_later_until(saved_session_dir.path(), &["42", APPROVAL], answer).await;

    assert_eq!(
        (
            outcome.status,
            outcome.body.as_str(),
            outcome.added,
            outcome.saved_targets,
            outcome.stopped_targets,
        ),
        (expected_status, expected_body, vec![], vec![], vec![]),
    );
}

#[rstest]
#[tokio::test]
async fn registering_again_without_a_new_stop_replaces_the_cached_approval(
    saved_session_dir: TempDir,
    mut session: Session,
    task_linked_enrichment: SessionEnrichmentCache,
    recording_tq_blockers: Arc<RecordingTqBlockers>,
) {
    let view = |state, condition| SessionBlockerView {
        kind: SessionBlockerKind::GithubPullRequest,
        title: "Sample change".to_owned(),
        url: Some(PR_URL.to_owned()),
        state,
        condition: Some(condition),
        references: vec![APPROVAL.to_owned()],
    };
    let enrichment = task_linked_enrichment.with_approval_lookup(Arc::new(|_| -> ApprovalFuture {
        Box::pin(async {
            let query = PrNumberQuery {
                owner: "example-team".to_owned(),
                repo: "sample-repo".to_owned(),
                number: 23,
            };
            Lookup {
                github: HashMap::from([(query, pull_request(IssueOrPrState::Open))]),
                tasks: Default::default(),
            }
        })
    }));
    let dir = saved_session_dir.path();
    save_pending_question(dir, &mut session, "question-request-first");
    session.status = SessionStatus::Stopped;
    store::save_session_to(dir, &session).unwrap();
    let dir_for_sender = dir.to_path_buf();
    let app = router_with_store(SessionStateStore {
        sessions_dir: Some(dir.to_path_buf()),
        tq_blockers: recording_tq_blockers,
        enrichment: Some(enrichment.clone()),
        until_done_stopper: Arc::new(move |session, _sessions_dir, event_data| {
            record_sent_later_event(&session, &dir_for_sender, event_data);
            Box::pin(async { Ok(()) })
        }),
        ..SessionStateStore::default()
    });
    let request = || {
        Request::post("/sessions/test-session/later")
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::json!({"preset": "until_done", "targets": [APPROVAL]}).to_string(),
            ))
            .unwrap()
    };

    let first_response = app.clone().oneshot(request()).await.unwrap();
    enrichment.replace_approvals(
        HashMap::from([(
            FIXTURE_PRIMARY_TASK_ID.to_owned(),
            vec![view(
                SessionBlockerState::Resolved,
                store::WatchWebTargetCondition::ChangesRequested,
            )],
        )]),
        enrichment.approval_seeds(),
    );
    let second_response = app.oneshot(request()).await.unwrap();

    assert_eq!(
        (
            first_response.status(),
            second_response.status(),
            enrichment.approvals(),
        ),
        (
            StatusCode::NO_CONTENT,
            StatusCode::NO_CONTENT,
            HashMap::from([(
                FIXTURE_PRIMARY_TASK_ID.to_owned(),
                vec![view(
                    SessionBlockerState::Waiting,
                    store::WatchWebTargetCondition::Approved,
                )],
            )]),
        ),
    );
}
