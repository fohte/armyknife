use std::collections::HashMap;
use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{TimeZone, Utc};
use rstest::rstest;
use serde_json::json;
use tokio::time::{Duration, advance};
use tower::ServiceExt;

use super::{
    ActionContext, action_context, normalized_queued_prompts, post, response_snapshot,
    response_snapshot_with_startup_at, session,
};
use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, SessionStatus};
use crate::commands::agent::watch_web::attachments;
use crate::commands::agent::watch_web::messages::{
    RouteLoaders, routes_with_proposals_and_peer_out_messages,
};

#[rstest]
#[tokio::test]
async fn send_message_keeps_a_japanese_file_name(action_context: ActionContext) {
    let transcript_path = action_context.temp_dir.path().join("transcript.jsonl");
    std::fs::write(&transcript_path, "").unwrap();
    let mut session = session("sample-session");
    session.transcript_path = Some(transcript_path);
    action_context.save_session(&session);
    let sent = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({
                "content": "",
                "attachments": [{ "name": "見本 (1).csv", "size": 3, "data": "YSxi" }],
            }),
        ))
        .await
        .unwrap();

    let path = action_context.runtime.calls.lock().unwrap()[0]["content"]
        .as_str()
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("- "))
        .map(PathBuf::from)
        .unwrap();
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let prompts_dir = sessions_dir.clone();
    let response = routes_with_proposals_and_peer_out_messages(
        move |id| store::load_session_from(&sessions_dir, id),
        |_| Ok(None),
        RouteLoaders::new(
            move |id| store::watch_web_queued_prompts_from(&prompts_dir, id),
            |_| Ok(Vec::new()),
            |_, _| Ok(()),
            |_| Ok(Vec::new()),
        ),
    )
    .oneshot(
        Request::builder()
            .uri("/sessions/sample-session/messages")
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    let statuses = (sent.status(), response.status());
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let contents = body["messages"].as_array().map(|messages| {
        messages
            .iter()
            .map(|message| message["content"].clone())
            .collect::<Vec<_>>()
    });

    assert_eq!(
        (statuses, std::fs::read(&path).unwrap(), contents),
        (
            (StatusCode::OK, StatusCode::OK),
            b"a,b".to_vec(),
            Some(vec![json!([{ "type": "file", "name": "見本 (1).csv" }])]),
        ),
    );
}

fn normalize_message_ids(ids: Vec<String>, labels: &mut HashMap<String, String>) -> Vec<String> {
    ids.into_iter()
        .map(|id| {
            let label = format!("<message-id-{}>", labels.len() + 1);
            labels.entry(id).or_insert(label).clone()
        })
        .collect()
}

#[rstest]
#[tokio::test]
async fn send_message_records_the_receiving_pid(action_context: ActionContext) {
    let session = session("sample-session");
    action_context.save_session(&session);
    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({ "content": "Continue the fixture task." }),
        ))
        .await
        .unwrap();
    let mut prompts = store::watch_web_queued_prompts_from(
        &action_context.temp_dir.path().join("sessions"),
        "sample-session",
    )
    .unwrap();
    for prompt in &mut prompts {
        prompt.id = 0;
        prompt.message_id = Some("fixture-message-id".to_owned());
        prompt.sent_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    }

    assert_eq!(
        (response.status(), prompts),
        (
            StatusCode::OK,
            vec![store::WatchWebQueuedPrompt {
                id: 0,
                message_id: Some("fixture-message-id".to_owned()),
                content: "Continue the fixture task.".to_owned(),
                action_event_kind: None,
                action_event_data: None,
                attachments: Vec::new(),
                resolved: false,
                receiver_pid: Some(4242),
                sent_at: Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
                hold: None,
            }],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn send_message_clears_until_done_wait_after_delivery(action_context: ActionContext) {
    let session = session("sample-session");
    action_context.save_session(&session);
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    store::set_watch_web_later_after_until_done_in(
        &sessions_dir,
        "sample-session",
        "sample-task-id",
        &["sample-target".to_owned()],
        session.updated_at,
        session.updated_at,
    )
    .unwrap();
    store::set_watch_web_until_done_needs_action_from(
        &sessions_dir,
        "sample-session",
        "sample-task-id",
        true,
    )
    .unwrap();

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({ "content": "Continue the fixture task." }),
        ))
        .await
        .unwrap();
    let cleared_wait = store::watch_web_session_state_from(&sessions_dir, "sample-session")
        .unwrap()
        .map(|state| {
            (
                state.later_until,
                state.activity_snapshot,
                state.until_done_task_id,
                state.until_done_targets,
            )
        });

    assert_eq!(
        (
            response.status(),
            store::watch_web_until_done_needs_action_from(
                &sessions_dir,
                &["sample-session".to_owned()],
            )
            .unwrap(),
            cleared_wait,
        ),
        (StatusCode::OK, Vec::new(), Some((None, None, None, None))),
    );
}

