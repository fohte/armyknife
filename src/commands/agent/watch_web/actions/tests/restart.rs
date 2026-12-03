use std::collections::BTreeSet;
use std::time::Duration;

use axum::body::Body;
use axum::http::Request;
use axum::http::StatusCode;
use rstest::rstest;
use serde_json::json;
use tower::ServiceExt;

use super::{ActionContext, action_context, post_empty, response_snapshot, session};
use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, SessionStatus};

fn restart_when_idle_request() -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/sessions/fixture-session/restart")
        .header("content-type", "application/json")
        .body(Body::from(json!({ "mode": "whenIdle" }).to_string()))
        .unwrap()
}

fn pending_restart(context: &ActionContext) -> bool {
    store::watch_web_session_states_from(&context.temp_dir.path().join("sessions"))
        .unwrap()
        .iter()
        .any(|state| state.session_id == "fixture-session" && state.restart_when_idle)
}

fn set_pending_restart(context: &ActionContext, pending: bool) {
    store::set_watch_web_restart_when_idle(
        &context.temp_dir.path().join("sessions"),
        "fixture-session",
        pending,
    )
    .unwrap();
}

async fn process_pending_restart(context: &ActionContext) -> anyhow::Result<()> {
    super::super::restart_when_idle::process_pending(
        context.temp_dir.path().join("sessions"),
        context.runtime.clone(),
        super::super::resume::PendingSessionResumes::new(context.resume_updates.clone()),
        context.session_action_locks.clone(),
        "fixture-session".to_string(),
    )
    .await
}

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
async fn restart_when_idle_restarts_an_already_idle_session_immediately(
    action_context: ActionContext,
) {
    let mut session = session("fixture-session");
    session.status = SessionStatus::Stopped;
    session.updated_at = chrono::Utc::now() - chrono::Duration::seconds(11);
    action_context.save_session(&session);

    let response = action_context
        .router()
        .oneshot(restart_when_idle_request())
        .await
        .unwrap();

    assert_eq!(
        (
            response_snapshot(response, &action_context).await,
            pending_restart(&action_context),
        ),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true },
                "calls": [{
                    "kind": "restart",
                    "sessionId": "fixture-session",
                    "engine": Engine::Claude,
                }],
            }),
            false,
        ),
    );
}

#[rstest]
#[tokio::test(start_paused = true)]
async fn restart_when_idle_waits_ten_seconds_after_a_claude_stop(action_context: ActionContext) {
    let mut session = session("fixture-session");
    session.status = SessionStatus::Stopped;
    session.updated_at = chrono::Utc::now();
    action_context.save_session(&session);
    set_pending_restart(&action_context, true);
    let restarted = action_context.runtime.restart_notifications.notified();
    tokio::pin!(restarted);

    process_pending_restart(&action_context).await.unwrap();
    tokio::time::advance(Duration::from_secs(9)).await;
    tokio::task::yield_now().await;

    assert_eq!(
        (
            pending_restart(&action_context),
            action_context.runtime.calls.lock().unwrap().clone(),
        ),
        (true, Vec::new()),
    );

    tokio::time::advance(Duration::from_secs(1)).await;
    tokio::time::timeout(Duration::from_secs(2), &mut restarted)
        .await
        .unwrap();

    assert_eq!(
        (
            pending_restart(&action_context),
            action_context.runtime.calls.lock().unwrap().clone(),
        ),
        (
            false,
            vec![json!({
                "kind": "restart",
                "sessionId": "fixture-session",
                "engine": Engine::Claude,
            })],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn restart_when_idle_restarts_a_paused_session_immediately(action_context: ActionContext) {
    let mut session = session("fixture-session");
    session.status = SessionStatus::Paused;
    action_context.save_session(&session);

    let response = action_context
        .router()
        .oneshot(restart_when_idle_request())
        .await
        .unwrap();

    assert_eq!(
        (
            response_snapshot(response, &action_context).await,
            pending_restart(&action_context),
        ),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true },
                "calls": [{
                    "kind": "restart",
                    "sessionId": "fixture-session",
                    "engine": Engine::Claude,
                }],
            }),
            false,
        ),
    );
}

#[rstest]
#[case::codex_thread_active(false, true, Vec::new())]
#[case::codex_thread_idle(true, false, vec![json!({
    "kind": "restart",
    "sessionId": "fixture-session",
    "engine": Engine::Codex,
})])]
#[tokio::test]
async fn restart_when_idle_waits_for_the_codex_thread_to_be_idle(
    #[case] codex_idle: bool,
    #[case] expected_pending: bool,
    #[case] expected_calls: Vec<serde_json::Value>,
    action_context: ActionContext,
) {
    let mut session = session("fixture-session");
    session.engine = Engine::Codex;
    session.status = SessionStatus::Stopped;
    action_context.save_session(&session);
    set_pending_restart(&action_context, true);
    *action_context.runtime.codex_idle.lock().unwrap() = codex_idle;

    let result = process_pending_restart(&action_context).await;

    assert_eq!(
        (
            result.map_err(|error| error.to_string()),
            pending_restart(&action_context),
            action_context.runtime.calls.lock().unwrap().clone(),
        ),
        (Ok(()), expected_pending, expected_calls),
    );
}

