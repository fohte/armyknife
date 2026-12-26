use axum::body::to_bytes;
use axum::http::StatusCode;
use chrono::{TimeZone, Utc};
use indoc::indoc;
use rstest::rstest;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::{ActionContext, action_context, post, post_empty, response_snapshot, session};
use crate::commands::agent::store::{self, WatchWebPromptHold, held_prompts};
use crate::commands::agent::types::Engine;

const LATER_UNTIL_DONE_STOP_MESSAGE: &str =
    "Stop working now and wait until you receive another message.";

fn insert_undelivered_prompt(
    context: &ActionContext,
    attachments: &[store::WatchWebQueuedAttachment],
) -> i64 {
    let sessions_dir = context.temp_dir.path().join("sessions");
    let prompt_id = store::insert_watch_web_queued_prompt_from(
        &sessions_dir,
        "sample-session",
        "11111111-1111-4111-8111-111111111111",
        "Retry the fixture request.",
        attachments,
        None,
        Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
    )
    .unwrap();
    store::set_watch_web_queued_prompt_receiver_pid_from(
        &sessions_dir,
        "sample-session",
        prompt_id,
        4242,
    )
    .unwrap();
    prompt_id
}

fn insert_unconfirmed_replacement(
    context: &ActionContext,
    source_prompt_id: i64,
    attachments: &[store::WatchWebQueuedAttachment],
) {
    let sessions_dir = context.temp_dir.path().join("sessions");
    let replacement_message_id = "22222222-2222-4222-8222-222222222222";
    store::set_watch_web_queued_prompt_resend_message_id_from(
        &sessions_dir,
        "sample-session",
        source_prompt_id,
        replacement_message_id,
    )
    .unwrap();
    store::insert_watch_web_queued_prompt_from(
        &sessions_dir,
        "sample-session",
        replacement_message_id,
        "Retry the fixture request.",
        attachments,
        None,
        Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
    )
    .unwrap();
}

#[rstest]
#[tokio::test]
async fn discard_removes_an_undelivered_prompt(action_context: ActionContext) {
    action_context.save_session(&session("sample-session"));
    let attachment_path = action_context
        .temp_dir
        .path()
        .join("attachments/fixture-file.txt");
    std::fs::create_dir_all(attachment_path.parent().unwrap()).unwrap();
    std::fs::write(&attachment_path, "fixture content").unwrap();
    insert_undelivered_prompt(
        &action_context,
        &[store::WatchWebQueuedAttachment::File {
            name: "fixture-file.txt".to_owned(),
            path: Some(attachment_path.to_string_lossy().into_owned()),
        }],
    );
    let response = action_context
        .router()
        .oneshot(post_empty(
            "/sessions/sample-session/queued-prompts/11111111-1111-4111-8111-111111111111/discard",
        ))
        .await
        .unwrap();
    let prompts = store::watch_web_queued_prompts_from(
        &action_context.temp_dir.path().join("sessions"),
        "sample-session",
    )
    .unwrap();

    assert_eq!(
        (response.status(), prompts, attachment_path.exists()),
        (StatusCode::OK, Vec::new(), false),
    );
}