#[derive(Debug, Clone, Copy)]
enum PausedMessageScenario {
    DeliveredWithoutStart,
    DeliveryFailed,
    StartedDuringDelivery,
    WaitingInput,
}

#[rstest]
#[case::paused_delivered_without_start(PausedMessageScenario::DeliveredWithoutStart)]
#[case::paused_delivery_failed(PausedMessageScenario::DeliveryFailed)]
#[case::paused_started_during_delivery(PausedMessageScenario::StartedDuringDelivery)]
#[case::waiting_input_does_not_resume(PausedMessageScenario::WaitingInput)]
#[tokio::test(start_paused = true)]
async fn send_message_tracks_startup_only_for_paused_sessions(
    #[case] scenario: PausedMessageScenario,
    action_context: ActionContext,
) {
    let initial_status = if matches!(scenario, PausedMessageScenario::WaitingInput) {
        SessionStatus::WaitingInput
    } else {
        SessionStatus::Paused
    };
    let mut paused_session = session("sample-session");
    paused_session.status = initial_status;
    action_context.save_session(&paused_session);
    if matches!(scenario, PausedMessageScenario::DeliveryFailed) {
        action_context.set_message_error("message transport failed");
    }
    if matches!(scenario, PausedMessageScenario::StartedDuringDelivery) {
        let sessions_dir = action_context.temp_dir.path().join("sessions");
        let mut started_session = paused_session.clone();
        started_session.status = SessionStatus::Running;
        action_context.set_after_message(move || {
            let lock = store::lock_session_for_update(&sessions_dir, "sample-session").unwrap();
            lock.record_watch_web_session_start(true).unwrap();
            lock.save(&started_session).unwrap();
        });
    }

    let app = action_context.router();
    let mut updates = action_context.resume_updates.subscribe();
    let send = app
        .clone()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({ "content": "continue the investigation" }),
        ))
        .await
        .unwrap();
    let send = response_snapshot(send, &action_context).await;
    let mut actions = Vec::new();
    let mut startup_at_unchanged = true;
    if matches!(scenario, PausedMessageScenario::DeliveredWithoutStart) {
        updates.changed().await.unwrap();
        let pending = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/sessions/sample-session/actions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let (pending, pending_started_at) =
            response_snapshot_with_startup_at(pending, &action_context).await;
        actions.push(pending);
        advance(Duration::from_secs(20)).await;
        updates.changed().await.unwrap();
        let stuck = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/sessions/sample-session/actions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let (stuck, stuck_started_at) =
            response_snapshot_with_startup_at(stuck, &action_context).await;
        startup_at_unchanged = pending_started_at == stuck_started_at;
        actions.push(stuck);
    } else {
        if matches!(scenario, PausedMessageScenario::DeliveryFailed) {
            updates.changed().await.unwrap();
        }
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/sessions/sample-session/actions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        actions.push(response_snapshot(response, &action_context).await);
    }

    let actual = (
        send,
        actions,
        normalized_queued_prompts(&action_context, "sample-session", None),
        startup_at_unchanged,
    );
    let message_call = json!([{
        "kind": "message",
        "sessionId": "sample-session",
        "content": "continue the investigation",
    }]);
    let (expected_send, expected_actions, expected_prompts) = match scenario {
        PausedMessageScenario::DeliveredWithoutStart => (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": message_call.clone(),
            }),
            vec![
                json!({
                    "status": StatusCode::OK.as_u16(),
                    "body": {
                        "message": true,
                        "answerQuestion": false,
                        "resume": true,
                        "startup": "pending",
                        "startupAt": "<startup-at>",
                        "interrupt": false,
                        "openInTerminal": true,
                        "rewind": true,
                    },
                    "calls": message_call.clone(),
                }),
                json!({
                    "status": StatusCode::OK.as_u16(),
                    "body": {
                        "message": true,
                        "answerQuestion": false,
                        "resume": true,
                        "startup": "stuck",
                        "startupAt": "<startup-at>",
                        "interrupt": false,
                        "openInTerminal": true,
                        "rewind": true,
                    },
                    "calls": message_call.clone(),
                }),
            ],
            json!([{
                "id": "<prompt-id>",
                "content": "continue the investigation",
                "sentAt": "<sent-at>",
            }]),
        ),
        PausedMessageScenario::DeliveryFailed => (
            json!({
                "status": StatusCode::BAD_GATEWAY.as_u16(),
                "body": { "error": "message transport failed" },
                "calls": message_call.clone(),
            }),
            vec![json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "message": true,
                    "answerQuestion": false,
                    "resume": true,
                    "startup": "stuck",
                    "startupAt": "<startup-at>",
                    "interrupt": false,
                    "openInTerminal": true,
                    "rewind": true,
                },
                "calls": message_call.clone(),
            })],
            json!([]),
        ),
        PausedMessageScenario::StartedDuringDelivery => (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": message_call.clone(),
            }),
            vec![json!({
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
                "calls": message_call.clone(),
            })],
            json!([{
                "id": "<prompt-id>",
                "content": "continue the investigation",
                "sentAt": "<sent-at>",
            }]),
        ),
        PausedMessageScenario::WaitingInput => (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": message_call.clone(),
            }),
            vec![json!({
                "status": StatusCode::OK.as_u16(),
                "body": {
                    "message": true,
                    "answerQuestion": false,
                    "resume": false,
                    "interrupt": false,
                    "openInTerminal": true,
                    "rewind": false,
                    "restart": true,
                },
                "calls": message_call.clone(),
            })],
            json!([{
                "id": "<prompt-id>",
                "content": "continue the investigation",
                "sentAt": "<sent-at>",
            }]),
        ),
    };
    assert_eq!(
        actual,
        (expected_send, expected_actions, expected_prompts, true)
    );
}

