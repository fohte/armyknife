use axum::body::to_bytes;
use axum::http::StatusCode;
use chrono::{TimeZone, Utc};
use indoc::indoc;
use rstest::rstest;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::{ActionContext, action_context, post, post_empty, session};
use crate::commands::agent::store;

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
                attachments: Vec::new(),
                resolved: false,
                receiver_pid: Some(4242),
                sent_at: Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
            }],
            vec![json!({
                "kind": "message",
                "sessionId": "sample-session",
                "content": indoc! {"
                    <user-marker>
                    This message was sent by the human user in armyknife watch-web, either as a message or an action notification.
                    Retry the fixture request.
                    <!-- armyknife-queued-prompt-id:<new-message> -->
                "},
            })],
        ),
    );
}