#[rstest]
#[tokio::test]
async fn discard_removes_source_when_replacement_has_no_receiver_pid(
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));
    let attachment_path = action_context
        .temp_dir
        .path()
        .join("attachments/fixture-file.txt");
    std::fs::create_dir_all(attachment_path.parent().unwrap()).unwrap();
    std::fs::write(&attachment_path, "fixture content").unwrap();
    let attachments = [store::WatchWebQueuedAttachment::File {
        name: "fixture-file.txt".to_owned(),
        path: Some(attachment_path.to_string_lossy().into_owned()),
    }];
    let source_prompt_id = insert_undelivered_prompt(&action_context, &attachments);
    insert_unconfirmed_replacement(&action_context, source_prompt_id, &attachments);
    let response = action_context
        .router()
        .oneshot(post_empty(
            "/sessions/sample-session/queued-prompts/11111111-1111-4111-8111-111111111111/discard",
        ))
        .await
        .unwrap();
    let mut prompts = store::watch_web_queued_prompts_from(
        &action_context.temp_dir.path().join("sessions"),
        "sample-session",
    )
    .unwrap();
    for prompt in &mut prompts {
        for attachment in &mut prompt.attachments {
            match attachment {
                store::WatchWebQueuedAttachment::Image { path, .. }
                | store::WatchWebQueuedAttachment::File { path, .. } => {
                    if path.is_some() {
                        *path = Some("<attachment-path>".to_owned());
                    }
                }
            }
        }
    }

    assert_eq!(
        (response.status(), prompts, attachment_path.exists()),
        (
            StatusCode::OK,
            vec![store::WatchWebQueuedPrompt {
                id: 2,
                message_id: Some("22222222-2222-4222-8222-222222222222".to_owned()),
                content: "Retry the fixture request.".to_owned(),
                action_event_kind: None,
                action_event_data: None,
                attachments: vec![store::WatchWebQueuedAttachment::File {
                    name: "fixture-file.txt".to_owned(),
                    path: Some("<attachment-path>".to_owned()),
                }],
                resolved: false,
                receiver_pid: None,
                sent_at: Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
                hold: None,
            }],
            true,
        ),
    );
}