#[rstest]
#[case::paused_queue_persistence_failed(SessionStatus::Paused)]
#[tokio::test(start_paused = true)]
async fn send_message_does_not_mark_startup_when_queue_persistence_fails(
    #[case] status: SessionStatus,
    action_context: ActionContext,
) {
    let mut paused_session = session("sample-session");
    paused_session.status = status;
    action_context.save_session(&paused_session);
    rusqlite::Connection::open(action_context.temp_dir.path().join("sessions/sessions.db"))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER reject_queued_prompt BEFORE INSERT ON watch_web_queued_prompt
             BEGIN SELECT RAISE(ABORT, 'fixture queue persistence failed'); END;",
        )
        .unwrap();

    let app = action_context.router();
    let send = app
        .clone()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({ "content": "continue the investigation" }),
        ))
        .await
        .unwrap();
    let mut send = response_snapshot(send, &action_context).await;
    send["body"]["error"] = json!("<queue-error>");
    let actions = app
        .oneshot(
            Request::builder()
                .uri("/sessions/sample-session/actions")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let (actions, startup_at) = response_snapshot_with_startup_at(actions, &action_context).await;

    assert_eq!(
        (
            send,
            actions,
            startup_at,
            normalized_queued_prompts(&action_context, "sample-session", None),
        ),
        (
            json!({
                "status": StatusCode::BAD_GATEWAY.as_u16(),
                "body": { "error": "<queue-error>" },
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
            None,
            json!([]),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn send_message_forwards_nonempty_content_unchanged(action_context: ActionContext) {
    action_context.save_session(&session("sample-session"));

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({ "content": "  continue the investigation  " }),
        ))
        .await
        .unwrap();

    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let sent_at = store::watch_web_queued_prompts_from(&sessions_dir, "sample-session")
        .unwrap()
        .first()
        .unwrap()
        .sent_at;
    let actual = (
        response_snapshot(response, &action_context).await,
        normalized_queued_prompts(&action_context, "sample-session", None),
        action_context
            .load_session("sample-session")
            .last_prompted_at,
    );
    assert_eq!(
        actual,
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": [{
                    "kind": "message",
                    "sessionId": "sample-session",
                    "content": "  continue the investigation  ",
                }],
            }),
            json!([{
                "id": "<prompt-id>",
                "content": "  continue the investigation  ",
                "sentAt": "<sent-at>",
            }]),
            Some(sent_at),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn send_message_rejects_a_reused_message_id(action_context: ActionContext) {
    action_context.save_session(&session("sample-session"));
    let request = json!({
        "content": "Continue the investigation.",
        "messageId": "11111111-1111-4111-8111-111111111111",
    });
    let first_response = action_context
        .router()
        .oneshot(post("/sessions/sample-session/messages", request.clone()))
        .await
        .unwrap();
    let first_snapshot = response_snapshot(first_response, &action_context).await;
    let second_response = action_context
        .router()
        .oneshot(post("/sessions/sample-session/messages", request))
        .await
        .unwrap();
    let actual = (
        first_snapshot,
        response_snapshot(second_response, &action_context).await,
        normalized_queued_prompts(&action_context, "sample-session", None),
    );

    assert_eq!(
        actual,
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": [{
                    "kind": "message",
                    "sessionId": "sample-session",
                    "content": "Continue the investigation.",
                }],
            }),
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": { "error": "message ID has already been used" },
                "calls": [{
                    "kind": "message",
                    "sessionId": "sample-session",
                    "content": "Continue the investigation.",
                }],
            }),
            json!([{
                "id": "<prompt-id>",
                "content": "Continue the investigation.",
                "sentAt": "<sent-at>",
            }]),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn send_message_keeps_a_newer_prompt_timestamp(action_context: ActionContext) {
    action_context.save_session(&session("sample-session"));
    let later_prompt_at = Utc::now() + chrono::Duration::minutes(1);
    let callback_prompt_at = later_prompt_at;
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    action_context.set_after_message(move || {
        store::update_session_in(&sessions_dir, "sample-session", |session| {
            session.last_prompted_at = Some(callback_prompt_at);
            true
        })
        .unwrap();
    });

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({ "content": "continue the investigation" }),
        ))
        .await
        .unwrap();

    let actual = (
        response_snapshot(response, &action_context).await,
        normalized_queued_prompts(&action_context, "sample-session", None),
        action_context
            .load_session("sample-session")
            .last_prompted_at,
    );
    assert_eq!(
        actual,
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": [{
                    "kind": "message",
                    "sessionId": "sample-session",
                    "content": "continue the investigation",
                }],
            }),
            json!([{
                "id": "<prompt-id>",
                "content": "continue the investigation",
                "sentAt": "<sent-at>",
            }]),
            Some(later_prompt_at),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn send_message_stays_successful_when_prompt_timestamp_cannot_be_saved(
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    action_context.set_after_message(move || {
        let database_path = sessions_dir.join("sessions.db");
        std::fs::remove_file(&database_path).unwrap();
        std::fs::create_dir(&database_path).unwrap();
    });

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({ "content": "continue the investigation" }),
        ))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::OK.as_u16(),
            "body": { "ok": true, "queuedPromptId": "<message-id>" },
            "calls": [{
                "kind": "message",
                "sessionId": "sample-session",
                "content": "continue the investigation",
            }],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn send_message_rejects_a_session_marked_for_shutdown(action_context: ActionContext) {
    let mut session = session("sample-session");
    session.sweep_signaled = true;
    action_context.save_session(&session);

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({ "content": "continue the investigation" }),
        ))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::CONFLICT.as_u16(),
            "body": { "error": "session is being stopped" },
            "calls": [],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn send_message_rechecks_the_session_after_waiting_for_a_rewind_action(
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));
    let action_lock = action_context
        .session_action_locks
        .get_or_create("sample-session".to_owned())
        .await;
    let action_guard = action_lock.clone().lock_owned().await;
    let router = action_context.router();
    let request = tokio::spawn(async move {
        router
            .oneshot(post(
                "/sessions/sample-session/messages",
                json!({ "content": "continue the investigation" }),
            ))
            .await
            .unwrap()
    });
    let result = tokio::time::timeout(std::time::Duration::from_secs(60), async {
        while std::sync::Arc::strong_count(&action_lock) < 3 {
            tokio::task::yield_now().await;
        }

        let mut session = action_context.load_session("sample-session");
        session.sweep_signaled = true;
        action_context.save_session(&session);
        drop(action_guard);

        response_snapshot(request.await.unwrap(), &action_context).await
    })
    .await
    .expect("the session action lock waiter should complete within the test timeout");

    assert_eq!(
        result,
        json!({
            "status": StatusCode::CONFLICT.as_u16(),
            "body": { "error": "session is being stopped" },
            "calls": [],
        }),
    );
}

