use axum::body::Body;
use axum::http::{Request, StatusCode};
use rstest::rstest;
use serde_json::json;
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
        json!({
            "status": StatusCode::OK.as_u16(),
            "body": {
                "status": {
                    "session_id": "fixture-session",
                    "engine": "claude",
                    "work_type": "sample-role",
                    "pinned": true,
                    "persistent": false,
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
            },
            "calls": [],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn post_endpoint_sets_and_pins_a_configured_work_type(action_context: ActionContext) {
    let mut session = session("fixture-session");
    session.tmux_info = None;
    action_context.save_session(&session);

    let response = action_context
        .router_with_vibe_config(config)
        .oneshot(post(
            "/sessions/fixture-session/work-type",
            json!({ "workType": "sample-role" }),
        ))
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
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "status": {
                        "session_id": "fixture-session",
                        "engine": "claude",
                        "work_type": "sample-role",
                        "pinned": true,
                        "persistent": false,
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
                },
                "calls": [],
            }),
            Some("sample-role".to_string()),
            true,
        ),
    );
}

#[rstest]
#[tokio::test]
async fn post_endpoint_clears_the_work_type_and_pin(action_context: ActionContext) {
    let mut session = session("fixture-session");
    session.work_type = Some("sample-role".to_string());
    session.work_type_pinned = true;
    action_context.save_session(&session);

    let response = action_context
        .router_with_vibe_config(config)
        .oneshot(post(
            "/sessions/fixture-session/work-type",
            json!({ "workType": null }),
        ))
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
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "status": {
                        "session_id": "fixture-session",
                        "engine": "claude",
                        "work_type": null,
                        "pinned": false,
                        "persistent": null,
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
                },
                "calls": [],
            }),
            None,
            false,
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
        json!({
            "status": StatusCode::BAD_GATEWAY.as_u16(),
            "body": {
                "error": "unknown work type `unknown-role`; available work types: sample-role, sample-watch",
            },
            "calls": [],
        }),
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
        json!({
            "status": StatusCode::NOT_FOUND.as_u16(),
            "body": { "error": "session not found" },
            "calls": [],
        }),
    );
}
