//! "Send now" for messages already handed to the agent, and deliveries whose requester has gone.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::anyhow;
use axum::body::Body;
use axum::http::{Request, Response, StatusCode};
use chrono::Utc;
use rstest::rstest;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::held_prompts::{
    SESSION_ID, calls, delivery_text, held, holds, insert_held, message_id, process,
    sample_attachments, save_idle, sessions_dir,
};
use super::{ActionContext, action_context, post, post_empty, session};
use crate::commands::agent::codex_steer::DeliveryError;
use crate::commands::agent::store::{self, WatchWebPromptHold, held_prompts};
use crate::commands::agent::types::{Engine, Session, SessionStatus};
use crate::commands::agent::watch_web::actions::lost_prompts::LostPrompts;
use crate::commands::agent::watch_web::messages;

const RECEIVER_PID: u32 = 4242;

fn session_in(engine: Engine, status: SessionStatus) -> Session {
    let mut session = session(SESSION_ID);
    session.engine = engine;
    session.status = status;
    session
}

fn message_request(body: Value) -> Request<Body> {
    post(&format!("/sessions/{SESSION_ID}/messages"), body)
}

fn first_message() -> Value {
    json!({ "content": "first", "messageId": message_id(1) })
}

async fn snapshot(response: Response<Body>) -> Value {
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    json!({
        "status": status,
        "body": serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
    })
}

fn ok() -> Value {
    json!({ "status": StatusCode::OK.as_u16(), "body": { "ok": true } })
}

fn failed(status: StatusCode, error: &str) -> Value {
    json!({ "status": status.as_u16(), "body": { "error": error } })
}

/// Sends "Send now" through a router that reads the queued messages the screen would show.
async fn send_now(context: &ActionContext, receiver_is_alive: bool) -> Value {
    let prompts_dir = sessions_dir(context);
    send_now_reading(context, receiver_is_alive, move |id| {
        store::watch_web_queued_prompts_from(&prompts_dir, id)
    })
    .await
}

async fn send_now_reading(
    context: &ActionContext,
    receiver_is_alive: bool,
    queued_prompts: impl Fn(&str) -> anyhow::Result<Vec<store::WatchWebQueuedPrompt>>
    + Send
    + Sync
    + 'static,
) -> Value {
    let loaders = messages::RouteLoaders::new(
        queued_prompts,
        |_| Ok(Vec::new()),
        |_, _| Ok(()),
        |_| Ok(Vec::new()),
    )
    .with_process_liveness_loaders(|_| Some(RECEIVER_PID), move |_| receiver_is_alive);
    let response = context
        .router_with_loaders_and_proposal_answer_locks(loaders)
        .0
        .oneshot(post_empty(&format!(
            "/sessions/{SESSION_ID}/queued-prompts/{}/send-now",
            message_id(1)
        )))
        .await
        .unwrap();
    snapshot(response).await
}

/// Leaves a message Queued in a running session, and forgets the calls that sent it.
async fn queue_message(context: &ActionContext, session: &Session) {
    context.save_session(session);
    context
        .router()
        .oneshot(message_request(first_message()))
        .await
        .unwrap();
    context.runtime.calls.lock().unwrap().clear();
}

/// A row that no sender of this process waits for.
fn insert_queued(
    context: &ActionContext,
    number: u8,
    content: &str,
    event_kind: Option<store::WatchWebActionEventKind>,
) {
    store::insert_watch_web_queued_prompt_from(
        &sessions_dir(context),
        SESSION_ID,
        &message_id(number),
        content,
        &[],
        event_kind,
        Utc::now(),
    )
    .unwrap();
}