#[rstest]
#[tokio::test]
async fn discard_rejects_a_prompt_while_its_receiver_is_alive(action_context: ActionContext) {
    action_context.save_session(&session("sample-session"));
    *action_context.process_is_alive.lock().unwrap() = true;
    *action_context.current_peer_pid.lock().unwrap() = Some(4242);
    insert_undelivered_prompt(&action_context, &[]);
    let response = action_context
        .router()
        .oneshot(post_empty(
            "/sessions/sample-session/queued-prompts/11111111-1111-4111-8111-111111111111/discard",
        ))
        .await
        .unwrap();
    let prompts = store::watch_web_queued_prompts_from(
        &action_context.temp_dir.path().join("sessions"),
        "sample-session",
    )
    .unwrap();

    assert_eq!(
        (response.status(), prompts),
        (
            StatusCode::CONFLICT,
            vec![store::WatchWebQueuedPrompt {
                id: 1,
                message_id: Some("11111111-1111-4111-8111-111111111111".to_owned()),
                content: "Retry the fixture request.".to_owned(),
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
async fn resend_delivers_an_undelivered_prompt_under_a_new_id(action_context: ActionContext) {
    action_context.save_session(&session("sample-session"));
    insert_undelivered_prompt(&action_context, &[]);
    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/queued-prompts/11111111-1111-4111-8111-111111111111/resend",
            json!({}),
        ))
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let mut body: Value = serde_json::from_slice(&body).unwrap();
    let new_message_id = body["queuedPromptId"].as_str().unwrap().to_owned();
    let used_new_id = new_message_id != "11111111-1111-4111-8111-111111111111";
    body["queuedPromptId"] = json!("<new-message>");
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let marker = store::watch_web_user_marker_from(&sessions_dir, "sample-session")
        .unwrap()
        .unwrap();
    let mut prompts =
        store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    for prompt in &mut prompts {
        prompt.id = 0;
        prompt.message_id = Some("<new-message>".to_owned());
        prompt.sent_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    }
    let calls = action_context.runtime.calls.lock().unwrap().clone();
    let calls = calls
        .into_iter()
        .map(|mut call| {
            let content = call["content"].as_str().unwrap();
            call["content"] = json!(
                content
                    .replace(&marker, "<user-marker>")
                    .replace(&new_message_id, "<new-message>")
            );
            call
        })
        .collect::<Vec<_>>();

    assert_eq!(
        (status, used_new_id, body, prompts, calls),
        (
            StatusCode::OK,
            true,
            json!({ "ok": true, "queuedPromptId": "<new-message>" }),
            vec![store::WatchWebQueuedPrompt {
                id: 0,
                message_id: Some("<new-message>".to_owned()),
                content: "Retry the fixture request.".to_owned(),
                action_event_kind: None,
                action_event_data: None,
                attachments: Vec::new(),
                resolved: false,
                receiver_pid: Some(4242),
                sent_at: Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
                hold: None,
            }],
            vec![json!({
                "kind": "message",
                "sessionId": "sample-session",
                "content": indoc! {"
                    <user-marker>
                    This message was sent by the human user in armyknife watch-web, either as a message or an action notification.
                    Retry the fixture request.
                    <!-- armyknife-queued-prompt-id:<new-message> -->
                "}
                .trim_end(),
            })],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn resend_cleans_up_source_when_replacement_has_no_receiver_pid(
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));
    let source_prompt_id = insert_undelivered_prompt(&action_context, &[]);
    insert_unconfirmed_replacement(&action_context, source_prompt_id, &[]);
    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/queued-prompts/11111111-1111-4111-8111-111111111111/resend",
            json!({}),
        ))
        .await
        .unwrap();
    let response = response_snapshot(response, &action_context).await;
    let prompts = store::watch_web_queued_prompts_from(
        &action_context.temp_dir.path().join("sessions"),
        "sample-session",
    )
    .unwrap();

    assert_eq!(
        (response, prompts),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": [],
            }),
            vec![store::WatchWebQueuedPrompt {
                id: 2,
                message_id: Some("22222222-2222-4222-8222-222222222222".to_owned()),
                content: "Retry the fixture request.".to_owned(),
                action_event_kind: None,
                action_event_data: None,
                attachments: Vec::new(),
                resolved: false,
                receiver_pid: None,
                sent_at: Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
                hold: None,
            }],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn resend_preserves_action_event_tags(action_context: ActionContext) {
    action_context.save_session(&session("sample-session"));
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let prompt_id = store::insert_watch_web_queued_prompt_from(
        &sessions_dir,
        "sample-session",
        "11111111-1111-4111-8111-111111111111",
        "Vibe mode turned on",
        &[],
        Some(store::WatchWebActionEventKind::VibeModeOn),
        Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
    )
    .unwrap();
    store::set_watch_web_queued_prompt_receiver_pid_from(
        &sessions_dir,
        "sample-session",
        prompt_id,
        4242,
    )
    .unwrap();
    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/queued-prompts/11111111-1111-4111-8111-111111111111/resend",
            json!({}),
        ))
        .await
        .unwrap();
    let response = response_snapshot(response, &action_context).await;
    let mut prompts =
        store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    for prompt in &mut prompts {
        prompt.id = 0;
        prompt.message_id = Some("<replacement-message>".to_owned());
        prompt.sent_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    }

    assert_eq!(
        (response, prompts),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": [{
                    "kind": "message",
                    "sessionId": "sample-session",
                    "content": "<armyknife-vibe-mode-on>watch-web からユーザーが vibe mode を on にしました。</armyknife-vibe-mode-on>",
                }],
            }),
            vec![store::WatchWebQueuedPrompt {
                id: 0,
                message_id: Some("<replacement-message>".to_owned()),
                content: "Vibe mode turned on".to_owned(),
                action_event_kind: Some(store::WatchWebActionEventKind::VibeModeOn),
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
async fn resend_preserves_the_resolved_todo_and_its_attachment(action_context: ActionContext) {
    action_context.save_session(&session("sample-session"));
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let attachment_path = action_context
        .temp_dir
        .path()
        .join("attachments/fixture-file.txt");
    std::fs::create_dir_all(attachment_path.parent().unwrap()).unwrap();
    std::fs::write(&attachment_path, "fixture content").unwrap();
    let attachments = vec![store::WatchWebQueuedAttachment::File {
        name: "fixture-file.txt".to_owned(),
        path: Some(attachment_path.to_string_lossy().into_owned()),
    }];
    let todo = store::WatchWebTodoEventData {
        seq: 2,
        title: "Check the page".to_owned(),
        resolution: store::TodoResolution::Rejected,
        comment: Some("No longer needed.".to_owned()),
    };
    let prompt_id = store::insert_watch_web_todo_event_from(
        &sessions_dir,
        "sample-session",
        "11111111-1111-4111-8111-111111111111",
        "The user rejected the to-do: Check the page. No longer needed.",
        &attachments,
        (store::WatchWebActionEventKind::TodoRejected, &todo),
        Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
    )
    .unwrap();
    store::set_watch_web_queued_prompt_receiver_pid_from(
        &sessions_dir,
        "sample-session",
        prompt_id,
        4242,
    )
    .unwrap();

    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/queued-prompts/11111111-1111-4111-8111-111111111111/resend",
            json!({}),
        ))
        .await
        .unwrap();
    let mut response = response_snapshot(response, &action_context).await;
    response["calls"][0]["content"] = response["calls"][0]["content"]
        .as_str()
        .unwrap()
        .replace(&*attachment_path.to_string_lossy(), "<attachment-path>")
        .into();
    let mut prompts =
        store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    for prompt in &mut prompts {
        prompt.id = 0;
        prompt.message_id = Some("<replacement-message>".to_owned());
        prompt.sent_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    }

    assert_eq!(
        (response, prompts),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": [{
                    "kind": "message",
                    "sessionId": "sample-session",
                    "content": indoc! {"
                        <armyknife-todo-rejected>The user rejected the to-do: Check the page. No longer needed.</armyknife-todo-rejected>

                        Attached file(s):
                        - <attachment-path>"},
                }],
            }),
            vec![store::WatchWebQueuedPrompt {
                id: 0,
                message_id: Some("<replacement-message>".to_owned()),
                content: "The user rejected the to-do: Check the page. No longer needed."
                    .to_owned(),
                action_event_kind: Some(store::WatchWebActionEventKind::TodoRejected),
                action_event_data: Some(store::WatchWebPromptEventData::Todo(todo)),
                attachments,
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
async fn resend_later_until_done_sends_the_stop_message_and_preserves_the_divider(
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let set_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    let event_data = store::WatchWebActionEventData {
        targets: vec![store::WatchWebWaitTarget {
            id: "fixture-task-id".to_owned(),
            kind: store::WatchWebWaitTargetKind::TqTask,
            reference: "fixture-task-id".to_owned(),
            title: "Fixture task".to_owned(),
            url: None,
            state: "waiting".to_owned(),
            condition: None,
        }],
        set_at,
        attempted_question_request_ids: Vec::new(),
        sent_question_request_ids: Vec::new(),
        recorded_without_delivery: false,
    };
    let prompt_id = store::insert_watch_web_later_until_done_event_from(
        &sessions_dir,
        "sample-session",
        "11111111-1111-4111-8111-111111111111",
        "Later until Fixture task",
        &event_data,
    )
    .unwrap();
    store::set_watch_web_queued_prompt_receiver_pid_from(
        &sessions_dir,
        "sample-session",
        prompt_id,
        4242,
    )
    .unwrap();
    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/queued-prompts/11111111-1111-4111-8111-111111111111/resend",
            json!({}),
        ))
        .await
        .unwrap();
    let response = response_snapshot(response, &action_context).await;
    let mut prompts =
        store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    for prompt in &mut prompts {
        prompt.id = 0;
        prompt.message_id = Some("<replacement-message>".to_owned());
        prompt.sent_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    }

    assert_eq!(
        (response, prompts),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": [{
                    "kind": "message",
                    "sessionId": "sample-session",
                    "content": LATER_UNTIL_DONE_STOP_MESSAGE,
                }],
            }),
            vec![store::WatchWebQueuedPrompt {
                id: 0,
                message_id: Some("<replacement-message>".to_owned()),
                content: "Later until Fixture task".to_owned(),
                action_event_kind: Some(store::WatchWebActionEventKind::LaterUntilDone),
                action_event_data: Some(store::WatchWebPromptEventData::LaterUntilDone(event_data)),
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
async fn resend_preserves_the_original_prompt_and_attachment_when_delivery_fails(
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));
    action_context.set_message_error("delivery failed");
    let attachment_path = action_context
        .temp_dir
        .path()
        .join("attachments/fixture-file.txt");
    std::fs::create_dir_all(attachment_path.parent().unwrap()).unwrap();
    std::fs::write(&attachment_path, "fixture content").unwrap();
    insert_undelivered_prompt(
        &action_context,
        &[store::WatchWebQueuedAttachment::File {
            name: "fixture-file.txt".to_owned(),
            path: Some(attachment_path.to_string_lossy().into_owned()),
        }],
    );
    let response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/queued-prompts/11111111-1111-4111-8111-111111111111/resend",
            json!({}),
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
        prompt.sent_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
        if let Some(store::WatchWebQueuedAttachment::File { path, .. }) =
            prompt.attachments.first_mut()
        {
            *path = Some("<attachment-path>".to_owned());
        }
    }
    let call_count = action_context.runtime.calls.lock().unwrap().len();

    assert_eq!(
        (
            response.status(),
            prompts,
            attachment_path.exists(),
            call_count,
        ),
        (
            StatusCode::BAD_GATEWAY,
            vec![store::WatchWebQueuedPrompt {
                id: 0,
                message_id: Some("11111111-1111-4111-8111-111111111111".to_owned()),
                content: "Retry the fixture request.".to_owned(),
                action_event_kind: None,
                action_event_data: None,
                attachments: vec![store::WatchWebQueuedAttachment::File {
                    name: "fixture-file.txt".to_owned(),
                    path: Some("<attachment-path>".to_owned()),
                }],
                resolved: false,
                receiver_pid: Some(4242),
                sent_at: Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
                hold: None,
            }],
            true,
            1,
        ),
    );
}

