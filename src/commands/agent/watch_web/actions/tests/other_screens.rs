//! Changes to queued messages reach the other screens: the session revision advances, and the
//! conversation they fetch again shows the result.

use std::path::Path;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::Utc;
use rstest::rstest;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::held_prompts::{
    SESSION_ID, insert_held, live_loaders, message_id, process, save_with_empty_transcript,
    session_revision, sessions_dir,
};
use super::{ActionContext, action_context, post, post_empty, session};
use crate::commands::agent::store::{self, held_prompts};
use crate::commands::agent::types::SessionStatus;
use crate::commands::agent::watch_web::messages;

fn save_in(context: &ActionContext, status: SessionStatus) {
    let mut session = session(SESSION_ID);
    session.status = status;
    // Past the grace period that follows a Claude stop.
    session.updated_at = Utc::now() - chrono::Duration::seconds(11);
    save_with_empty_transcript(context, session);
    // Sending creates a missing marker, which advances the revision by itself.
    store::ensure_watch_web_user_marker_from(&sessions_dir(context), SESSION_ID).unwrap();
}

/// The messages that a screen gets when it fetches the conversation, without their times.
async fn shown(context: &ActionContext) -> Value {
    let dir = sessions_dir(context);
    let marker_dir = dir.clone();
    let response = messages::routes_with_proposals_and_peer_out_messages(
        move |id| store::load_session_from(&dir, id),
        move |id| store::watch_web_user_marker_from(&marker_dir, id),
        live_loaders(context),
    )
    .oneshot(
        Request::builder()
            .uri(format!("/sessions/{SESSION_ID}/messages"))
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let mut messages = serde_json::from_slice::<Value>(&body).unwrap()["messages"].take();
    for message in messages.as_array_mut().unwrap() {
        message.as_object_mut().unwrap().remove("timestamp");
    }
    messages
}

fn queued(id: &str) -> Value {
    json!({
        "type": "queued_user",
        "content": [{ "type": "text", "text": "first" }],
        "queuedPromptId": id,
    })
}

fn queued_first() -> Value {
    json!([queued(&message_id(1))])
}

fn flagged(flag: &str) -> Value {
    let mut message = queued(&message_id(1));
    message[flag] = json!(true);
    json!([message])
}

fn send_request(when_idle: bool) -> Request<Body> {
    post(
        &format!("/sessions/{SESSION_ID}/messages"),
        json!({ "content": "first", "messageId": message_id(1), "whenIdle": when_idle }),
    )
}

fn action_request(action: &str) -> Request<Body> {
    post_empty(&format!(
        "/sessions/{SESSION_ID}/queued-prompts/{}/{action}",
        message_id(1)
    ))
}

fn insert_undelivered(context: &ActionContext) {
    insert_held(context, 1, "first");
    held_prompts::give_up(&sessions_dir(context), SESSION_ID).unwrap();
}

#[rstest]
#[tokio::test]
async fn discard_reaches_other_screens(action_context: ActionContext) {
    save_in(&action_context, SessionStatus::Running);
    insert_undelivered(&action_context);
    let before = session_revision(&action_context);

    let status = action_context
        .router()
        .oneshot(action_request("discard"))
        .await
        .unwrap()
        .status();

    assert_eq!(
        (
            status,
            session_revision(&action_context) > before,
            shown(&action_context).await,
        ),
        (StatusCode::OK, true, json!([])),
    );
}

#[rstest]
#[tokio::test]
async fn resend_reaches_other_screens_only_once_it_has_finished(action_context: ActionContext) {
    save_in(&action_context, SessionStatus::Running);
    insert_undelivered(&action_context);
    let before = session_revision(&action_context);
    let (started, release) = action_context.block_next_message();

    let resend = tokio::spawn(action_context.router().oneshot(action_request("resend")));
    started.await.unwrap();
    let while_resending = session_revision(&action_context);
    release.send(()).unwrap();
    let response = resend.await.unwrap().unwrap();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let new_id = serde_json::from_slice::<Value>(&body).unwrap()["queuedPromptId"]
        .as_str()
        .unwrap()
        .to_owned();

    assert_eq!(
        (
            while_resending == before,
            session_revision(&action_context) > before,
            shown(&action_context).await,
        ),
        (true, true, json!([queued(&new_id)])),
    );
}

/// The replacement is already saved, so deleting the source is the only write of this request.
#[rstest]
#[tokio::test]
async fn resend_of_an_already_replaced_message_reaches_other_screens(
    action_context: ActionContext,
) {
    save_in(&action_context, SessionStatus::Running);
    insert_undelivered(&action_context);
    let dir = sessions_dir(&action_context);
    let source_id = store::watch_web_queued_prompts_from(&dir, SESSION_ID).unwrap()[0].id;
    store::set_watch_web_queued_prompt_resend_message_id_from(
        &dir,
        SESSION_ID,
        source_id,
        &message_id(2),
    )
    .unwrap();
    store::insert_watch_web_queued_prompt_from(
        &dir,
        SESSION_ID,
        &message_id(2),
        "first",
        &[],
        None,
        Utc::now(),
    )
    .unwrap();
    let before = session_revision(&action_context);

    let status = action_context
        .router()
        .oneshot(action_request("resend"))
        .await
        .unwrap()
        .status();

    assert_eq!(
        (
            status,
            session_revision(&action_context) > before,
            shown(&action_context).await,
        ),
        (StatusCode::OK, true, json!([queued(&message_id(2))])),
    );
}

#[rstest]
#[tokio::test]
async fn send_when_idle_reaches_other_screens(action_context: ActionContext) {
    save_in(&action_context, SessionStatus::Running);
    let before = session_revision(&action_context);

    action_context
        .router()
        .oneshot(send_request(true))
        .await
        .unwrap();

    assert_eq!(
        (
            session_revision(&action_context) > before,
            shown(&action_context).await,
        ),
        (true, flagged("whenIdle")),
    );
}

#[derive(Clone, Copy)]
enum Trigger {
    SendNow,
    Idle,
}

#[rstest]
#[case::send_now(Trigger::SendNow)]
#[case::idle(Trigger::Idle)]
#[tokio::test]
async fn delivery_of_a_held_message_and_its_failure_reach_other_screens(
    #[case] trigger: Trigger,
    action_context: ActionContext,
) {
    save_in(
        &action_context,
        match trigger {
            Trigger::SendNow => SessionStatus::Running,
            Trigger::Idle => SessionStatus::Stopped,
        },
    );
    insert_held(&action_context, 1, "first");
    action_context.set_message_error("fixture delivery failure");
    let before = session_revision(&action_context);
    let (started, release) = action_context.block_next_message();

    let deliver = async {
        match trigger {
            Trigger::SendNow => {
                action_context
                    .router()
                    .oneshot(action_request("send-now"))
                    .await
                    .unwrap();
            }
            Trigger::Idle => process(&action_context).await,
        }
    };
    let observe = async {
        started.await.unwrap();
        let observed = (
            session_revision(&action_context),
            shown(&action_context).await,
        );
        release.send(()).unwrap();
        observed
    };
    let ((), (delivering, shown_delivering)) = tokio::join!(deliver, observe);

    assert_eq!(
        (
            delivering > before,
            shown_delivering,
            session_revision(&action_context) > delivering,
            shown(&action_context).await,
        ),
        (true, queued_first(), true, flagged("undelivered")),
    );
}

#[rstest]
#[tokio::test]
async fn giving_up_on_a_held_message_reaches_other_screens(action_context: ActionContext) {
    save_in(&action_context, SessionStatus::Ended);
    // Saved after the session ended, so only the worker can give up on it.
    insert_held(&action_context, 1, "first");
    let before = session_revision(&action_context);

    process(&action_context).await;

    assert_eq!(
        (
            session_revision(&action_context) > before,
            shown(&action_context).await,
        ),
        (true, flagged("undelivered")),
    );
}

#[derive(Clone, Copy)]
enum Requester {
    Waiting,
    Gone,
}

#[rstest]
#[case::cleaned_up(Requester::Waiting, json!([]))]
#[case::kept_as_undelivered(Requester::Gone, flagged("undelivered"))]
#[tokio::test]
async fn sending_and_its_failure_reach_other_screens(
    #[case] requester: Requester,
    #[case] expected: Value,
    action_context: ActionContext,
) {
    save_in(&action_context, SessionStatus::Running);
    action_context.set_message_error("fixture delivery failure");
    let before = session_revision(&action_context);
    let (started, release) = action_context.block_next_message();

    let sender = tokio::spawn(action_context.router().oneshot(send_request(false)));
    started.await.unwrap();
    let sending = session_revision(&action_context);
    let shown_sending = shown(&action_context).await;
    match requester {
        Requester::Waiting => {
            release.send(()).unwrap();
            sender.await.unwrap().unwrap();
        }
        Requester::Gone => {
            sender.abort();
            let _ = sender.await;
            release.send(()).unwrap();
        }
    }
    // The delivery holds the lock until it has finished.
    let _guard = super::super::messages::lock_session_action(
        &action_context.session_action_locks,
        SESSION_ID,
    )
    .await;

    assert_eq!(
        (
            sending > before,
            shown_sending,
            session_revision(&action_context) > sending,
            shown(&action_context).await,
        ),
        (true, queued_first(), true, expected),
    );
}

#[rstest]
#[tokio::test]
async fn first_message_of_a_new_session_reaches_other_screens(action_context: ActionContext) {
    let launch_session_id = store::watch_web_launch_session_id("fixture-launch");
    store::insert_watch_web_queued_prompt_from(
        &sessions_dir(&action_context),
        &launch_session_id,
        &launch_session_id,
        "first",
        &[store::WatchWebQueuedAttachment::File {
            name: "notes.txt".to_owned(),
            path: None,
        }],
        None,
        Utc::now(),
    )
    .unwrap();
    // The session is saved before the message is moved to it.
    save_in(&action_context, SessionStatus::Running);
    let before = session_revision(&action_context);

    store::claim_watch_web_launch_prompt_from(
        &sessions_dir(&action_context),
        "fixture-launch",
        SESSION_ID,
    )
    .unwrap();

    let mut expected = queued(&launch_session_id);
    expected["content"] = json!([
        { "type": "text", "text": "first" },
        { "type": "file", "name": "notes.txt" },
    ]);
    assert_eq!(
        (
            session_revision(&action_context) > before,
            shown(&action_context).await,
        ),
        (true, json!([expected])),
    );
}

#[rstest]
#[case::delete(|dir: &Path| store::delete_watch_web_queued_prompts_from(dir, SESSION_ID, &[99]))]
#[case::move_from_launch(
    |dir: &Path| store::claim_watch_web_launch_prompt_from(dir, "fixture-launch", SESSION_ID)
)]
#[case::claim(|dir: &Path| held_prompts::claim(dir, SESSION_ID, 1, Utc::now()).map(drop))]
#[case::finish(|dir: &Path| held_prompts::finish(dir, SESSION_ID, 1, false))]
#[case::give_up(|dir: &Path| held_prompts::give_up(dir, SESSION_ID))]
#[case::mark_undelivered(|dir: &Path| held_prompts::mark_undelivered(dir, SESSION_ID, 99))]
#[case::delete_resend_source(
    |dir: &Path| held_prompts::delete_resend_source(dir, SESSION_ID, "fixture-message")
)]
fn write_that_changes_no_row_keeps_the_revision(
    #[case] write: fn(&Path) -> anyhow::Result<()>,
    action_context: ActionContext,
) {
    save_in(&action_context, SessionStatus::Running);
    // A sent message, which none of the writes matches.
    store::insert_watch_web_queued_prompt_from(
        &sessions_dir(&action_context),
        SESSION_ID,
        &message_id(1),
        "first",
        &[],
        None,
        Utc::now(),
    )
    .unwrap();
    let before = session_revision(&action_context);

    write(&sessions_dir(&action_context)).unwrap();

    assert_eq!(session_revision(&action_context), before);
}
