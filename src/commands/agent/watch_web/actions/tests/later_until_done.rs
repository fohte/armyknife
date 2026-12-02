use std::sync::Arc;

use rstest::rstest;

use super::{ActionContext, action_context, session};
use crate::commands::agent::store::{
    self, PermissionRequestDecision, PermissionRequestWait, WatchWebActionEventKind,
};
use crate::commands::agent::types::Engine;
use crate::commands::agent::watch_web::actions::later_until_done::send_stop_message_with_runtime;

const STOP_MESSAGE: &str = "Stop working now and wait until you receive another message.";

#[rstest]
#[tokio::test]
async fn later_until_done_sends_the_stop_message_and_records_its_divider(
    action_context: ActionContext,
) {
    let mut session = session("sample-session");
    session.engine = Engine::Codex;
    action_context.save_session(&session);
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let runtime: Arc<dyn super::super::ActionRuntime> = action_context.runtime.clone();

    send_stop_message_with_runtime(
        session,
        sessions_dir.clone(),
        "Later until https://github.com/example-team/sample-repo/pull/42".to_owned(),
        runtime,
    )
    .await
    .unwrap();

    let prompts = store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    let prompt = prompts.first().unwrap();
    let message_id = prompt.message_id.as_deref().unwrap();
    let sent_message = action_context.runtime.calls.lock().unwrap()[0]["content"]
        .as_str()
        .unwrap()
        .to_owned();

    assert_eq!(
        (
            prompt.content.clone(),
            prompt.action_event_kind,
            sent_message,
        ),
        (
            "Later until https://github.com/example-team/sample-repo/pull/42".to_owned(),
            Some(WatchWebActionEventKind::LaterUntilDone),
            format!("{STOP_MESSAGE}\n<!-- armyknife-queued-prompt-id:{message_id} -->"),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn later_until_done_answers_a_pending_question_before_sending_the_stop_message(
    action_context: ActionContext,
) {
    let mut session = session("sample-session");
    action_context.save_session(&session);
    action_context.save_pending_permission_request_with_input(
        &mut session,
        "main",
        "question-request-main",
        "AskUserQuestion",
        &serde_json::json!({"questions": [{"question": "Which option?"}]}),
    );
    let session = action_context.load_session("sample-session");
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let runtime: Arc<dyn super::super::ActionRuntime> = action_context.runtime.clone();

    send_stop_message_with_runtime(
        session,
        sessions_dir.clone(),
        "Later until task 42".to_owned(),
        runtime,
    )
    .await
    .unwrap();
    let mut waiter = store::PermissionRequestWaiter::open(&sessions_dir).unwrap();
    let decision = waiter
        .poll("sample-session", "main", "question-request-main")
        .unwrap();
    let prompt = store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    let marker = store::watch_web_user_marker_from(&sessions_dir, "sample-session")
        .unwrap()
        .unwrap();
    let sent_content = action_context.runtime.calls.lock().unwrap()[0]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    let sent_content = sent_content
        .split("\n<!-- armyknife-queued-prompt-id:")
        .next()
        .unwrap()
        .to_owned();
    let sent_content =
        crate::commands::agent::watch_web_user_marker::strip_message(&marker, &sent_content)
            .unwrap()
            .to_owned();

    assert_eq!(
        (
            decision,
            prompt[0].content.clone(),
            prompt[0].action_event_kind,
            sent_content,
        ),
        (
            PermissionRequestWait::Decision {
                decision: PermissionRequestDecision::Deny {
                    message: "The user asked the session to wait in Later.".to_owned(),
                    interrupt: false,
                },
                tool_input: serde_json::json!({"questions": [{"question": "Which option?"}]}),
                answers: None,
            },
            "Later until task 42".to_owned(),
            Some(WatchWebActionEventKind::LaterUntilDone),
            STOP_MESSAGE.to_owned(),
        ),
    );
}
