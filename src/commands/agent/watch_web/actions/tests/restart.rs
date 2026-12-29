use std::time::Duration;

use axum::body::Body;
use axum::http::Request;
use axum::http::StatusCode;
use rstest::rstest;
use serde_json::json;
use tower::ServiceExt;

use super::{ActionContext, action_context, post, post_empty, response_snapshot, session};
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

async fn wait_for_restart_request_to_clear(context: &ActionContext) -> bool {
    let sessions_dir = context.temp_dir.path().join("sessions");
    tokio::task::spawn_blocking(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let pending = store::watch_web_session_states_from(&sessions_dir)
                .unwrap()
                .iter()
                .any(|state| state.session_id == "fixture-session" && state.restart_when_idle);
            if !pending {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    })
    .await
    .unwrap()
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
        store::WatchWebReadStore::open(&context.temp_dir.path().join("sessions")),
        context.runtime.clone(),
        super::super::resume::PendingSessionResumes::new(context.resume_updates.clone()),
        context.session_action_locks.clone(),
        super::super::restart_when_idle::RestartWhenIdleRetryScheduler::default(),
        None,
        "fixture-session".to_string(),
    )
    .await
    .map(|_| ())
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
#[tokio::test]
async fn restart_endpoint_returns_conflict_when_no_agent_was_stopped(
    action_context: ActionContext,
) {
    let mut session = session("fixture-session");
    session.status = SessionStatus::Running;
    action_context.save_session(&session);
    *action_context
        .runtime
        .restart_agent_not_running
        .lock()
        .unwrap() = true;

    let response = action_context
        .router()
        .oneshot(post_empty("/sessions/fixture-session/restart"))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::CONFLICT.as_u16(),
            "body": { "error": "agent is not running" },
            "calls": [{
                "kind": "restart",
                "sessionId": "fixture-session",
                "engine": Engine::Claude,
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
#[tokio::test]
async fn restart_when_idle_does_not_wait_for_a_detached_crit_review(action_context: ActionContext) {
    let mut session = session("fixture-session");
    session.status = SessionStatus::Stopped;
    session.updated_at = chrono::Utc::now() - chrono::Duration::seconds(11);
    action_context.save_session(&session);
    let tasks_root = action_context.temp_dir.path().join("tasks");
    let task_dir = tasks_root.join(crate::shared::hex::encode(b"fixture-session"));
    std::fs::create_dir_all(&task_dir).unwrap();
    std::fs::write(
        task_dir.join("00000000-0000-4000-8000-000000000001.pending"),
        json!({
            "parent_pid": std::process::id(),
            "worker_pid": null,
            "command_pid": null,
            "command": ["crit"],
        })
        .to_string(),
    )
    .unwrap();
    *action_context.runtime.tasks_root.lock().unwrap() = Some(tasks_root);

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
#[case::stopped(SessionStatus::Stopped)]
#[case::failed(SessionStatus::Failed)]
#[tokio::test(start_paused = true)]
async fn restart_when_idle_waits_ten_seconds_after_a_claude_turn(
    #[case] status: SessionStatus,
    action_context: ActionContext,
) {
    let mut session = session("fixture-session");
    session.status = status;
    session.updated_at = chrono::Utc::now();
    action_context.save_session(&session);
    set_pending_restart(&action_context, true);
    let restarted = action_context.runtime.restart_notifications.notified();
    tokio::pin!(restarted);

    process_pending_restart(&action_context).await.unwrap();
    tokio::task::yield_now().await;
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
    let restart_request_cleared = wait_for_restart_request_to_clear(&action_context).await;

    assert_eq!(
        (
            restart_request_cleared,
            pending_restart(&action_context),
            action_context.runtime.calls.lock().unwrap().clone(),
        ),
        (
            true,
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
#[tokio::test(start_paused = true)]
async fn message_delivery_refreshes_the_claude_restart_grace_period(action_context: ActionContext) {
    let mut session = session("fixture-session");
    session.status = SessionStatus::Stopped;
    session.updated_at = chrono::Utc::now() - chrono::Duration::seconds(11);
    let stopped_at = session.updated_at;
    action_context.save_session(&session);
    set_pending_restart(&action_context, true);

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/fixture-session/messages",
            json!({ "content": "Continue the investigation." }),
        ))
        .await
        .unwrap();
    let delivered_at = action_context.load_session("fixture-session").updated_at;

    assert_eq!(
        (
            response_snapshot(response, &action_context).await,
            delivered_at > stopped_at,
        ),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": [{
                    "kind": "message",
                    "sessionId": "fixture-session",
                    "content": "Continue the investigation.",
                }],
            }),
            true,
        ),
    );

    let restarted = action_context.runtime.restart_notifications.notified();
    tokio::pin!(restarted);
    process_pending_restart(&action_context).await.unwrap();
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(9)).await;
    tokio::task::yield_now().await;

    assert_eq!(
        (
            pending_restart(&action_context),
            action_context
                .runtime
                .calls
                .lock()
                .unwrap()
                .iter()
                .filter(|call| call["kind"] == "restart")
                .cloned()
                .collect::<Vec<_>>(),
        ),
        (true, Vec::new()),
    );

    tokio::time::advance(Duration::from_secs(1)).await;
    tokio::time::timeout(Duration::from_secs(2), &mut restarted)
        .await
        .unwrap();
    let restart_request_cleared = wait_for_restart_request_to_clear(&action_context).await;

    assert_eq!(
        (
            restart_request_cleared,
            pending_restart(&action_context),
            action_context
                .runtime
                .calls
                .lock()
                .unwrap()
                .iter()
                .filter(|call| call["kind"] == "restart")
                .cloned()
                .collect::<Vec<_>>(),
        ),
        (
            true,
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
    #[values(SessionStatus::Stopped, SessionStatus::Failed)] status: SessionStatus,
    #[case] codex_idle: bool,
    #[case] expected_pending: bool,
    #[case] expected_calls: Vec<serde_json::Value>,
    action_context: ActionContext,
) {
    let mut session = session("fixture-session");
    session.engine = Engine::Codex;
    session.status = status;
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
#[tokio::test(start_paused = true)]
async fn restart_when_idle_retries_codex_after_the_thread_becomes_idle(
    action_context: ActionContext,
) {
    let mut session = session("fixture-session");
    session.engine = Engine::Codex;
    session.status = SessionStatus::Stopped;
    action_context.save_session(&session);
    set_pending_restart(&action_context, true);
    *action_context.runtime.codex_idle.lock().unwrap() = false;
    let restarted = action_context.runtime.restart_notifications.notified();
    tokio::pin!(restarted);

    process_pending_restart(&action_context).await.unwrap();
    tokio::task::yield_now().await;
    *action_context.runtime.codex_idle.lock().unwrap() = true;
    tokio::time::advance(Duration::from_secs(3)).await;
    tokio::time::timeout(Duration::from_secs(2), &mut restarted)
        .await
        .unwrap();
    let restart_request_cleared = wait_for_restart_request_to_clear(&action_context).await;

    assert_eq!(
        (
            restart_request_cleared,
            pending_restart(&action_context),
            action_context.runtime.calls.lock().unwrap().clone(),
        ),
        (
            true,
            false,
            vec![json!({
                "kind": "restart",
                "sessionId": "fixture-session",
                "engine": Engine::Codex,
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
async fn pending_restart_is_cleared_for_a_paused_session_without_a_running_agent(
    action_context: ActionContext,
) {
    let mut session = session("fixture-session");
    session.status = SessionStatus::Paused;
    action_context.save_session(&session);
    set_pending_restart(&action_context, true);
    *action_context
        .runtime
        .restart_agent_not_running
        .lock()
        .unwrap() = true;

    let result = process_pending_restart(&action_context).await;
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
            action_context.runtime.calls.lock().unwrap().clone(),
        ),
        (
            Err("agent is not running".to_string()),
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
async fn actions_report_restart_capability_for_running_and_paused_sessions(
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
                },
                "calls": [],
            }),
        ),
    );
}