#[rstest]
#[case::claude_with_marker(Engine::Claude, true)]
#[case::legacy_claude_without_marker(Engine::Claude, false)]
#[case::codex(Engine::Codex, false)]
#[tokio::test]
async fn send_message_ensures_markers_for_claude_sessions(
    #[case] engine: Engine,
    #[case] marker_exists_before: bool,
    action_context: ActionContext,
) {
    let mut session = session("sample-session");
    session.engine = engine;
    action_context.save_session(&session);
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    if marker_exists_before {
        store::lock_session_for_update(&sessions_dir, &session.session_id)
            .unwrap()
            .ensure_watch_web_user_marker()
            .unwrap();
    }

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({ "content": "continue the investigation" }),
        ))
        .await
        .unwrap();

    let marker = if engine == Engine::Claude {
        store::watch_web_user_marker_from(&sessions_dir, &session.session_id).unwrap()
    } else {
        None
    };
    let sent_content = action_context.runtime.calls.lock().unwrap()[0]["content"]
        .as_str()
        .unwrap()
        .to_string();
    let marker_was_applied = marker.as_deref().is_some_and(|marker| {
        crate::commands::agent::watch_web_user_marker::strip_message(marker, &sent_content)
            .is_some()
    });
    let snapshot = (
        response_snapshot(response, &action_context).await,
        normalized_queued_prompts(&action_context, "sample-session", None),
        marker.is_some(),
        marker_was_applied,
    );
    let expected_prompts = json!([{
        "id": "<prompt-id>",
        "content": "continue the investigation",
        "sentAt": "<sent-at>",
    }]);
    assert_eq!(
        snapshot,
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": [{
                    "kind": "message",
                    "sessionId": "sample-session",
                    "content": "continue the investigation",
                }],
            }),
            expected_prompts,
            engine == Engine::Claude,
            engine == Engine::Claude,
        ),
    );
}