#[rstest]
#[case::running(SessionStatus::Running, ok(), &["pane-command", "guarded-keys", "keys"])]
#[case::waiting_for_an_answer(
    SessionStatus::WaitingInput,
    failed(StatusCode::CONFLICT, "session is waiting for an answer"),
    &[]
)]
#[case::not_running(SessionStatus::Stopped, ok(), &[])]
#[case::ended(SessionStatus::Ended, failed(StatusCode::CONFLICT, "session has ended"), &[])]
#[tokio::test]
async fn send_now_on_a_queued_claude_message_depends_on_the_session(
    #[case] status: SessionStatus,
    #[case] response: Value,
    #[case] expected_calls: &[&str],
    action_context: ActionContext,
) {
    queue_message(
        &action_context,
        &session_in(Engine::Claude, SessionStatus::Running),
    )
    .await;
    action_context.save_session(&session_in(Engine::Claude, status));

    let sent = send_now(&action_context, true).await;

    assert_eq!(
        (sent, calls(&action_context)),
        (
            response,
            expected_calls
                .iter()
                .map(|call| (*call).to_owned())
                .collect::<Vec<_>>(),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn send_now_stops_nothing_for_a_message_already_read(action_context: ActionContext) {
    let transcript = action_context.temp_dir.path().join("transcript.jsonl");
    let mut session = session_in(Engine::Claude, SessionStatus::Running);
    session.transcript_path = Some(transcript.clone());
    action_context.save_session(&session);
    action_context
        .router()
        .oneshot(message_request(first_message()))
        .await
        .unwrap();
    let delivered = action_context.runtime.calls.lock().unwrap()[0]["content"].clone();
    std::fs::write(
        &transcript,
        json!({
            "type": "user",
            "origin": { "kind": "peer", "from": "unknown" },
            "timestamp": "2026-01-02T03:04:06Z",
            "message": { "content": delivered },
        })
        .to_string(),
    )
    .unwrap();
    action_context.runtime.calls.lock().unwrap().clear();

    let sent = send_now(&action_context, true).await;

    assert_eq!((sent, calls(&action_context)), (ok(), Vec::new()));
}

#[rstest]
#[tokio::test]
async fn send_now_refuses_a_message_shown_as_not_delivered(action_context: ActionContext) {
    queue_message(
        &action_context,
        &session_in(Engine::Claude, SessionStatus::Running),
    )
    .await;

    let sent = send_now(&action_context, false).await;

    assert_eq!(
        (sent, calls(&action_context)),
        (
            failed(StatusCode::CONFLICT, "queued prompt is not held"),
            Vec::new()
        ),
    );
}

#[rstest]
#[case::action_event(
    Engine::Claude,
    Some(store::WatchWebActionEventKind::VibeModeOn),
    "queued prompt is not held"
)]
#[case::codex_sender_lost_to_a_restart(
    Engine::Codex,
    None,
    "cannot send now because watch-web restarted; the agent will still read the message"
)]
#[tokio::test]
async fn send_now_stops_nothing_when_it_cannot_send(
    #[case] engine: Engine,
    #[case] event_kind: Option<store::WatchWebActionEventKind>,
    #[case] error: &str,
    action_context: ActionContext,
) {
    action_context.save_session(&session_in(engine, SessionStatus::Running));
    insert_queued(&action_context, 1, "first", event_kind);

    let sent = send_now(&action_context, true).await;

    assert_eq!(
        (sent, calls(&action_context)),
        (failed(StatusCode::CONFLICT, error), Vec::new()),
    );
}

#[rstest]
#[tokio::test]
async fn send_now_succeeds_when_the_message_is_read_while_it_is_checked(
    action_context: ActionContext,
) {
    action_context.save_session(&session_in(Engine::Codex, SessionStatus::Running));
    insert_queued(&action_context, 1, "first", None);
    let prompts_dir = sessions_dir(&action_context);
    let reads = AtomicUsize::new(0);

    // Listed by the first reading of the conversation only.
    let sent = send_now_reading(&action_context, true, move |id| {
        if reads.fetch_add(1, Ordering::SeqCst) == 0 {
            store::watch_web_queued_prompts_from(&prompts_dir, id)
        } else {
            Ok(Vec::new())
        }
    })
    .await;

    assert_eq!((sent, calls(&action_context)), (ok(), Vec::new()));
}