#[rstest]
#[tokio::test]
async fn restart_when_idle_worker_processes_a_store_event(action_context: ActionContext) {
    let mut session = session("fixture-session");
    session.status = SessionStatus::Stopped;
    session.updated_at = chrono::Utc::now() - chrono::Duration::seconds(11);
    session.pending_permission_agent_ids = BTreeSet::from(["fixture-permission".to_string()]);
    action_context.save_session(&session);
    set_pending_restart(&action_context, true);

    let (events_sender, events_receiver) = tokio::sync::broadcast::channel(8);
    let (shutdown_sender, shutdown_receiver) = tokio::sync::watch::channel(false);
    let pending_status_checked = action_context.runtime.pending_status_checks.notified();
    let restart_notification = action_context.runtime.restart_notifications.notified();
    let worker = tokio::spawn(super::super::restart_when_idle::run(
        action_context.temp_dir.path().join("sessions"),
        events_receiver,
        shutdown_receiver,
        action_context.runtime.clone(),
        super::super::resume::PendingSessionResumes::new(action_context.resume_updates.clone()),
        action_context.session_action_locks.clone(),
    ));
    tokio::time::timeout(Duration::from_secs(2), pending_status_checked)
        .await
        .unwrap();

    session.pending_permission_agent_ids.clear();
    action_context.save_session(&session);
    events_sender.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(2), restart_notification)
        .await
        .unwrap();
    shutdown_sender.send(true).unwrap();
    worker.await.unwrap();

    assert_eq!(
        (
            pending_restart(&action_context),
            action_context.runtime.calls.lock().unwrap().clone(),
        ),
        (
            false,
            vec![json!({
                "kind": "restart",
                "sessionId": "fixture-session",
                "engine": Engine::Claude,
            })],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn restart_when_idle_request_can_be_cancelled(action_context: ActionContext) {
    let mut session = session("fixture-session");
    session.status = SessionStatus::Running;
    action_context.save_session(&session);

    let app = action_context.router();
    let request_response = app
        .clone()
        .oneshot(restart_when_idle_request())
        .await
        .unwrap();
    let cancel_response = app
        .oneshot(post_empty("/sessions/fixture-session/restart/cancel"))
        .await
        .unwrap();

    assert_eq!(
        (
            response_snapshot(request_response, &action_context).await,
            response_snapshot(cancel_response, &action_context).await,
            pending_restart(&action_context),
        ),
        (
            json!({ "status": StatusCode::OK.as_u16(), "body": { "ok": true }, "calls": [] }),
            json!({ "status": StatusCode::OK.as_u16(), "body": { "ok": true }, "calls": [] }),
            false,
        ),
    );
}

#[rstest]
#[case::ended(SessionStatus::Ended, false)]
#[case::archived(SessionStatus::Stopped, true)]
#[tokio::test]
async fn pending_restart_is_cleared_for_ended_or_archived_sessions(
    #[case] status: SessionStatus,
    #[case] archived: bool,
    action_context: ActionContext,
) {
    let mut session = session("fixture-session");
    session.status = status;
    session.archived_at = archived.then(chrono::Utc::now);
    action_context.save_session(&session);
    set_pending_restart(&action_context, true);

    process_pending_restart(&action_context).await.unwrap();

    assert!(!pending_restart(&action_context));
}

#[rstest]
#[tokio::test]
async fn failed_pending_restart_is_cleared_after_the_session_is_paused(
    action_context: ActionContext,
) {
    let mut session = session("fixture-session");
    session.status = SessionStatus::Stopped;
    session.updated_at = chrono::Utc::now() - chrono::Duration::seconds(11);
    action_context.save_session(&session);
    set_pending_restart(&action_context, true);
    *action_context.runtime.restart_error.lock().unwrap() =
        Some("fixture restart failure".to_string());

    let result = process_pending_restart(&action_context).await;
    process_pending_restart(&action_context).await.unwrap();
    let restart_calls = action_context.runtime.calls.lock().unwrap().clone();
    let saved_session = store::load_session_from(
        &action_context.temp_dir.path().join("sessions"),
        "fixture-session",
    )
    .unwrap()
    .unwrap();

    assert_eq!(
        (
            result.map_err(|error| error.to_string()),
            pending_restart(&action_context),
            saved_session.status,
            restart_calls,
        ),
        (
            Err("fixture restart failure".to_string()),
            false,
            SessionStatus::Paused,
            vec![json!({
                "kind": "restart",
                "sessionId": "fixture-session",
                "engine": Engine::Claude,
            })],
        ),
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