#[rstest]
#[case::claude(Engine::Claude)]
#[case::codex(Engine::Codex)]
#[tokio::test]
async fn duplicate_messages_keep_their_ids_and_structured_attachments(
    #[case] engine: Engine,
    action_context: ActionContext,
) {
    let mut session = session("sample-session");
    session.engine = engine;
    action_context.save_session(&session);
    let request = json!({
        "content": "Repeat this request.",
        "attachments": [{
            "name": "notes.txt",
            "mimeType": "text/plain",
            "size": 5,
            "data": "aGVsbG8=",
        }],
    });
    let mut statuses = Vec::new();
    for _ in 0..2 {
        let response = action_context
            .router()
            .oneshot(post("/sessions/sample-session/messages", request.clone()))
            .await
            .unwrap();
        statuses.push(response_snapshot(response, &action_context).await["status"].clone());
    }

    let sent_ids = action_context
        .runtime
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter_map(|call| call["content"].as_str())
        .filter_map(|content| {
            content
                .rsplit_once("<!-- armyknife-queued-prompt-id:")
                .and_then(|(_, marker)| marker.strip_suffix(" -->"))
                .map(str::to_owned)
        })
        .collect::<Vec<_>>();
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let prompts = store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    let persisted_ids = prompts
        .iter()
        .filter_map(|prompt| prompt.message_id.clone())
        .collect::<Vec<_>>();
    let prompt_records = prompts
        .iter()
        .map(|prompt| {
            (
                prompt.content.clone(),
                prompt
                    .attachments
                    .iter()
                    .map(|attachment| match attachment {
                        store::WatchWebQueuedAttachment::File { name, .. } => name.clone(),
                        store::WatchWebQueuedAttachment::Image { source, .. } => source.clone(),
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>();

    let mut id_labels = HashMap::new();
    let normalized_ids = (
        normalize_message_ids(sent_ids, &mut id_labels),
        normalize_message_ids(persisted_ids, &mut id_labels),
    );
    assert_eq!(
        (normalized_ids, statuses, prompt_records),
        (
            (
                vec!["<message-id-1>".to_owned(), "<message-id-2>".to_owned()],
                vec!["<message-id-1>".to_owned(), "<message-id-2>".to_owned()],
            ),
            vec![
                json!(StatusCode::OK.as_u16()),
                json!(StatusCode::OK.as_u16()),
            ],
            vec![
                (
                    "Repeat this request.".to_owned(),
                    vec!["notes.txt".to_owned()],
                ),
                (
                    "Repeat this request.".to_owned(),
                    vec!["notes.txt".to_owned()],
                ),
            ],
        ),
    );
}

#[rstest]
#[case::custom_message("Inspect this file")]
#[case::empty_message("")]
#[case::whitespace_message("   ")]
#[tokio::test]
async fn send_message_stores_file_and_forwards_its_absolute_path(
    #[case] content: &str,
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));
    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({
                "content": content,
                "attachments": [{
                    "name": "design.html",
                    "mimeType": "text/html",
                    "size": 9,
                    "data": "TW9jayBIVE1M",
                }],
            }),
        ))
        .await
        .unwrap();

    let attachment_dir = action_context.temp_dir.path().join("attachments");
    let path = std::fs::read_dir(&attachment_dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
        .canonicalize()
        .unwrap();
    let mut response_snapshot = response_snapshot(response, &action_context).await;
    let path_string = path.display().to_string();
    let references_saved_path = response_snapshot["calls"][0]["content"]
        .as_str()
        .is_some_and(|content| content.trim_end().ends_with(&path_string));
    let message = response_snapshot["calls"][0]["content"]
        .as_str()
        .unwrap()
        .replace(&path_string, "<attachment-path>");
    response_snapshot["calls"][0]["content"] = message.into();
    let snapshot = || {
        json!({
            "response": response_snapshot,
            "queuedPrompts": normalized_queued_prompts(
                &action_context,
                "sample-session",
                Some(&path_string),
            ),
            "referencesSavedPath": references_saved_path,
            "attachment": {
                "isAbsolute": path.is_absolute(),
                "bytes": std::fs::read(&path).unwrap(),
            },
        })
    };
    let expected_message = if content.trim().is_empty() {
        indoc::indoc! {"
            Please inspect the attached file(s):
            - <attachment-path>
        "}
        .trim_end()
        .to_string()
    } else {
        format!(
            indoc::indoc! {"
                {}

                Attached file(s):
                - <attachment-path>
            "},
            content
        )
        .trim_end()
        .to_string()
    };
    assert_eq!(
        snapshot(),
        json!({
            "response": {
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": [{
                    "kind": "message",
                    "sessionId": "sample-session",
                    "content": expected_message,
                }],
            },
            "queuedPrompts": [{
                "id": "<prompt-id>",
                "content": content,
                "sentAt": "<sent-at>",
            }],
            "referencesSavedPath": true,
            "attachment": {
                "isAbsolute": true,
                "bytes": [77, 111, 99, 107, 32, 72, 84, 77, 76],
            },
        }),
    );
}

#[rstest]
#[tokio::test]
async fn send_message_accepts_legacy_image_payloads_during_page_restarts(
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));
    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({
                "content": "",
                "images": [{
                    "mimeType": "image/gif",
                    "size": 6,
                    "data": "R0lGODlh",
                }],
            }),
        ))
        .await
        .unwrap();

    let directory = action_context.temp_dir.path().join("attachments");
    let path = std::fs::read_dir(&directory)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
        .canonicalize()
        .unwrap();
    let mut response = response_snapshot(response, &action_context).await;
    let path_string = path.display().to_string();
    response["calls"][0]["content"] = response["calls"][0]["content"]
        .as_str()
        .unwrap()
        .replace(&path_string, "<attachment-path>")
        .into();
    let filename = path.file_name().unwrap().to_string_lossy();
    let prompts = store::watch_web_queued_prompts_from(
        &action_context.temp_dir.path().join("sessions"),
        "sample-session",
    )
    .unwrap();
    let prompt = prompts.first().unwrap();
    let stored_attachment_path = path.display().to_string();
    let attachments = prompt
        .attachments
        .iter()
        .map(|attachment| match attachment {
            store::WatchWebQueuedAttachment::Image { source, path } => json!({
                "type": "image",
                "source": source.replace(filename.as_ref(), "<image-file>"),
                "path": path.as_deref().map(|path| path.replace(&stored_attachment_path, "<attachment-path>")),
            }),
            store::WatchWebQueuedAttachment::File { name, path } => json!({
                "type": "file",
                "name": name,
                "path": path.as_deref().map(|path| path.replace(&stored_attachment_path, "<attachment-path>")),
            }),
        })
        .collect::<Vec<_>>();
    let snapshot = || {
        json!({
            "response": response,
            "pathIsAbsolute": path.is_absolute(),
            "filename": filename.split_once("~image~").unwrap().1,
            "bytes": std::fs::read(&path).unwrap(),
            "queuedPrompt": {
                "content": prompt.content,
                "attachments": attachments,
            },
        })
    };

    assert_eq!(
        snapshot(),
        json!({
            "response": {
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": [{
                    "kind": "message",
                    "sessionId": "sample-session",
                    "content": "Please inspect the attached file(s):\n- <attachment-path>",
                }],
            },
            "pathIsAbsolute": true,
            "filename": "legacy-image.gif",
            "bytes": [71, 73, 70, 56, 57, 97],
            "queuedPrompt": {
                "content": "",
                "attachments": [{
                    "type": "image",
                    "source": "/api/images/<image-file>",
                    "path": "<attachment-path>",
                }],
            },
        }),
    );
}