/// What watch-web does on startup when no turn is running.
fn settle_lost(context: &ActionContext) {
    LostPrompts::find(&sessions_dir(context))
        .unwrap()
        .check(context.runtime.as_ref());
}

enum OtherRow {
    Queued,
    Held,
    TodoAnswer,
    NotDelivered,
    SettledAfterRestart,
}

#[rstest]
#[case::left_by_a_restart(
    OtherRow::Queued,
    failed(
        StatusCode::CONFLICT,
        "cannot send now because watch-web restarted; the agent will still read the message",
    ),
    vec![first_delivery()]
)]
#[case::held(OtherRow::Held, ok(), interrupted_calls())]
#[case::todo_answer(OtherRow::TodoAnswer, ok(), interrupted_calls())]
#[case::not_delivered(OtherRow::NotDelivered, ok(), interrupted_calls())]
#[case::settled_after_a_restart(OtherRow::SettledAfterRestart, ok(), interrupted_calls())]
#[tokio::test]
async fn codex_send_now_needs_a_sender_for_every_message_it_drops(
    #[case] other: OtherRow,
    #[case] response: Value,
    #[case] expected_calls: Vec<String>,
    action_context: ActionContext,
) {
    let transcript = action_context.temp_dir.path().join("transcript.jsonl");
    std::fs::write(&transcript, "").unwrap();
    let mut session = session_in(Engine::Codex, SessionStatus::Running);
    session.transcript_path = Some(transcript);
    action_context.save_session(&session);
    match other {
        OtherRow::Queued => insert_queued(&action_context, 2, "second", None),
        OtherRow::Held => insert_held(&action_context, 2, "second"),
        OtherRow::TodoAnswer => insert_queued(
            &action_context,
            2,
            "second",
            Some(store::WatchWebActionEventKind::TodoCompleted),
        ),
        OtherRow::NotDelivered => {
            insert_held(&action_context, 2, "second");
            let dir = sessions_dir(&action_context);
            let id = store::watch_web_queued_prompts_from(&dir, SESSION_ID).unwrap()[0].id;
            held_prompts::claim(&dir, SESSION_ID, id, Utc::now()).unwrap();
            held_prompts::finish(&dir, SESSION_ID, id, false).unwrap();
        }
        OtherRow::SettledAfterRestart => {
            insert_queued(&action_context, 2, "second", None);
            settle_lost(&action_context);
        }
    }
    let (started, release) = action_context.block_next_message();
    let sender = tokio::spawn(
        action_context
            .router()
            .oneshot(message_request(first_message())),
    );
    started.await.unwrap();

    let pressed = send_now(&action_context, true).await;
    let observed = (pressed, calls(&action_context));
    release.send(()).unwrap();
    sender.await.unwrap().unwrap();

    assert_eq!(observed, (response, expected_calls));
}

enum TakenBy {
    Delivery,
    DeliveryStillRunning,
    Cancel,
    FailedDelivery,
}

#[rstest]
#[case::delivered(TakenBy::Delivery, ok())]
#[case::being_delivered(TakenBy::DeliveryStillRunning, ok())]
#[case::cancelled(
    TakenBy::Cancel,
    failed(StatusCode::CONFLICT, "queued prompt is not held")
)]
#[case::not_delivered(
    TakenBy::FailedDelivery,
    failed(StatusCode::CONFLICT, "queued prompt is not held")
)]
#[tokio::test(start_paused = true)]
async fn send_now_stops_nothing_when_a_held_message_is_taken_while_it_waits(
    #[case] taken_by: TakenBy,
    #[case] response: Value,
    action_context: ActionContext,
) {
    action_context.save_session(&session_in(Engine::Claude, SessionStatus::Running));
    insert_held(&action_context, 1, "first");
    let dir = sessions_dir(&action_context);
    let id = store::watch_web_queued_prompts_from(&dir, SESSION_ID).unwrap()[0].id;
    let guard = super::super::messages::lock_session_action(
        &action_context.session_action_locks,
        SESSION_ID,
    )
    .await;
    let pressed = send_now(&action_context, true);
    tokio::pin!(pressed);
    // Lets the request read the message as held and then wait for the lock. The paused clock
    // does not advance while its blocking reads run.
    let waited = tokio::time::timeout(Duration::from_millis(200), &mut pressed)
        .await
        .is_err();

    match taken_by {
        TakenBy::Cancel => {
            held_prompts::cancel(&dir, SESSION_ID, id).unwrap();
        }
        TakenBy::Delivery | TakenBy::DeliveryStillRunning | TakenBy::FailedDelivery => {
            held_prompts::claim(&dir, SESSION_ID, id, Utc::now()).unwrap();
        }
    }
    match taken_by {
        TakenBy::Delivery => held_prompts::finish(&dir, SESSION_ID, id, true).unwrap(),
        TakenBy::FailedDelivery => held_prompts::finish(&dir, SESSION_ID, id, false).unwrap(),
        TakenBy::DeliveryStillRunning | TakenBy::Cancel => {}
    }
    drop(guard);
    let pressed = pressed.await;

    assert_eq!(
        (waited, pressed, calls(&action_context)),
        (true, response, Vec::new()),
    );
}

