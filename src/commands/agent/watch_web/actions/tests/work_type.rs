use axum::body::Body;
use axum::http::{Request, StatusCode};
use rstest::rstest;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::{ActionContext, action_context, post, response_snapshot, session};
use crate::shared::config::{
    AgentWorkTypeColor, AgentWorkTypeConfig, AgentWorkTypeNamedColor, Config,
};

fn get(uri: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .unwrap()
}

fn config() -> Config {
    let work_type = |persistent| AgentWorkTypeConfig {
        icon: "◇".to_string(),
        color: AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Cyan),
        nav_label: None,
        persistent,
    };
    let mut config = Config::default();
    config
        .agent
        .work_types
        .insert("sample-role".to_string(), work_type(false));
    config
        .agent
        .work_types
        .insert("sample-watch".to_string(), work_type(true));
    config
}

fn expected_body(work_type: Option<&str>, pinned: bool, persistent: Option<bool>) -> Value {
    json!({
        "status": {
            "session_id": "fixture-session",
            "engine": "claude",
            "work_type": work_type,
            "pinned": pinned,
            "persistent": persistent,
            "current_skill_path": null,
            "current_skill_version": null,
            "version_in_context": null,
            "context_skill_name": null,
            "injected_at": null,
            "delivery_next_part": null,
            "delivery_parts": null,
            "error": null,
            "status": "not_persistent",
        },
        "skillModifiedAt": null,
        "workTypes": [
            { "name": "sample-role", "persistent": false },
            { "name": "sample-watch", "persistent": true },
        ],
    })
}

fn expected_snapshot(status: StatusCode, body: Value) -> Value {
    json!({
        "status": status.as_u16(),
        "body": body,
        "calls": [],
    })
}

#[rstest]
#[tokio::test]
async fn get_endpoint_returns_session_status_and_sorted_effective_work_types(
    action_context: ActionContext,
) {
    let mut session = session("fixture-session");
    session.work_type = Some("sample-role".to_string());
    session.work_type_pinned = true;
    action_context.save_session(&session);

    let response = action_context
        .router_with_vibe_config(config)
        .oneshot(get("/sessions/fixture-session/work-type"))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        expected_snapshot(
            StatusCode::OK,
            expected_body(Some("sample-role"), true, Some(false)),
        ),
    );
}

#[rstest]
#[case::set(
    None,
    false,
    json!({ "workType": "sample-role" }),
    Some("sample-role"),
    true,
    Some(false),
)]
#[case::clear(
    Some("sample-role"),
    true,
    json!({ "workType": null }),
    None,
    false,
    None,
)]
#[tokio::test]
async fn post_endpoint_updates_work_type_and_returns_current_status(
    #[case] initial_work_type: Option<&str>,
    #[case] initial_pinned: bool,
    #[case] request: Value,
    #[case] expected_work_type: Option<&str>,
    #[case] expected_pinned: bool,
    #[case] expected_persistent: Option<bool>,
    action_context: ActionContext,
) {
    let mut session = session("fixture-session");
    session.work_type = initial_work_type.map(str::to_owned);
    session.work_type_pinned = initial_pinned;
    action_context.save_session(&session);

    let response = action_context
        .router_with_vibe_config(config)
        .oneshot(post("/sessions/fixture-session/work-type", request))
        .await
        .unwrap();
    let saved_session = action_context.load_session("fixture-session");

    assert_eq!(
        (
            response_snapshot(response, &action_context).await,
            saved_session.work_type,
            saved_session.work_type_pinned,
        ),
        (
            expected_snapshot(
                StatusCode::OK,
                expected_body(expected_work_type, expected_pinned, expected_persistent),
            ),
            expected_work_type.map(str::to_owned),
            expected_pinned,
        ),
    );
}

#[rstest]
#[case::number(json!({ "workType": 42 }))]
#[case::boolean(json!({ "workType": true }))]
#[tokio::test]
async fn post_endpoint_rejects_non_string_work_types(
    #[case] request: Value,
    action_context: ActionContext,
) {
    let session = session("fixture-session");
    action_context.save_session(&session);

    let response = action_context
        .router()
        .oneshot(post("/sessions/fixture-session/work-type", request))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        expected_snapshot(
            StatusCode::BAD_REQUEST,
            json!({ "error": "workType must be a string or null" }),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn post_endpoint_reports_available_work_types_for_an_unknown_name(
    action_context: ActionContext,
) {
    let session = session("fixture-session");
    action_context.save_session(&session);

    let response = action_context
        .router_with_vibe_config(config)
        .oneshot(post(
            "/sessions/fixture-session/work-type",
            json!({ "workType": "unknown-role" }),
        ))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        expected_snapshot(
            StatusCode::BAD_REQUEST,
            json!({
                "error": "unknown work type `unknown-role`; available work types: sample-role, sample-watch",
            }),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn get_endpoint_rejects_unknown_sessions(action_context: ActionContext) {
    let response = action_context
        .router()
        .oneshot(get("/sessions/unknown-session/work-type"))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        expected_snapshot(
            StatusCode::NOT_FOUND,
            json!({ "error": "session not found" }),
        ),
    );
}