#[rstest]
#[tokio::test]
async fn send_message_removes_saved_files_when_runtime_fails(action_context: ActionContext) {
    action_context.save_session(&session("sample-session"));
    action_context.set_message_error("message transport failed");
    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({
                "content": "Inspect this file",
                "attachments": [{
                    "name": "design.html",
                    "mimeType": "text/html",
                    "size": 9,
                    "data": "TW9jayBIVE1M",
                }],
            }),
        ))
        .await
        .unwrap();

    let mut response = response_snapshot(response, &action_context).await;
    let message = response["calls"][0]["content"]
        .as_str()
        .unwrap()
        .to_string();
    let path_line = message
        .lines()
        .rev()
        .find(|line| line.starts_with("- "))
        .unwrap_or_default();
    let path = path_line.strip_prefix("- ").unwrap_or_default();
    let path_is_absolute = PathBuf::from(path).is_absolute();
    response["calls"][0]["content"] = message.replace(path, "<attachment-path>").into();
    let files_left = std::fs::read_dir(action_context.temp_dir.path().join("attachments"))
        .map(|entries| entries.count())
        .unwrap_or_default();
    let actual = json!({
        "response": response,
        "queuedPrompts": normalized_queued_prompts(
            &action_context,
            "sample-session",
            None,
        ),
        "pathIsAbsolute": path_is_absolute,
        "filesLeft": files_left,
    });
    let expected_message = indoc::indoc! {"
        Inspect this file

        Attached file(s):
        - <attachment-path>
    "}
    .trim_end();
    assert_eq!(
        actual,
        json!({
            "response": {
                "status": StatusCode::BAD_GATEWAY.as_u16(),
                "body": { "error": "message transport failed" },
                "calls": [{
                    "kind": "message",
                    "sessionId": "sample-session",
                    "content": expected_message,
                }],
            },
            "queuedPrompts": [],
            "pathIsAbsolute": true,
            "filesLeft": 0,
        }),
    );
}