enum Press {
    SendNow,
    SendNowWithFailingInterrupt,
    Nothing,
}

#[derive(Debug, PartialEq)]
struct CodexOutcome {
    pressed: Value,
    sent: Value,
    calls: Vec<String>,
    holds: Vec<(String, Option<WatchWebPromptHold>)>,
}

fn first_delivery() -> String {
    delivery_text(Engine::Codex, 1, "first")
}

fn interrupted_calls() -> Vec<String> {
    vec![first_delivery(), "codex-interrupt".to_owned()]
}

fn not_delivered() -> DeliveryError {
    DeliveryError::NotDelivered(anyhow!("fixture drop"))
}

const NOT_DELIVERED: &str = "Codex app-server did not deliver the message: fixture drop";

#[rstest]
#[case::dropped_by_send_now(
    Press::SendNow,
    not_delivered(),
    CodexOutcome {
        pressed: ok(),
        sent: json!({
            "status": StatusCode::OK.as_u16(),
            "body": { "ok": true, "queuedPromptId": message_id(1) },
        }),
        calls: vec![first_delivery(), "codex-interrupt".to_owned(), first_delivery()],
        holds: vec![held("first", None)],
    }
)]
#[case::unconfirmed(
    Press::SendNow,
    DeliveryError::Unconfirmed(anyhow!("fixture timeout")),
    CodexOutcome {
        pressed: ok(),
        sent: failed(
            StatusCode::BAD_GATEWAY,
            "Codex app-server delivery is unconfirmed: fixture timeout",
        ),
        calls: interrupted_calls(),
        holds: Vec::new(),
    }
)]
#[case::interrupt_failed(
    Press::SendNowWithFailingInterrupt,
    not_delivered(),
    CodexOutcome {
        pressed: failed(StatusCode::BAD_GATEWAY, "fixture interrupt failure"),
        sent: failed(StatusCode::BAD_GATEWAY, NOT_DELIVERED),
        calls: interrupted_calls(),
        holds: Vec::new(),
    }
)]
#[case::without_send_now(
    Press::Nothing,
    not_delivered(),
    CodexOutcome {
        pressed: Value::Null,
        sent: failed(StatusCode::BAD_GATEWAY, NOT_DELIVERED),
        calls: vec![first_delivery()],
        holds: Vec::new(),
    }
)]
#[tokio::test]
async fn codex_message_is_sent_again_only_when_send_now_dropped_it(
    #[case] press: Press,
    #[case] failure: DeliveryError,
    #[case] expected: CodexOutcome,
    action_context: ActionContext,
) {
    action_context.save_session(&session_in(Engine::Codex, SessionStatus::Running));
    if matches!(press, Press::SendNowWithFailingInterrupt) {
        *action_context.runtime.codex_interrupt_error.lock().unwrap() =
            Some("fixture interrupt failure".to_owned());
    }
    action_context
        .runtime
        .codex_failures
        .lock()
        .unwrap()
        .push_back(failure);
    let (started, release) = action_context.block_next_message();
    // The sender holds the session action lock until the gate is released.
    let sender = tokio::spawn(
        action_context
            .router()
            .oneshot(message_request(first_message())),
    );
    started.await.unwrap();

    let pressed = match press {
        Press::Nothing => Value::Null,
        Press::SendNow | Press::SendNowWithFailingInterrupt => {
            send_now(&action_context, true).await
        }
    };
    release.send(()).unwrap();
    let sent = snapshot(sender.await.unwrap().unwrap()).await;

    assert_eq!(
        CodexOutcome {
            pressed,
            sent,
            calls: calls(&action_context),
            holds: holds(&action_context),
        },
        expected,
    );
}

