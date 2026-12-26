use std::sync::{Arc, Mutex};

use chrono::{TimeZone, Utc};
use indoc::indoc;
use rstest::rstest;
use rusqlite::Connection;
use serde_json::json;

use super::super::tests::{ActionContext, action_context, session};
use super::send_stop_message_with_runtime;
use crate::commands::agent::store::{
    self, PermissionRequestDecision, PermissionRequestWait, WatchWebActionEventData,
    WatchWebActionEventKind, WatchWebPromptEventData, WatchWebWaitTarget, WatchWebWaitTargetKind,
};
use crate::commands::agent::types::{Engine, SessionStatus};

const STOP_MESSAGE: &str = "Stop working now and wait until you receive another message.";

fn event_data() -> WatchWebActionEventData {
    WatchWebActionEventData {
        targets: vec![WatchWebWaitTarget {
            id: "https://github.com/example-team/sample-repo/pull/23".to_owned(),
            kind: WatchWebWaitTargetKind::GithubPullRequest,
            reference: "https://github.com/example-team/sample-repo/pull/23".to_owned(),
            title: "Fixture pull request".to_owned(),
            url: Some("https://github.com/example-team/sample-repo/pull/23".to_owned()),
            state: "waiting".to_owned(),
            condition: None,
        }],
        set_at: Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
        attempted_question_request_ids: Vec::new(),
        sent_question_request_ids: Vec::new(),
        recorded_without_delivery: false,
    }
}