#[rstest]
#[case::oversized(
    vec![("large.bin", attachments::MAX_ATTACHMENT_BYTES + 1)],
    "file attachments exceed the 50 MiB limit"
)]
#[case::too_many_attachments(
    vec![("file.bin", 0); attachments::MAX_ATTACHMENTS_PER_MESSAGE + 1],
    "a message cannot include more than 16 file attachments"
)]
#[case::cumulative_size(
    vec![("large-a.bin", 30 * 1024 * 1024), ("large-b.bin", 21 * 1024 * 1024)],
    "file attachments exceed the 50 MiB limit"
)]
#[tokio::test]
async fn send_message_rejects_invalid_file_attachments(
    #[case] attachments: Vec<(&str, usize)>,
    #[case] error: &str,
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));

    let files = attachments
        .iter()
        .map(|(name, size)| json!({ "name": name, "mimeType": "application/octet-stream", "size": size, "data": "" }))
        .collect::<Vec<_>>();
    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({
                "content": "Inspect this file",
                "attachments": files,
            }),
        ))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::BAD_REQUEST.as_u16(),
            "body": { "error": error },
            "calls": [],
        }),
    );
}

#[rstest]
#[tokio::test]
async fn send_message_rejects_whitespace_without_calling_runtime(action_context: ActionContext) {
    action_context.save_session(&session("sample-session"));

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/messages",
            json!({ "content": "  \n " }),
        ))
        .await
        .unwrap();

    assert_eq!(
        response_snapshot(response, &action_context).await,
        json!({
            "status": StatusCode::BAD_REQUEST.as_u16(),
            "body": { "error": "message must not be empty" },
            "calls": [],
        }),
    );
}
#[rstest]
#[case::not_registered("not-stored")]
#[case::invalid_id("bad..id")]
#[tokio::test]
async fn unknown_session_is_not_found_without_calling_runtime(
    #[case] id: &str,
    action_context: ActionContext,
) {
    let response = action_context
        .router()
        .oneshot(post(
            &format!("/sessions/{id}/messages"),
            json!({ "content": "hello" }),
        ))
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