#[rstest]
#[tokio::test]
async fn send_now_resends_a_codex_held_message_being_delivered(action_context: ActionContext) {
    save_idle(&action_context, Engine::Codex);
    insert_held(&action_context, 1, "first");
    action_context
        .runtime
        .codex_failures
        .lock()
        .unwrap()
        .push_back(not_delivered());
    let (started, release) = action_context.block_next_message();
    let press = async {
        started.await.unwrap();
        action_context.save_session(&session_in(Engine::Codex, SessionStatus::Running));
        let pressed = send_now(&action_context, true).await;
        release.send(()).unwrap();
        pressed
    };

    let ((), pressed) = tokio::join!(process(&action_context), press);

    assert_eq!(
        (pressed, calls(&action_context), holds(&action_context)),
        (
            ok(),
            vec![
                first_delivery(),
                "codex-interrupt".to_owned(),
                first_delivery()
            ],
            vec![held("first", None)],
        ),
    );
}

fn attachments_exist(context: &ActionContext) -> Vec<bool> {
    store::watch_web_queued_prompts_from(&sessions_dir(context), SESSION_ID)
        .unwrap()
        .into_iter()
        .flat_map(|prompt| prompt.attachments)
        .map(|attachment| match attachment {
            store::WatchWebQueuedAttachment::File { path, .. }
            | store::WatchWebQueuedAttachment::Image { path, .. } => {
                path.is_some_and(|path| std::path::Path::new(&path).exists())
            }
        })
        .collect()
}

#[rstest]
#[case::claude(Engine::Claude, false, Some(WatchWebPromptHold::Undelivered))]
#[case::codex(Engine::Codex, false, Some(WatchWebPromptHold::Undelivered))]
#[case::received_despite_the_error(Engine::Claude, true, None)]
#[tokio::test]
async fn delivery_that_fails_after_the_request_is_dropped_keeps_the_message(
    #[case] engine: Engine,
    #[case] in_transcript: bool,
    #[case] expected: Option<WatchWebPromptHold>,
    action_context: ActionContext,
) {
    let transcript = action_context.temp_dir.path().join("transcript.jsonl");
    let line = if in_transcript {
        format!(
            r#"{{"content":"<!-- armyknife-queued-prompt-id:{} -->"}}"#,
            message_id(1)
        )
    } else {
        "{}".to_owned()
    };
    std::fs::write(&transcript, line).unwrap();
    let mut session = session_in(engine, SessionStatus::Running);
    session.transcript_path = Some(transcript);
    action_context.save_session(&session);
    action_context.set_message_error("fixture delivery failure");
    let (started, release) = action_context.block_next_message();
    let mut body = first_message();
    body["attachments"] = sample_attachments();
    let sender = tokio::spawn(action_context.router().oneshot(message_request(body)));
    started.await.unwrap();

    sender.abort();
    let cancelled = sender.await.is_err_and(|error| error.is_cancelled());
    release.send(()).unwrap();
    // The delivery holds the lock until it has finished.
    let _guard = super::super::messages::lock_session_action(
        &action_context.session_action_locks,
        SESSION_ID,
    )
    .await;

    assert_eq!(
        (
            cancelled,
            holds(&action_context),
            attachments_exist(&action_context)
        ),
        (true, vec![held("first", expected)], vec![true, true]),
    );
}