enum ResendOutcome {
    Sent,
    Failed,
    FailedButReceived,
}

#[rstest]
#[case::sent(ResendOutcome::Sent)]
#[case::failed(ResendOutcome::Failed)]
#[case::failed_but_received(ResendOutcome::FailedButReceived)]
#[tokio::test]
async fn resend_finishes_whether_or_not_the_request_is_dropped(
    #[case] outcome: ResendOutcome,
    #[values(Engine::Claude, Engine::Codex)] engine: Engine,
    #[values(false, true)] dropped: bool,
    action_context: ActionContext,
) {
    const SOURCE_ID: &str = "11111111-1111-4111-8111-111111111111";
    const RESENT_ID: &str = "22222222-2222-4222-8222-222222222222";

    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let transcript = action_context.temp_dir.path().join("transcript.jsonl");
    let line = match outcome {
        ResendOutcome::FailedButReceived => {
            format!(r#"{{"content":"<!-- armyknife-queued-prompt-id:{RESENT_ID} -->"}}"#)
        }
        ResendOutcome::Sent | ResendOutcome::Failed => "{}".to_owned(),
    };
    std::fs::write(&transcript, line).unwrap();
    let mut session = session("sample-session");
    session.engine = engine;
    session.transcript_path = Some(transcript);
    action_context.save_session(&session);
    let attachment_path = action_context.temp_dir.path().join("fixture-file.txt");
    std::fs::write(&attachment_path, "fixture content").unwrap();
    let source_prompt_id = insert_undelivered_prompt(
        &action_context,
        &[store::WatchWebQueuedAttachment::File {
            name: "fixture-file.txt".to_owned(),
            path: Some(attachment_path.to_string_lossy().into_owned()),
        }],
    );
    // A Codex message can be resent only when it is marked as undelivered.
    let source_hold = (engine == Engine::Codex).then_some(WatchWebPromptHold::Undelivered);
    if source_hold.is_some() {
        held_prompts::mark_undelivered(&sessions_dir, "sample-session", source_prompt_id).unwrap();
    }
    store::set_watch_web_queued_prompt_resend_message_id_from(
        &sessions_dir,
        "sample-session",
        source_prompt_id,
        RESENT_ID,
    )
    .unwrap();
    if !matches!(outcome, ResendOutcome::Sent) {
        action_context.set_message_error("fixture delivery failure");
    }
    let request = post(
        &format!("/sessions/sample-session/queued-prompts/{SOURCE_ID}/resend"),
        json!({}),
    );

    let status = if dropped {
        let (started, release) = action_context.block_next_message();
        let sender = tokio::spawn(action_context.router().oneshot(request));
        started.await.unwrap();
        sender.abort();
        assert!(sender.await.is_err_and(|error| error.is_cancelled()));
        release.send(()).unwrap();
        None
    } else {
        let response = action_context.router().oneshot(request).await.unwrap();
        Some(response.status())
    };
    // The resend holds the lock until it has finished.
    let _guard = super::super::messages::lock_session_action(
        &action_context.session_action_locks,
        "sample-session",
    )
    .await;

    let mut prompts =
        store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    for prompt in &mut prompts {
        prompt.id = 0;
        prompt.sent_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    }
    let (expected_status, message_id, hold, receiver_pid) = match outcome {
        ResendOutcome::Sent => (
            StatusCode::OK,
            RESENT_ID,
            None,
            (engine == Engine::Claude).then_some(4242),
        ),
        ResendOutcome::Failed => (StatusCode::BAD_GATEWAY, SOURCE_ID, source_hold, Some(4242)),
        ResendOutcome::FailedButReceived => (StatusCode::OK, RESENT_ID, None, None),
    };

    assert_eq!(
        (status, prompts, attachment_path.exists()),
        (
            (!dropped).then_some(expected_status),
            vec![store::WatchWebQueuedPrompt {
                id: 0,
                message_id: Some(message_id.to_owned()),
                content: "Retry the fixture request.".to_owned(),
                action_event_kind: None,
                action_event_data: None,
                attachments: vec![store::WatchWebQueuedAttachment::File {
                    name: "fixture-file.txt".to_owned(),
                    path: Some(attachment_path.to_string_lossy().into_owned()),
                }],
                resolved: false,
                receiver_pid,
                sent_at: Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
                hold,
            }],
            true,
        ),
    );
}

#[rstest]
#[tokio::test]
async fn resend_does_not_deliver_twice_when_old_prompt_cleanup_fails(
    action_context: ActionContext,
) {
    action_context.save_session(&session("sample-session"));
    let old_prompt_id = insert_undelivered_prompt(&action_context, &[]);
    let database_path = action_context.temp_dir.path().join("sessions/sessions.db");
    let database = rusqlite::Connection::open(&database_path).unwrap();
    database
        .execute_batch(&format!(
            "CREATE TRIGGER fail_source_prompt_delete
             BEFORE DELETE ON watch_web_queued_prompt
             WHEN OLD.id = {old_prompt_id}
             BEGIN
                 SELECT RAISE(FAIL, 'cleanup unavailable');
             END;"
        ))
        .unwrap();
    drop(database);
    let first_response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/queued-prompts/11111111-1111-4111-8111-111111111111/resend",
            json!({}),
        ))
        .await
        .unwrap();
    let database = rusqlite::Connection::open(&database_path).unwrap();
    database
        .execute_batch("DROP TRIGGER fail_source_prompt_delete;")
        .unwrap();
    drop(database);
    let second_response = action_context
        .router()
        .oneshot(post(
            "/sessions/sample-session/queued-prompts/11111111-1111-4111-8111-111111111111/resend",
            json!({}),
        ))
        .await
        .unwrap();
    let response = response_snapshot(second_response, &action_context).await;
    let mut prompts = store::watch_web_queued_prompts_from(
        &action_context.temp_dir.path().join("sessions"),
        "sample-session",
    )
    .unwrap();
    for prompt in &mut prompts {
        prompt.id = 0;
        prompt.message_id = Some("<replacement-message>".to_owned());
        prompt.sent_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    }
    let call_count = action_context.runtime.calls.lock().unwrap().len();

    assert_eq!(
        (first_response.status(), response, prompts, call_count,),
        (
            StatusCode::BAD_GATEWAY,
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": [{
                    "kind": "message",
                    "sessionId": "sample-session",
                    "content": "Retry the fixture request.",
                }],
            }),
            vec![store::WatchWebQueuedPrompt {
                id: 0,
                message_id: Some("<replacement-message>".to_owned()),
                content: "Retry the fixture request.".to_owned(),
                action_event_kind: None,
                action_event_data: None,
                attachments: Vec::new(),
                resolved: false,
                receiver_pid: Some(4242),
                sent_at: Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
                hold: None,
            }],
            1,
        ),
    );
}
