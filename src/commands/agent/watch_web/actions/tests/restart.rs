use axum::body::Body;
use axum::http::Request;
use axum::http::StatusCode;
use rstest::rstest;
use serde_json::json;
use tower::ServiceExt;

use super::{ActionContext, action_context, post_empty, response_snapshot, session};
use crate::commands::agent::types::{Engine, SessionStatus};

#[rstest]
#[case::claude(Engine::Claude)]
#[case::codex(Engine::Codex)]
#[tokio::test]
async fn restart_endpoint_delegates_supported_sessions_to_runtime(
    #[case] engine: Engine,
    action_context: ActionContext,
) {
    let mut session = session("fixture-session");
    session.engine = engine;
    session.status = SessionStatus::Running;
    action_context.save_session(&session);

    let response = action_context
        .router()
        .oneshot(post_empty("/sessions/fixture-session/restart"))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::OK.as_u16(),
            "body": { "ok": true },
            "calls": [{
                "kind": "restart",
                "sessionId": "fixture-session",
                "engine": engine,
            }],
        }),
    );
}

#[rstest]
#[case::ended(
    SessionStatus::Ended,
    false,
    true,
    StatusCode::CONFLICT,
    "session cannot be restarted"
)]
#[case::archived(
    SessionStatus::Paused,
    true,
    true,
    StatusCode::NOT_FOUND,
    "session not found"
)]
#[case::without_tmux(
    SessionStatus::Paused,
    false,
    false,
    StatusCode::CONFLICT,
    "session cannot be restarted"
)]
#[tokio::test]
async fn restart_endpoint_refuses_ended_archived_or_tmuxless_sessions(
    #[case] status: SessionStatus,
    #[case] archived: bool,
    #[case] has_tmux: bool,
    #[case] expected_status: StatusCode,
    #[case] expected_error: &str,
    action_context: ActionContext,
) {
    let mut session = session("fixture-session");
    session.status = status;
    session.archived_at = archived.then(chrono::Utc::now);
    if !has_tmux {
        session.tmux_info = None;
    }
    action_context.save_session(&session);

    let response = action_context
        .router()
        .oneshot(post_empty("/sessions/fixture-session/restart"))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": expected_status.as_u16(),
            "body": { "error": expected_error },
            "calls": [],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn actions_report_restart_capability_for_live_claude_and_codex_sessions(
    action_context: ActionContext,
) {
    let mut claude = session("fixture-claude");
    claude.status = SessionStatus::Running;
    action_context.save_session(&claude);
    let mut codex = session("fixture-codex");
    codex.engine = Engine::Codex;
    codex.status = SessionStatus::Paused;
    action_context.save_session(&codex);

    let app = action_context.router();
    let claude_response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/sessions/fixture-claude/actions")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let codex_response = app
        .oneshot(
            Request::builder()
                .uri("/sessions/fixture-codex/actions")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(
        (
            response_snapshot(claude_response, &action_context).await,
            response_snapshot(codex_response, &action_context).await,
        ),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "message": true,
                    "answerQuestion": false,
                    "resume": false,
                    "interrupt": true,
                    "openInTerminal": true,
                    "rewind": false,
                    "restart": true,
                },
                "calls": [],
            }),
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "message": true,
                    "answerQuestion": false,
                    "resume": true,
                    "interrupt": false,
                    "openInTerminal": true,
                    "rewind": true,
                    "restart": true,
                },
                "calls": [],
            }),
        ),
    );
}