#[rstest]
#[tokio::test]
async fn later_until_done_sends_the_stop_message_and_records_a_structured_divider(
    action_context: ActionContext,
) {
    let mut session = session("sample-session");
    session.engine = Engine::Codex;
    action_context.save_session(&session);
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let runtime: Arc<dyn super::super::ActionRuntime> = action_context.runtime.clone();
    let event_data = event_data();

    send_stop_message_with_runtime(session, sessions_dir.clone(), event_data.clone(), runtime)
        .await
        .unwrap();

    let mut prompts =
        store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    let message_id = prompts[0].message_id.clone().unwrap();
    for prompt in &mut prompts {
        prompt.message_id = Some("<message-id>".to_owned());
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
                content: "Later until Fixture pull request".to_owned(),
                action_event_kind: Some(WatchWebActionEventKind::LaterUntilDone),
                action_event_data: Some(WatchWebPromptEventData::LaterUntilDone(
                    event_data.clone()
                )),
                attachments: Vec::new(),
                resolved: false,
                receiver_pid: None,
                sent_at: event_data.set_at,
                hold: None,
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
async fn later_until_done_resolves_only_pending_questions_after_sending(
    action_context: ActionContext,
) {
    let mut session = session("sample-session");
    action_context.save_session(&session);
    let question_input = json!({"questions": [{"question": "Which option?"}]});
    let bash_input = json!({"command": "printf fixture"});
    action_context.save_pending_permission_request_with_input(
        &mut session,
        "main",
        "question-request-main",
        "AskUserQuestion",
        &question_input,
    );
    action_context.save_pending_permission_request_with_input(
        &mut session,
        "agent:2",
        "question-request-agent-2",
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
        let agent_question = waiter
            .poll("sample-session", "agent:2", "question-request-agent-2")
            .unwrap();
        let bash = waiter
            .poll("sample-session", "agent:1", "bash-request-agent-1")
            .unwrap();
        *observed_for_delivery.lock().unwrap() = Some((question, agent_question, bash));
    });
    let runtime: Arc<dyn super::super::ActionRuntime> = action_context.runtime.clone();

    send_stop_message_with_runtime(session, sessions_dir.clone(), event_data(), runtime)
        .await
        .unwrap();

    let mut waiter = store::PermissionRequestWaiter::open(&sessions_dir).unwrap();
    let question_after_delivery = waiter
        .poll("sample-session", "main", "question-request-main")
        .unwrap();
    let agent_question_after_delivery = waiter
        .poll("sample-session", "agent:2", "question-request-agent-2")
        .unwrap();
    let bash_after_delivery = waiter
        .poll("sample-session", "agent:1", "bash-request-agent-1")
        .unwrap();
    let mut prompts =
        store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    for prompt in &mut prompts {
        prompt.message_id = Some("<message-id>".to_owned());
    }

    assert_eq!(
        (
            observed_at_delivery.lock().unwrap().clone(),
            question_after_delivery,
            agent_question_after_delivery,
            bash_after_delivery,
            prompts,
        ),
        (
            Some((
                PermissionRequestWait::Pending,
                PermissionRequestWait::Pending,
                PermissionRequestWait::Pending
            )),
            PermissionRequestWait::Decision {
                tool_name: Some("AskUserQuestion".to_string()),
                decision: PermissionRequestDecision::Deny {
                    message: "The user asked the session to wait in Later.".to_owned(),
                    interrupt: false,
                },
                tool_input: question_input,
                answers: None,
            },
            PermissionRequestWait::Decision {
                tool_name: Some("AskUserQuestion".to_string()),
                decision: PermissionRequestDecision::Deny {
                    message: "The user asked the session to wait in Later.".to_owned(),
                    interrupt: false,
                },
                tool_input: json!({"questions": [{"question": "Which option?"}]}),
                answers: None,
            },
            PermissionRequestWait::Pending,
            vec![store::WatchWebQueuedPrompt {
                id: 1,
                message_id: Some("<message-id>".to_owned()),
                content: "Later until Fixture pull request".to_owned(),
                action_event_kind: Some(WatchWebActionEventKind::LaterUntilDone),
                action_event_data: Some(WatchWebPromptEventData::LaterUntilDone(
                    WatchWebActionEventData {
                        attempted_question_request_ids: vec![
                            "question-request-agent-2".to_owned(),
                            "question-request-main".to_owned(),
                        ],
                        sent_question_request_ids: vec![
                            "question-request-agent-2".to_owned(),
                            "question-request-main".to_owned(),
                        ],
                        ..event_data()
                    }
                )),
                attachments: Vec::new(),
                resolved: false,
                receiver_pid: Some(4242),
                sent_at: event_data().set_at,
                hold: None,
            }],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn later_until_done_resolves_the_question_when_delivery_metadata_cannot_be_saved(
    action_context: ActionContext,
) {
    let mut session = session("sample-session");
    action_context.save_session(&session);
    action_context.save_pending_permission_request_with_input(
        &mut session,
        "main",
        "question-request-main",
        "AskUserQuestion",
        &json!({"questions": [{"question": "Which option?"}]}),
    );
    let session = action_context.load_session("sample-session");
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    Connection::open(sessions_dir.join("sessions.db"))
        .unwrap()
        .execute_batch(indoc! {
            r#"
            CREATE TRIGGER fail_later_delivery_metadata
            BEFORE UPDATE OF action_event_data ON watch_web_queued_prompt
            WHEN NEW.action_event_kind = 'later_until_done'
            BEGIN
                SELECT RAISE(ABORT, 'fixture delivery metadata failure');
            END;
            "#
        })
        .unwrap();
    let runtime: Arc<dyn super::super::ActionRuntime> = action_context.runtime.clone();

    let delivery_result =
        send_stop_message_with_runtime(session, sessions_dir.clone(), event_data(), runtime)
            .await
            .map_err(|error| error.to_string());
    let question = store::PermissionRequestWaiter::open(&sessions_dir)
        .unwrap()
        .poll("sample-session", "main", "question-request-main")
        .unwrap();
    let mut prompts =
        store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    let message_id = prompts[0].message_id.clone().unwrap();
    let user_marker = store::watch_web_user_marker_from(&sessions_dir, "sample-session")
        .unwrap()
        .unwrap();
    for prompt in &mut prompts {
        prompt.message_id = Some("<message-id>".to_owned());
    }
    let mut calls = action_context.runtime.calls.lock().unwrap().clone();
    for call in &mut calls {
        let content = call["content"].as_str().unwrap();
        call["content"] = json!(
            content
                .replace(&message_id, "<message-id>")
                .replace(&user_marker, "<user-marker>")
        );
    }

    assert_eq!(
        (delivery_result, question, prompts, calls),
        (
            Ok(()),
            PermissionRequestWait::Decision {
                tool_name: Some("AskUserQuestion".to_string()),
                decision: PermissionRequestDecision::Deny {
                    message: "The user asked the session to wait in Later.".to_owned(),
                    interrupt: false,
                },
                tool_input: json!({"questions": [{"question": "Which option?"}]}),
                answers: None,
            },
            vec![store::WatchWebQueuedPrompt {
                id: 1,
                message_id: Some("<message-id>".to_owned()),
                content: "Later until Fixture pull request".to_owned(),
                action_event_kind: Some(WatchWebActionEventKind::LaterUntilDone),
                action_event_data: Some(WatchWebPromptEventData::LaterUntilDone(
                    WatchWebActionEventData {
                        attempted_question_request_ids: vec!["question-request-main".to_owned()],
                        ..event_data()
                    }
                )),
                attachments: Vec::new(),
                resolved: false,
                receiver_pid: Some(4242),
                sent_at: event_data().set_at,
                hold: None,
            }],
            vec![json!({
                "kind": "message",
                "sessionId": "sample-session",
                "content": crate::commands::agent::watch_web::messages::queued_prompt::add_id_marker(
                    &crate::commands::agent::watch_web_user_marker::prefix_message(
                        "<user-marker>",
                        STOP_MESSAGE,
                    ),
                    "<message-id>",
                ),
            })],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn failed_stop_delivery_leaves_a_pending_question_unanswered(action_context: ActionContext) {
    let mut session = session("sample-session");
    action_context.save_session(&session);
    let question_input = json!({"questions": [{"question": "Which option?"}]});
    action_context.save_pending_permission_request_with_input(
        &mut session,
        "main",
        "question-request-main",
        "AskUserQuestion",
        &question_input,
    );
    let session = action_context.load_session("sample-session");
    action_context.set_message_error("fixture delivery failed");
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let runtime: Arc<dyn super::super::ActionRuntime> = action_context.runtime.clone();

    let delivery_result =
        send_stop_message_with_runtime(session, sessions_dir.clone(), event_data(), runtime)
            .await
            .map_err(|error| error.to_string());
    let question = store::PermissionRequestWaiter::open(&sessions_dir)
        .unwrap()
        .poll("sample-session", "main", "question-request-main")
        .unwrap();
    let prompts = store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();

    assert_eq!(
        (delivery_result, question, prompts),
        (
            Err("stop-message delivery failed: fixture delivery failed".to_owned()),
            PermissionRequestWait::Pending,
            Vec::new(),
        ),
    );
}

#[rstest]
#[case::stopped(SessionStatus::Stopped)]
#[case::paused(SessionStatus::Paused)]
#[case::failed(SessionStatus::Failed)]
#[tokio::test]
async fn later_until_done_records_a_divider_without_waking_an_inactive_session(
    action_context: ActionContext,
    #[case] status: SessionStatus,
) {
    let mut session = session("sample-session");
    session.status = status;
    action_context.save_session(&session);
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    let event_data = event_data();
    let runtime: Arc<dyn super::super::ActionRuntime> = action_context.runtime.clone();

    send_stop_message_with_runtime(session, sessions_dir.clone(), event_data.clone(), runtime)
        .await
        .unwrap();

    let mut prompts =
        store::watch_web_queued_prompts_from(&sessions_dir, "sample-session").unwrap();
    let mut event_data_without_delivery = event_data.clone();
    event_data_without_delivery.recorded_without_delivery = true;
    for prompt in &mut prompts {
        prompt.message_id = Some("<message-id>".to_owned());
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
                content: "Later until Fixture pull request".to_owned(),
                action_event_kind: Some(WatchWebActionEventKind::LaterUntilDone),
                action_event_data: Some(WatchWebPromptEventData::LaterUntilDone(
                    event_data_without_delivery
                )),
                attachments: Vec::new(),
                resolved: true,
                receiver_pid: None,
                sent_at: event_data.set_at,
                hold: None,
            }],
            Vec::new(),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn inactive_later_retry_does_not_duplicate_an_event_when_deny_fails(
    action_context: ActionContext,
) {
    let mut session = session("sample-session");
    action_context.save_session(&session);
    action_context.save_pending_permission_request_with_input(
        &mut session,
        "main",
        "question-request-main",
        "AskUserQuestion",
        &json!({"questions": [{"question": "Which option?"}]}),
    );
    // Keep the stored request current so the trigger exercises a failed Deny on the no-send path.
    let mut inactive_session = session;
    inactive_session.status = SessionStatus::Paused;
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    Connection::open(sessions_dir.join("sessions.db"))
        .unwrap()
        .execute_batch(indoc! {
            r#"
            CREATE TRIGGER fail_later_question_deny
            BEFORE UPDATE OF decision ON permission_request_decision
            WHEN NEW.request_id = 'question-request-main'
            BEGIN
                SELECT RAISE(ABORT, 'fixture Deny failure');
            END;
            "#
        })
        .unwrap();
    let runtime: Arc<dyn super::super::ActionRuntime> = action_context.runtime.clone();

    let first_result = send_stop_message_with_runtime(
        inactive_session.clone(),
        sessions_dir.clone(),
        event_data(),
        runtime.clone(),
    )
    .await;
    let retry_result = send_stop_message_with_runtime(
        inactive_session,
        sessions_dir.clone(),
        event_data(),
        runtime,
    )
    .await;
    let mut expected_event = event_data();
    expected_event.attempted_question_request_ids = vec!["question-request-main".to_owned()];
    expected_event.recorded_without_delivery = true;

    assert_eq!(
        (
            first_result.is_err(),
            retry_result.is_err(),
            store::watch_web_later_until_done_events_from(&sessions_dir, "sample-session").unwrap(),
        ),
        (true, true, vec![expected_event]),
    );
}
