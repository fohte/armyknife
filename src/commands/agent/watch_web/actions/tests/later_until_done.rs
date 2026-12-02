use std::sync::{Arc, Mutex};

use chrono::{TimeZone, Utc};
use rstest::rstest;
use serde_json::json;

use super::{ActionContext, action_context, session};
use crate::commands::agent::store::{
    self, PermissionRequestDecision, PermissionRequestWait, WatchWebActionEventKind,
};
use crate::commands::agent::types::{Engine, SessionStatus};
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
        "Later until https://github.com/sample-team/example-repo/pull/42".to_owned(),
        runtime,
    )
    .await
    .unwrap();

    let mut prompts =
        store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    let message_id = prompts[0].message_id.clone().unwrap();
    for prompt in &mut prompts {
        prompt.message_id = Some("<message-id>".to_owned());
        prompt.sent_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    }
    let mut calls = action_context.runtime.calls.lock().unwrap().clone();
    for call in &mut calls {
        let content = call["content"].as_str().unwrap();
        call["content"] = json!(content.replace(&message_id, "<message-id>"));
    }

    assert_eq!(
        (prompts, calls),
        (
            vec![store::WatchWebQueuedPrompt {
                id: 1,
                message_id: Some("<message-id>".to_owned()),
                content: "Later until https://github.com/sample-team/example-repo/pull/42"
                    .to_owned(),
                action_event_kind: Some(WatchWebActionEventKind::LaterUntilDone),
                attachments: Vec::new(),
                resolved: false,
                receiver_pid: None,
                sent_at: Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
            }],
            vec![json!({
                "kind": "message",
                "sessionId": "sample-session",
                "content": crate::commands::agent::watch_web::messages::queued_prompt::add_id_marker(
                    STOP_MESSAGE,
                    "<message-id>",
                ),
            })],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn later_until_done_answers_only_a_pending_question_before_sending_the_stop_message(
    action_context: ActionContext,
) {
    let mut session = session("sample-session");
    action_context.save_session(&session);
    let question_input = json!({"questions": [{"question": "Which option?"}]});
    let bash_input = json!({"command": "printf sample"});
    action_context.save_pending_permission_request_with_input(
        &mut session,
        "main",
        "question-request-main",
        "AskUserQuestion",
        &question_input,
    );
    action_context.save_pending_permission_request_with_input(
        &mut session,
        "agent:1",
        "bash-request-agent-1",
        "Bash",
        &bash_input,
    );
    let session = action_context.load_session("sample-session");
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let observed_at_delivery = Arc::new(Mutex::new(None));
    let observed_for_delivery = Arc::clone(&observed_at_delivery);
    let sessions_dir_for_delivery = sessions_dir.clone();
    action_context.set_after_message(move || {
        let mut waiter = store::PermissionRequestWaiter::open(&sessions_dir_for_delivery).unwrap();
        let question = waiter
            .poll("sample-session", "main", "question-request-main")
            .unwrap();
        let bash = waiter
            .poll("sample-session", "agent:1", "bash-request-agent-1")
            .unwrap();
        *observed_for_delivery.lock().unwrap() = Some((question, bash));
    });
    let runtime: Arc<dyn super::super::ActionRuntime> = action_context.runtime.clone();

    send_stop_message_with_runtime(
        session,
        sessions_dir.clone(),
        "Later until task 42".to_owned(),
        runtime,
    )
    .await
    .unwrap();

    let mut prompts =
        store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    let message_id = prompts[0].message_id.clone().unwrap();
    for prompt in &mut prompts {
        prompt.message_id = Some("<message-id>".to_owned());
        prompt.sent_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    }
    let marker = store::watch_web_user_marker_from(&sessions_dir, "sample-session")
        .unwrap()
        .unwrap();
    let mut calls = action_context.runtime.calls.lock().unwrap().clone();
    for call in &mut calls {
        let content = call["content"].as_str().unwrap();
        let content =
            crate::commands::agent::watch_web_user_marker::strip_message(&marker, content).unwrap();
        call["content"] = json!(content.replace(&message_id, "<message-id>"));
    }

    assert_eq!(
        (observed_at_delivery.lock().unwrap().clone(), prompts, calls,),
        (
            Some((
                PermissionRequestWait::Decision {
                    decision: PermissionRequestDecision::Deny {
                        message: "The user asked the session to wait in Later.".to_owned(),
                        interrupt: false,
                    },
                    tool_input: question_input,
                    answers: None,
                },
                PermissionRequestWait::Pending,
            )),
            vec![store::WatchWebQueuedPrompt {
                id: 1,
                message_id: Some("<message-id>".to_owned()),
                content: "Later until task 42".to_owned(),
                action_event_kind: Some(WatchWebActionEventKind::LaterUntilDone),
                attachments: Vec::new(),
                resolved: false,
                receiver_pid: Some(4242),
                sent_at: Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
            }],
            vec![json!({
                "kind": "message",
                "sessionId": "sample-session",
                "content": crate::commands::agent::watch_web::messages::queued_prompt::add_id_marker(
                    STOP_MESSAGE,
                    "<message-id>",
                ),
            })],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn later_until_done_records_a_divider_without_waking_an_inactive_session(
    action_context: ActionContext,
) {
    let mut session = session("sample-session");
    session.status = SessionStatus::Stopped;
    action_context.save_session(&session);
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

    let mut prompts =
        store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    for prompt in &mut prompts {
        prompt.message_id = Some("<message-id>".to_owned());
        prompt.sent_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    }

    assert_eq!(
        (
            prompts,
            action_context.runtime.calls.lock().unwrap().clone(),
        ),
        (
            vec![store::WatchWebQueuedPrompt {
                id: 1,
                message_id: Some("<message-id>".to_owned()),
                content: "Later until task 42".to_owned(),
                action_event_kind: Some(WatchWebActionEventKind::LaterUntilDone),
                attachments: Vec::new(),
                resolved: false,
                receiver_pid: None,
                sent_at: Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
            }],
            Vec::new(),
        ),
    );
}
