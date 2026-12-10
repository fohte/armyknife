use axum::http::StatusCode;
use rstest::rstest;
use serde_json::json;
use tower::ServiceExt;

use super::{ActionContext, action_context, post, response_snapshot, session};
use crate::commands::gh::WatchWebPrMergeResult;

#[rstest]
#[case::merged(WatchWebPrMergeResult::Merged, json!({ "result": "merged" }))]
#[case::queued(
    WatchWebPrMergeResult::Enqueued("awaiting checks".to_string()),
    json!({ "result": "enqueued", "message": "awaiting checks" })
)]
#[tokio::test]
async fn merge_forwards_the_confirmed_head_and_returns_the_merge_result(
    #[case] result: WatchWebPrMergeResult,
    #[case] expected_body: serde_json::Value,
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));
    *action_context.runtime.merge_result.lock().unwrap() = result;

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/pull-requests/42/merge",
            json!({
                "owner": "sample-org",
                "repo": "sample-repo",
                "expectedHeadSha": "confirmed-head",
            }),
        ))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::OK.as_u16(),
            "body": expected_body,
            "calls": [{
                "kind": "merge-pull-request",
                "owner": "sample-org",
                "repo": "sample-repo",
                "number": 42,
                "expectedHeadSha": "confirmed-head",
            }],
        }),
    );
}

#[rstest]
#[case::merged(
    WatchWebPrMergeResult::Merged,
    json!({ "result": "merged" }),
    true,
)]
#[case::already_merged(
    WatchWebPrMergeResult::AlreadyMerged,
    json!({ "result": "alreadyMerged" }),
    true,
)]
#[case::enqueued(
    WatchWebPrMergeResult::Enqueued("awaiting checks".to_string()),
    json!({ "result": "enqueued", "message": "awaiting checks" }),
    false,
)]
#[tokio::test]
async fn merge_result_controls_pull_request_cache_invalidation(
    #[case] result: WatchWebPrMergeResult,
    #[case] expected_body: serde_json::Value,
    #[case] expected_invalidation: bool,
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));
    *action_context.runtime.merge_result.lock().unwrap() = result;

    let updates = crate::commands::agent::watch_web::EnrichmentUpdates::new();
    let mut receiver = updates.subscribe();
    let cache = crate::commands::agent::watch_web::session_enrichment::SessionEnrichmentCache::with_session_tasks(
        updates,
        Default::default(),
        Default::default(),
        Default::default(),
    );
    let mut test_session = session("sample-session");
    test_session.created_pr_urls =
        vec!["https://github.com/sample-org/sample-repo/pull/42".to_string()];
    let metadata =
        crate::commands::agent::watch_web::session_enrichment::SessionTaskMetadata::default();
    let _ = cache
        .pull_requests(std::slice::from_ref(&test_session), &metadata)
        .await;
    tokio::time::timeout(std::time::Duration::from_secs(5), receiver.changed())
        .await
        .unwrap()
        .unwrap();

    let response = action_context
        .router_with_pull_request_cache(cache.clone())
        .oneshot(post(
            "/sessions/sample-session/pull-requests/42/merge",
            json!({
                "owner": "sample-org",
                "repo": "sample-repo",
                "expectedHeadSha": "confirmed-head",
            }),
        ))
        .await
        .unwrap();
    let response = response_snapshot(response, &action_context).await;
    let invalidation_notified = receiver.has_changed().is_ok_and(|changed| changed);
    if invalidation_notified {
        let _ = receiver.changed().await;
    }
    let _ = cache
        .pull_requests(std::slice::from_ref(&test_session), &metadata)
        .await;
    let cache_refetched = tokio::time::timeout(
        if expected_invalidation {
            std::time::Duration::from_secs(5)
        } else {
            std::time::Duration::from_secs(1)
        },
        receiver.changed(),
    )
    .await
    .is_ok();

    assert_eq!(
        (response, invalidation_notified, cache_refetched),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": expected_body,
                "calls": [{
                    "kind": "merge-pull-request",
                    "owner": "sample-org",
                    "repo": "sample-repo",
                    "number": 42,
                    "expectedHeadSha": "confirmed-head",
                }],
            }),
            expected_invalidation,
            expected_invalidation,
        ),
    );
}

#[rstest]
#[tokio::test]
async fn merge_errors_are_returned_with_the_failure_reason(action_context: ActionContext) {
    action_context.save_session(&session("sample-session"));
    *action_context.runtime.merge_error.lock().unwrap() =
        Some("PR #42 head changed since confirmation.".to_string());

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/pull-requests/42/merge",
            json!({
                "owner": "sample-org",
                "repo": "sample-repo",
                "expectedHeadSha": "confirmed-head",
            }),
        ))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::BAD_GATEWAY.as_u16(),
            "body": { "error": "PR #42 head changed since confirmation." },
            "calls": [{
                "kind": "merge-pull-request",
                "owner": "sample-org",
                "repo": "sample-repo",
                "number": 42,
                "expectedHeadSha": "confirmed-head",
            }],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn merge_rejects_an_empty_confirmed_head_without_calling_runtime(
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/pull-requests/42/merge",
            json!({
                "owner": "sample-org",
                "repo": "sample-repo",
                "expectedHeadSha": " ",
            }),
        ))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::BAD_REQUEST.as_u16(),
            "body": { "error": "expectedHeadSha cannot be empty" },
            "calls": [],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn merge_rejects_an_invalid_repository_without_calling_runtime(
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/pull-requests/42/merge",
            json!({
                "owner": "sample/org",
                "repo": "sample-repo",
                "expectedHeadSha": "confirmed-head",
            }),
        ))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::BAD_REQUEST.as_u16(),
            "body": { "error": "owner and repo must identify a canonical GitHub repository" },
            "calls": [],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn merge_rejects_an_ended_session_without_calling_runtime(action_context: ActionContext) {
    let mut ended_session = session("sample-session");
    ended_session.status = crate::commands::agent::types::SessionStatus::Ended;
    action_context.save_session(&ended_session);

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/pull-requests/42/merge",
            json!({
                "owner": "sample-org",
                "repo": "sample-repo",
                "expectedHeadSha": "confirmed-head",
            }),
        ))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::CONFLICT.as_u16(),
            "body": { "error": "session has ended" },
            "calls": [],
        }),
    );
}
