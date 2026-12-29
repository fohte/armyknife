use std::path::PathBuf;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{TimeZone, Utc};
use indoc::formatdoc;
use rstest::rstest;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::{ActionContext, action_context, post, post_empty, response_snapshot, session};
use crate::commands::agent::store::{self, WatchWebPromptHold, held_prompts};
use crate::commands::agent::types::{Engine, Session, SessionStatus};
use crate::commands::agent::watch_web::{attachments, messages};
use crate::commands::agent::watch_web_user_marker;

pub(super) const SESSION_ID: &str = "fixture-session";

pub(super) fn message_id(number: u8) -> String {
    format!("00000000-0000-4000-8000-00000000000{number}")
}

pub(super) fn sessions_dir(context: &ActionContext) -> PathBuf {
    context.temp_dir.path().join("sessions")
}

fn idle_session(engine: Engine) -> Session {
    let mut session = session(SESSION_ID);
    session.engine = engine;
    session.status = SessionStatus::Stopped;
    // Past the grace period that follows a Claude stop.
    session.updated_at = Utc::now() - chrono::Duration::seconds(11);
    session
}

pub(super) fn save_idle(context: &ActionContext, engine: Engine) {
    *context.runtime.codex_idle.lock().unwrap() = true;
    context.save_session(&idle_session(engine));
}

fn save_running(context: &ActionContext) {
    let mut session = session(SESSION_ID);
    session.status = SessionStatus::Running;
    context.save_session(&session);
}

pub(super) fn insert_held(context: &ActionContext, number: u8, content: &str) {
    held_prompts::insert(
        &sessions_dir(context),
        SESSION_ID,
        &message_id(number),
        content,
        &[],
        Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap(),
    )
    .unwrap();
}

async fn process_with(
    context: &ActionContext,
    resume_pending: &super::super::resume::PendingSessionResumes,
    session_action_locks: super::super::SessionActionLocks,
) -> anyhow::Result<bool> {
    super::super::restart_when_idle::process_pending(
        sessions_dir(context),
        store::WatchWebReadStore::open(&sessions_dir(context)),
        context.runtime.clone(),
        resume_pending.clone(),
        session_action_locks,
        super::super::restart_when_idle::RestartWhenIdleRetryScheduler::default(),
        None,
        SESSION_ID.to_string(),
    )
    .await
}

pub(super) async fn process(context: &ActionContext) {
    let resume_pending =
        super::super::resume::PendingSessionResumes::new(context.resume_updates.clone());
    process_with(
        context,
        &resume_pending,
        context.session_action_locks.clone(),
    )
    .await
    .unwrap();
}

/// The sent texts with the random user marker replaced, and the kinds of the other runtime calls.
pub(super) fn calls(context: &ActionContext) -> Vec<String> {
    context
        .runtime
        .calls
        .lock()
        .unwrap()
        .iter()
        .map(|call| match call["content"].as_str() {
            Some(content) => match content.lines().next() {
                Some(marker) if marker.starts_with("⟦armyknife-user:") => {
                    content.replacen(marker, "<user-marker>", 1)
                }
                _ => content.to_owned(),
            },
            None => call["kind"].as_str().unwrap_or_default().to_owned(),
        })
        .collect()
}

/// The whole text that delivers a held message.
pub(super) fn delivery_text(engine: Engine, number: u8, body: &str) -> String {
    let text = formatdoc! {"
        {body}
        <!-- armyknife-queued-prompt-id:{id} -->",
        body = body,
        id = message_id(number),
    };
    match engine {
        Engine::Claude => watch_web_user_marker::prefix_message("<user-marker>", &text),
        Engine::Codex => text,
    }
}

/// The messages of the conversation route, read from the store that the delivery wrote.
async fn conversation(context: &ActionContext) -> Value {
    conversation_response(context, "").await["messages"].clone()
}

async fn conversation_response(context: &ActionContext, query: &str) -> Value {
    let dir = sessions_dir(context);
    let (marker_dir, prompts_dir, resolved_dir) = (dir.clone(), dir.clone(), dir.clone());
    let router = messages::routes_with_proposals_and_peer_out_messages(
        move |id| store::load_session_from(&dir, id),
        move |id| store::watch_web_user_marker_from(&marker_dir, id),
        messages::RouteLoaders::new(
            move |id| store::WatchWebReadStore::open(&prompts_dir).watch_web_queued_prompts(id),
            |_| Ok(Vec::new()),
            move |id, ids| {
                store::mark_watch_web_queued_prompts_resolved_from(&resolved_dir, id, ids)
            },
            |_| Ok(Vec::new()),
        ),
    );
    let response = router
        .oneshot(
            Request::builder()
                .uri(format!("/sessions/{SESSION_ID}/messages{query}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&body).unwrap()
}

/// What the event feed compares to tell which conversations to refetch.
pub(super) fn session_revision(context: &ActionContext) -> i64 {
    store::WatchWebReadStore::open(&sessions_dir(context))
        .session_revisions_by_session()
        .unwrap()[SESSION_ID]
}

pub(super) fn holds(context: &ActionContext) -> Vec<(String, Option<WatchWebPromptHold>)> {
    store::watch_web_queued_prompts_from(&sessions_dir(context), SESSION_ID)
        .unwrap()
        .into_iter()
        .map(|prompt| (prompt.content, prompt.hold))
        .collect()
}

pub(super) fn held(
    content: &str,
    hold: Option<WatchWebPromptHold>,
) -> (String, Option<WatchWebPromptHold>) {
    (content.to_owned(), hold)
}

pub(super) fn sample_attachments() -> Value {
    json!([
        { "name": "notes.txt", "size": 5, "data": "aGVsbG8=" },
        { "name": "diagram.png", "mimeType": "image/png", "size": 8, "data": "iVBORw0KGgo=" },
    ])
}

async fn post_action(context: &ActionContext, number: u8, action: &str) -> Value {
    post_action_to(context.router(), number, action).await
}

async fn post_action_to(router: axum::Router, number: u8, action: &str) -> Value {
    let response = router
        .oneshot(post_empty(&format!(
            "/sessions/{SESSION_ID}/queued-prompts/{}/{action}",
            message_id(number)
        )))
        .await
        .unwrap();
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    json!({
        "status": status,
        "body": serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
    })
}

fn until_done_state(context: &ActionContext) -> (bool, Option<String>) {
    let task_id = store::watch_web_session_state_from(&sessions_dir(context), SESSION_ID)
        .unwrap()
        .and_then(|state| state.until_done_task_id);
    (
        context.load_session(SESSION_ID).last_prompted_at.is_some(),
        task_id,
    )
}

/// Holds a message for a running session that has an until-done wait.
async fn hold_while_waiting_until_done(context: &ActionContext) -> Value {
    let mut running = session(SESSION_ID);
    running.status = SessionStatus::Running;
    context.save_session(&running);
    store::set_watch_web_later_after_until_done_in(
        &sessions_dir(context),
        SESSION_ID,
        "sample-task-id",
        &["sample-target".to_owned()],
        running.updated_at,
        running.updated_at,
    )
    .unwrap();

    let response = context
        .router()
        .oneshot(post(
            "/sessions/fixture-session/messages",
            json!({ "content": "first", "messageId": message_id(1), "whenIdle": true }),
        ))
        .await
        .unwrap();
    response_snapshot(response, context).await
}

#[rstest]
#[tokio::test]
async fn holding_a_message_neither_sends_it_nor_ends_the_until_done_wait(
    action_context: ActionContext,
) {
    let response = hold_while_waiting_until_done(&action_context).await;

    assert_eq!(
        (
            response,
            until_done_state(&action_context),
            holds(&action_context),
        ),
        (
            json!({
                "status": StatusCode::OK.as_u16(),
                "body": { "ok": true, "queuedPromptId": "<message-id>" },
                "calls": [],
            }),
            (false, Some("sample-task-id".to_owned())),
            vec![held("first", Some(WatchWebPromptHold::Held))],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn send_now_delivers_a_held_message_while_the_session_is_busy(action_context: ActionContext) {
    hold_while_waiting_until_done(&action_context).await;

    let sent = post_action(&action_context, 1, "send-now").await;

    assert_eq!(
        (
            sent,
            until_done_state(&action_context),
            holds(&action_context),
            calls(&action_context),
        ),
        (
            json!({ "status": StatusCode::OK.as_u16(), "body": { "ok": true } }),
            (true, None),
            vec![held("first", None)],
            vec![delivery_text(Engine::Claude, 1, "first")],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn delivered_message_cannot_be_cancelled(action_context: ActionContext) {
    hold_while_waiting_until_done(&action_context).await;
    post_action(&action_context, 1, "send-now").await;

    let status = post_action(&action_context, 1, "cancel").await["status"].clone();

    assert_eq!(
        (status, calls(&action_context)),
        (
            json!(StatusCode::CONFLICT.as_u16()),
            vec![delivery_text(Engine::Claude, 1, "first")]
        ),
    );
}

#[rstest]
#[tokio::test]
async fn held_message_is_delivered_with_its_attachments(action_context: ActionContext) {
    save_running(&action_context);
    action_context
        .router()
        .oneshot(post(
            "/sessions/fixture-session/messages",
            json!({
                "content": "first",
                "messageId": message_id(1),
                "whenIdle": true,
                "attachments": sample_attachments(),
            }),
        ))
        .await
        .unwrap();
    let paths = store::watch_web_queued_prompts_from(&sessions_dir(&action_context), SESSION_ID)
        .unwrap()
        .into_iter()
        .flat_map(|prompt| prompt.attachments)
        .filter_map(|attachment| match attachment {
            store::WatchWebQueuedAttachment::File { path, .. }
            | store::WatchWebQueuedAttachment::Image { path, .. } => path.map(PathBuf::from),
        })
        .collect::<Vec<_>>();

    save_idle(&action_context, Engine::Claude);
    process(&action_context).await;

    assert_eq!(
        (paths.len(), calls(&action_context)),
        (
            2,
            vec![delivery_text(
                Engine::Claude,
                1,
                &attachments::append_paths_to_message("first".to_owned(), &paths)
            )],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn holding_for_an_idle_session_delivers_without_another_event(action_context: ActionContext) {
    save_idle(&action_context, Engine::Claude);
    let (sent, sent_receiver) = tokio::sync::oneshot::channel();
    action_context.set_after_message(move || {
        let _ = sent.send(());
    });

    action_context
        .router()
        .oneshot(post(
            "/sessions/fixture-session/messages",
            json!({ "content": "first", "messageId": message_id(1), "whenIdle": true }),
        ))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), sent_receiver)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(
        calls(&action_context),
        vec![delivery_text(Engine::Claude, 1, "first")]
    );
}

#[derive(Debug, Clone, Copy)]
enum Busy {
    Running,
    Permission,
    CodexThread,
    SweepSignaled,
}

#[rstest]
#[case::claude_running(Engine::Claude, Busy::Running)]
#[case::claude_permission(Engine::Claude, Busy::Permission)]
#[case::codex_running(Engine::Codex, Busy::Running)]
#[case::codex_permission(Engine::Codex, Busy::Permission)]
#[case::codex_active_thread(Engine::Codex, Busy::CodexThread)]
#[case::claude_sweep_signaled(Engine::Claude, Busy::SweepSignaled)]
#[case::codex_sweep_signaled(Engine::Codex, Busy::SweepSignaled)]
#[tokio::test]
async fn held_message_waits_until_the_session_is_idle(
    #[case] engine: Engine,
    #[case] busy: Busy,
    action_context: ActionContext,
) {
    save_idle(&action_context, engine);
    let mut session = idle_session(engine);
    match busy {
        Busy::Running => session.status = SessionStatus::Running,
        Busy::Permission => {
            session.status = SessionStatus::WaitingInput;
            session
                .pending_permission_agent_ids
                .insert("fixture-agent".to_owned());
        }
        Busy::CodexThread => *action_context.runtime.codex_idle.lock().unwrap() = false,
        Busy::SweepSignaled => session.sweep_signaled = true,
    }
    action_context.save_session(&session);
    insert_held(&action_context, 1, "first");

    process(&action_context).await;
    let while_busy = calls(&action_context);
    save_idle(&action_context, engine);
    process(&action_context).await;

    assert_eq!(
        (while_busy, calls(&action_context)),
        (Vec::new(), vec![delivery_text(engine, 1, "first")]),
    );
}

#[derive(Debug, Clone, Copy)]
enum LeftOver {
    BackgroundTask,
    Subagent,
}

fn leave_over(session: &mut Session, left_over: LeftOver) {
    let ids = match left_over {
        LeftOver::BackgroundTask => &mut session.pending_bg_task_ids,
        LeftOver::Subagent => &mut session.pending_agent_task_ids,
    };
    ids.insert("fixture-task".to_owned());
}

#[rstest]
#[case::claude_background_task(Engine::Claude, LeftOver::BackgroundTask)]
#[case::claude_subagent(Engine::Claude, LeftOver::Subagent)]
#[case::codex_background_task(Engine::Codex, LeftOver::BackgroundTask)]
#[case::codex_subagent(Engine::Codex, LeftOver::Subagent)]
#[tokio::test]
async fn held_message_does_not_wait_for_work_left_after_the_turn(
    #[case] engine: Engine,
    #[case] left_over: LeftOver,
    action_context: ActionContext,
) {
    save_idle(&action_context, engine);
    let mut session = idle_session(engine);
    leave_over(&mut session, left_over);
    action_context.save_session(&session);
    insert_held(&action_context, 1, "first");

    process(&action_context).await;

    assert_eq!(
        calls(&action_context),
        vec![delivery_text(engine, 1, "first")]
    );
}

#[rstest]
#[case::within_the_grace(1, false)]
#[case::past_the_grace(11, true)]
#[tokio::test]
async fn subagent_hooks_do_not_extend_the_wait_after_the_turn(
    #[case] seconds_since_turn: i64,
    #[case] delivered: bool,
    action_context: ActionContext,
) {
    save_idle(&action_context, Engine::Claude);
    let mut session = idle_session(Engine::Claude);
    leave_over(&mut session, LeftOver::Subagent);
    session.updated_at = Utc::now();
    action_context.save_session(&session);
    let session_lock =
        store::lock_session_for_update(&sessions_dir(&action_context), SESSION_ID).unwrap();
    session_lock
        .record_agent_response_at(Utc::now() - chrono::Duration::seconds(seconds_since_turn))
        .unwrap();
    session_lock.save(&session).unwrap();
    insert_held(&action_context, 1, "first");

    process(&action_context).await;

    let expected = delivered.then(|| delivery_text(Engine::Claude, 1, "first"));
    assert_eq!(calls(&action_context), Vec::from_iter(expected));
}

#[rstest]
#[tokio::test]
async fn held_message_goes_out_while_a_background_task_holds_back_a_restart(
    action_context: ActionContext,
) {
    save_idle(&action_context, Engine::Claude);
    let mut session = idle_session(Engine::Claude);
    leave_over(&mut session, LeftOver::BackgroundTask);
    action_context.save_session(&session);
    insert_held(&action_context, 1, "first");
    store::set_watch_web_restart_when_idle(&sessions_dir(&action_context), SESSION_ID, true)
        .unwrap();

    process(&action_context).await;

    assert_eq!(
        (
            calls(&action_context),
            store::watch_web_restart_when_idle_from(&sessions_dir(&action_context), SESSION_ID)
                .unwrap(),
        ),
        (vec![delivery_text(Engine::Claude, 1, "first")], true),
    );
}

#[rstest]
#[case::claude_stopped(Engine::Claude, SessionStatus::Stopped, Some(4242))]
#[case::claude_paused(Engine::Claude, SessionStatus::Paused, Some(4242))]
#[case::codex_stopped(Engine::Codex, SessionStatus::Stopped, None)]
#[case::codex_paused(Engine::Codex, SessionStatus::Paused, None)]
#[tokio::test]
async fn delivered_held_message_is_stored_like_a_sent_one(
    #[case] engine: Engine,
    #[case] status: SessionStatus,
    #[case] receiver_pid: Option<u32>,
    action_context: ActionContext,
) {
    save_idle(&action_context, engine);
    let mut session = idle_session(engine);
    session.status = status;
    action_context.save_session(&session);
    insert_held(&action_context, 1, "first");
    let before = Utc::now();

    process(&action_context).await;
    let mut prompts =
        store::watch_web_queued_prompts_from(&sessions_dir(&action_context), SESSION_ID).unwrap();
    let delivered_at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    let sent_after_delivery = prompts.iter().all(|prompt| prompt.sent_at >= before);
    for prompt in &mut prompts {
        prompt.sent_at = delivered_at;
    }

    assert_eq!(
        (sent_after_delivery, prompts),
        (
            true,
            vec![store::WatchWebQueuedPrompt {
                id: 1,
                message_id: Some(message_id(1)),
                content: "first".to_owned(),
                action_event_kind: None,
                action_event_data: None,
                attachments: Vec::new(),
                resolved: false,
                receiver_pid,
                sent_at: delivered_at,
                hold: None,
            }],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn delivered_held_message_appears_once_in_the_conversation(action_context: ActionContext) {
    let transcript = action_context.temp_dir.path().join("transcript.jsonl");
    save_idle(&action_context, Engine::Claude);
    let mut session = idle_session(Engine::Claude);
    session.transcript_path = Some(transcript.clone());
    action_context.save_session(&session);
    insert_held(&action_context, 1, "first");
    process(&action_context).await;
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

    assert_eq!(
        conversation(&action_context).await,
        json!([{
            "type": "user",
            "text": "first",
            "queuedPromptId": message_id(1),
            "timestamp": "2026-01-02T03:04:06+00:00",
        }]),
    );
}

#[rstest]
#[tokio::test]
async fn delivers_one_held_message_per_idle_in_order(action_context: ActionContext) {
    save_idle(&action_context, Engine::Claude);
    insert_held(&action_context, 1, "first");
    insert_held(&action_context, 2, "second");
    insert_held(&action_context, 3, "third");
    let mut delivered = Vec::new();

    for _ in 0..3 {
        process(&action_context).await;
        // No turn has started yet, so nothing more may go out.
        process(&action_context).await;
        delivered.push(calls(&action_context));
        save_running(&action_context);
        save_idle(&action_context, Engine::Claude);
    }

    let expected = [(1, "first"), (2, "second"), (3, "third")]
        .map(|(number, body)| delivery_text(Engine::Claude, number, body));
    assert_eq!(
        delivered,
        vec![
            expected[..1].to_vec(),
            expected[..2].to_vec(),
            expected.to_vec(),
        ],
    );
}

#[rstest]
#[tokio::test]
async fn pending_restart_goes_before_a_held_message(action_context: ActionContext) {
    save_idle(&action_context, Engine::Claude);
    insert_held(&action_context, 1, "first");
    store::set_watch_web_restart_when_idle(&sessions_dir(&action_context), SESSION_ID, true)
        .unwrap();
    let resume_pending =
        super::super::resume::PendingSessionResumes::new(action_context.resume_updates.clone());
    let locks = action_context.session_action_locks.clone();

    process_with(&action_context, &resume_pending, locks.clone())
        .await
        .unwrap();
    process_with(&action_context, &resume_pending, locks.clone())
        .await
        .unwrap();
    let before_resumed = calls(&action_context);
    action_context.record_session_start(&idle_session(Engine::Claude));
    process_with(&action_context, &resume_pending, locks)
        .await
        .unwrap();

    assert_eq!(
        (before_resumed, calls(&action_context)),
        (
            vec!["restart".to_owned()],
            vec![
                "restart".to_owned(),
                delivery_text(Engine::Claude, 1, "first")
            ],
        ),
    );
}

/// Saves the Claude session as a turn that ended with an API error.
fn save_failed(context: &ActionContext) {
    let mut session = idle_session(Engine::Claude);
    session.status = SessionStatus::Failed;
    context.save_session(&session);
}

#[rstest]
#[case::held_before_the_failure(true)]
#[case::held_after_the_failure(false)]
#[tokio::test]
async fn failed_turn_restarts_but_keeps_messages_until_the_next_turn_ends(
    #[case] held_before: bool,
    action_context: ActionContext,
) {
    save_running(&action_context);
    if held_before {
        insert_held(&action_context, 1, "first");
    }
    save_failed(&action_context);
    if !held_before {
        insert_held(&action_context, 1, "first");
    }
    store::set_watch_web_restart_when_idle(&sessions_dir(&action_context), SESSION_ID, true)
        .unwrap();
    let resume_pending =
        super::super::resume::PendingSessionResumes::new(action_context.resume_updates.clone());
    let locks = action_context.session_action_locks.clone();

    process_with(&action_context, &resume_pending, locks.clone())
        .await
        .unwrap();
    action_context.record_session_start(&idle_session(Engine::Claude));
    insert_held(&action_context, 2, "second");
    process_with(&action_context, &resume_pending, locks.clone())
        .await
        .unwrap();
    let after_restart = (holds(&action_context), calls(&action_context));
    save_running(&action_context);
    let during_next_turn = holds(&action_context);
    save_idle(&action_context, Engine::Claude);
    process_with(&action_context, &resume_pending, locks)
        .await
        .unwrap();

    let both = |hold| vec![held("first", Some(hold)), held("second", Some(hold))];
    assert_eq!(
        (after_restart, during_next_turn, calls(&action_context)),
        (
            (
                both(WatchWebPromptHold::HeldAfterFailedTurn),
                vec!["restart".to_owned()]
            ),
            both(WatchWebPromptHold::Held),
            vec![
                "restart".to_owned(),
                delivery_text(Engine::Claude, 1, "first")
            ],
        ),
    );
}

#[rstest]
#[case::stopped(SessionStatus::Stopped, None)]
#[case::paused(SessionStatus::Paused, None)]
#[case::permission_wait_after_the_failure(SessionStatus::WaitingInput, Some(SessionStatus::Failed))]
#[case::permission_wait_after_a_restart(SessionStatus::WaitingInput, Some(SessionStatus::Stopped))]
#[tokio::test]
async fn failed_turn_message_stays_when_the_status_changes_without_a_turn(
    #[case] status: SessionStatus,
    #[case] status_after_permission: Option<SessionStatus>,
    action_context: ActionContext,
) {
    save_running(&action_context);
    insert_held(&action_context, 1, "first");
    save_failed(&action_context);
    let mut session = idle_session(Engine::Claude);
    session.status = status;
    session.status_after_permission = status_after_permission;
    action_context.save_session(&session);
    save_idle(&action_context, Engine::Claude);

    process(&action_context).await;

    assert_eq!(
        (holds(&action_context), calls(&action_context)),
        (
            vec![held("first", Some(WatchWebPromptHold::HeldAfterFailedTurn))],
            Vec::new()
        ),
    );
}

#[rstest]
#[tokio::test]
async fn failed_turn_message_goes_out_after_a_turn_run_with_a_leftover_permission_request(
    action_context: ActionContext,
) {
    save_running(&action_context);
    insert_held(&action_context, 1, "first");
    save_failed(&action_context);
    // A denied subagent request stays pending until `Stop`, so the next turn is never `Running`.
    let mut session = idle_session(Engine::Claude);
    session
        .pending_permission_agent_ids
        .insert("agent-1".to_owned());
    session.set_turn_status(SessionStatus::Running);
    action_context.save_session(&session);
    save_idle(&action_context, Engine::Claude);

    process(&action_context).await;

    assert_eq!(
        calls(&action_context),
        vec![delivery_text(Engine::Claude, 1, "first")]
    );
}

#[rstest]
#[case::held_before_the_failure(true)]
#[case::held_after_the_failure(false)]
#[tokio::test]
async fn turn_failed_during_a_permission_wait_keeps_messages_back(
    #[case] held_before: bool,
    action_context: ActionContext,
) {
    save_running(&action_context);
    if held_before {
        insert_held(&action_context, 1, "first");
    }
    let mut session = idle_session(Engine::Claude);
    session.wait_for_input(SessionStatus::Failed);
    action_context.save_session(&session);
    if !held_before {
        insert_held(&action_context, 1, "first");
    }

    assert_eq!(
        holds(&action_context),
        vec![held("first", Some(WatchWebPromptHold::HeldAfterFailedTurn))]
    );
}

#[rstest]
#[tokio::test]
async fn failed_turn_message_can_be_sent_now(action_context: ActionContext) {
    save_running(&action_context);
    insert_held(&action_context, 1, "first");
    save_failed(&action_context);

    let sent = post_action(&action_context, 1, "send-now").await;

    assert_eq!(
        (sent, holds(&action_context), calls(&action_context)),
        (
            json!({ "status": StatusCode::OK.as_u16(), "body": { "ok": true } }),
            vec![held("first", None)],
            vec![delivery_text(Engine::Claude, 1, "first")],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn cancelled_failed_turn_message_does_not_hold_back_later_ones(
    action_context: ActionContext,
) {
    save_running(&action_context);
    insert_held(&action_context, 1, "first");
    save_failed(&action_context);
    post_action(&action_context, 1, "cancel").await;
    save_idle(&action_context, Engine::Claude);
    insert_held(&action_context, 2, "second");

    process(&action_context).await;

    assert_eq!(
        calls(&action_context),
        vec![delivery_text(Engine::Claude, 2, "second")]
    );
}

#[rstest]
#[case::ended(true)]
#[case::archived(false)]
#[tokio::test]
async fn failed_turn_of_a_session_that_is_over_does_not_hold_back_later_messages(
    #[case] ended: bool,
    action_context: ActionContext,
) {
    save_running(&action_context);
    insert_held(&action_context, 1, "first");
    save_failed(&action_context);
    let mut session = idle_session(Engine::Claude);
    if ended {
        session.status = SessionStatus::Ended;
    } else {
        session.archived_at = Some(Utc::now());
    }
    action_context.save_session(&session);
    save_idle(&action_context, Engine::Claude);
    insert_held(&action_context, 2, "second");

    process(&action_context).await;

    assert_eq!(
        calls(&action_context),
        vec![delivery_text(Engine::Claude, 2, "second")]
    );
}

#[rstest]
#[tokio::test]
async fn conversation_marks_a_message_of_a_failed_turn(action_context: ActionContext) {
    let mut failed = idle_session(Engine::Claude);
    failed.status = SessionStatus::Failed;
    save_with_empty_transcript(&action_context, failed);
    insert_held(&action_context, 1, "first");

    assert_eq!(
        conversation(&action_context).await,
        json!([{
            "type": "queued_user",
            "content": [{ "type": "text", "text": "first" }],
            "queuedPromptId": message_id(1),
            "whenIdle": true,
            "turnFailed": true,
            "timestamp": "2026-01-02T03:04:05+00:00",
        }]),
    );
}

#[rstest]
#[case::ended(true)]
#[case::archived(false)]
#[tokio::test]
async fn session_that_is_over_leaves_held_messages_undelivered(
    #[case] ended: bool,
    action_context: ActionContext,
) {
    save_running(&action_context);
    insert_held(&action_context, 1, "first");
    let mut session = idle_session(Engine::Codex);
    if ended {
        session.status = SessionStatus::Ended;
    } else {
        session.archived_at = Some(Utc::now());
    }
    action_context.save_session(&session);
    let after_end = holds(&action_context);

    save_idle(&action_context, Engine::Codex);
    process(&action_context).await;
    let after_resume = (holds(&action_context), calls(&action_context));
    let discarded = post_action(&action_context, 1, "discard").await["status"].clone();

    let undelivered = vec![held("first", Some(WatchWebPromptHold::Undelivered))];
    assert_eq!(
        (after_end, after_resume, discarded, holds(&action_context)),
        (
            undelivered.clone(),
            (undelivered, Vec::new()),
            json!(StatusCode::OK.as_u16()),
            Vec::new(),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn failed_delivery_keeps_the_message_as_undelivered(action_context: ActionContext) {
    save_idle(&action_context, Engine::Claude);
    insert_held(&action_context, 1, "first");
    action_context.set_message_error("fixture delivery failure");

    process(&action_context).await;
    save_running(&action_context);
    save_idle(&action_context, Engine::Claude);
    process(&action_context).await;

    assert_eq!(
        (holds(&action_context), calls(&action_context)),
        (
            vec![held("first", Some(WatchWebPromptHold::Undelivered))],
            vec![delivery_text(Engine::Claude, 1, "first")],
        ),
    );
}

#[rstest]
#[case::marker_in_transcript(true, None)]
#[case::no_marker(false, Some(WatchWebPromptHold::Undelivered))]
#[tokio::test]
async fn abandoned_delivery_is_settled_without_sending_again(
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
    let mut session = idle_session(Engine::Claude);
    session.transcript_path = Some(transcript);
    action_context.save_session(&session);
    insert_held(&action_context, 1, "first");
    // A process that stopped between taking the message and recording the result.
    held_prompts::claim(&sessions_dir(&action_context), SESSION_ID, 1, Utc::now()).unwrap();

    process(&action_context).await;

    assert_eq!(
        (holds(&action_context), calls(&action_context)),
        (vec![held("first", expected)], Vec::new()),
    );
}

#[rstest]
#[tokio::test]
async fn another_process_neither_resends_nor_cancels_a_delivery_in_progress(
    action_context: ActionContext,
) {
    save_idle(&action_context, Engine::Claude);
    insert_held(&action_context, 1, "first");
    let (started, release) = action_context.block_next_message();
    let resume_pending =
        super::super::resume::PendingSessionResumes::new(action_context.resume_updates.clone());
    // Separate session action locks stand for separate processes.
    let first = process_with(&action_context, &resume_pending, Default::default());
    let second = async {
        started.await.unwrap();
        let cancel = post_action(&action_context, 1, "cancel").await["status"].clone();
        let other = process_with(&action_context, &resume_pending, Default::default());
        let release = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            release.send(()).unwrap();
        };
        let (other, ()) = tokio::join!(other, release);
        other.unwrap();
        cancel
    };
    let (first, cancel) = tokio::join!(first, second);
    first.unwrap();

    assert_eq!(
        (cancel, holds(&action_context), calls(&action_context)),
        (
            json!(StatusCode::CONFLICT.as_u16()),
            vec![held("first", None)],
            vec![delivery_text(Engine::Claude, 1, "first")],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn cancel_returns_the_message_again_when_repeated(action_context: ActionContext) {
    save_running(&action_context);
    let attachments = sample_attachments();
    action_context
        .router()
        .oneshot(post(
            "/sessions/fixture-session/messages",
            json!({
                "content": "first",
                "messageId": message_id(1),
                "whenIdle": true,
                "attachments": attachments,
            }),
        ))
        .await
        .unwrap();

    let first = post_action(&action_context, 1, "cancel").await;
    let second = post_action(&action_context, 1, "cancel").await;
    let send_now = post_action(&action_context, 1, "send-now").await["status"].clone();
    save_idle(&action_context, Engine::Claude);
    process(&action_context).await;

    let cancelled = json!({
        "status": StatusCode::OK.as_u16(),
        "body": { "ok": true, "content": "first", "attachments": attachments },
    });
    assert_eq!(
        (
            first,
            second,
            send_now,
            holds(&action_context),
            calls(&action_context)
        ),
        (
            cancelled.clone(),
            cancelled,
            json!(StatusCode::CONFLICT.as_u16()),
            Vec::new(),
            Vec::new(),
        ),
    );
}

#[rstest]
#[tokio::test]
async fn cancelled_held_message_is_not_shown(action_context: ActionContext) {
    // Cancelling leaves `resolved = 0` in the row.
    let mut running = session(SESSION_ID);
    running.status = SessionStatus::Running;
    save_with_empty_transcript(&action_context, running);
    insert_held(&action_context, 1, "first");

    let response = post_action(&action_context, 1, "cancel").await;

    assert_eq!(
        (response, conversation(&action_context).await),
        (cancelled_first(), json!([])),
    );
}

#[rstest]
#[tokio::test]
async fn cancel_keeps_the_message_when_an_attachment_is_unreadable(action_context: ActionContext) {
    save_running(&action_context);
    held_prompts::insert(
        &sessions_dir(&action_context),
        SESSION_ID,
        &message_id(1),
        "first",
        &[store::WatchWebQueuedAttachment::File {
            name: "missing.txt".to_owned(),
            path: Some(
                action_context
                    .temp_dir
                    .path()
                    .join("missing.txt")
                    .to_string_lossy()
                    .into_owned(),
            ),
        }],
        Utc::now(),
    )
    .unwrap();

    let status = post_action(&action_context, 1, "cancel").await["status"].clone();

    assert_eq!(
        (status, holds(&action_context)),
        (
            json!(StatusCode::CONFLICT.as_u16()),
            vec![held("first", Some(WatchWebPromptHold::Held))],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn rewind_moves_held_messages_to_the_new_session(action_context: ActionContext) {
    let previous = idle_session(Engine::Claude);
    action_context.save_session(&previous);
    insert_held(&action_context, 1, "first");
    insert_held(&action_context, 2, "second");
    post_action(&action_context, 2, "cancel").await;
    let mut ended = previous.clone();
    ended.status = SessionStatus::Ended;
    let mut forked = previous;
    forked.session_id = "fixture-fork".to_owned();

    store::save_rewind_sessions(&sessions_dir(&action_context), &ended, &forked).unwrap();
    let moved = store::WatchWebReadStore::open(&sessions_dir(&action_context))
        .watch_web_queued_prompts("fixture-fork")
        .unwrap()
        .into_iter()
        .map(|prompt| (prompt.content, prompt.hold))
        .collect::<Vec<_>>();

    assert_eq!(
        (holds(&action_context), moved),
        (
            Vec::new(),
            vec![
                held("first", Some(WatchWebPromptHold::Held)),
                held("second", Some(WatchWebPromptHold::Cancelled)),
            ],
        ),
    );
}

/// The loaders of the server, with the process that received the message still alive.
pub(super) fn live_loaders(context: &ActionContext) -> messages::RouteLoaders {
    let dir = sessions_dir(context);
    messages::RouteLoaders::new(
        move |id| store::WatchWebReadStore::open(&dir).watch_web_queued_prompts(id),
        |_| Ok(Vec::new()),
        |_, _| Ok(()),
        |_| Ok(Vec::new()),
    )
    .with_process_liveness_loaders(|_| Some(4242), |_| true)
}

async fn cancel_with(context: &ActionContext, loaders: messages::RouteLoaders) -> Value {
    let (router, _) = context.router_with_loaders_and_proposal_answer_locks(loaders);
    post_action_to(router, 1, "cancel").await
}

pub(super) fn save_with_empty_transcript(context: &ActionContext, mut session: Session) -> PathBuf {
    let transcript = context.temp_dir.path().join("transcript.jsonl");
    std::fs::write(&transcript, "").unwrap();
    session.transcript_path = Some(transcript.clone());
    context.save_session(&session);
    transcript
}

/// Sends a message to a busy Claude session. Returns the transcript and the sent text.
async fn send_to_busy_session(context: &ActionContext, attachments: Value) -> (PathBuf, Value) {
    let mut running = session(SESSION_ID);
    running.status = SessionStatus::Running;
    let transcript = save_with_empty_transcript(context, running);
    context
        .router()
        .oneshot(post(
            "/sessions/fixture-session/messages",
            json!({ "content": "first", "messageId": message_id(1), "attachments": attachments }),
        ))
        .await
        .unwrap();
    let sent = context.runtime.calls.lock().unwrap()[0]["content"].clone();
    (transcript, sent)
}

fn is_readable_by_agent(context: &ActionContext) -> bool {
    held_prompts::mark_read(&sessions_dir(context), SESSION_ID, &message_id(1)).unwrap()
}

#[rstest]
#[tokio::test]
async fn cancel_takes_back_a_queued_message(action_context: ActionContext) {
    let attachments = sample_attachments();
    let (transcript, sent) = send_to_busy_session(&action_context, attachments.clone()).await;
    std::fs::write(
        &transcript,
        json!({
            "type": "queue-operation",
            "operation": "enqueue",
            "timestamp": "2026-01-02T03:04:06Z",
            "content": sent,
        })
        .to_string(),
    )
    .unwrap();

    let first = cancel_with(&action_context, live_loaders(&action_context)).await;
    let second = cancel_with(&action_context, live_loaders(&action_context)).await;
    let shown = conversation(&action_context).await;
    let readable = is_readable_by_agent(&action_context);
    let calls_before = calls(&action_context);
    let send_now = post_action(&action_context, 1, "send-now").await;

    let cancelled = json!({
        "status": StatusCode::OK.as_u16(),
        "body": { "ok": true, "content": "first", "attachments": attachments },
    });
    let refused = json!({
        "status": StatusCode::CONFLICT.as_u16(),
        "body": { "error": "queued prompt is not held" },
    });
    assert_eq!(
        (
            first,
            second,
            shown,
            readable,
            send_now,
            calls(&action_context)
        ),
        (
            cancelled.clone(),
            cancelled,
            json!([]),
            false,
            refused,
            calls_before
        ),
    );
}

#[rstest]
#[case::held(false)]
#[case::handed_over(true)]
#[tokio::test]
async fn cancel_reaches_other_screens(#[case] handed_over: bool, action_context: ActionContext) {
    if handed_over {
        send_to_busy_session(&action_context, json!([])).await;
    } else {
        let mut running = session(SESSION_ID);
        running.status = SessionStatus::Running;
        save_with_empty_transcript(&action_context, running);
        insert_held(&action_context, 1, "first");
    }
    let before = session_revision(&action_context);

    let first = cancel_with(&action_context, live_loaders(&action_context)).await;
    let cancelled_at = session_revision(&action_context);
    let second = cancel_with(&action_context, live_loaders(&action_context)).await;
    let after_repeat = session_revision(&action_context);
    let query = format!("?pendingPromptIds={}", message_id(1));
    let refetched = conversation_response(&action_context, &query).await;

    assert_eq!(
        (
            first,
            second,
            cancelled_at > before,
            after_repeat == cancelled_at,
            &refetched["messages"],
            &refetched["confirmedQueuedPromptIds"],
        ),
        (
            cancelled_first(),
            cancelled_first(),
            true,
            true,
            &json!([]),
            &json!([message_id(1)]),
        ),
    );
}

#[derive(Debug, Clone, Copy)]
enum NotQueued {
    Codex,
    ReadByHook,
    DeliveredInTranscript,
    ProcessGone,
    ActionEvent,
}

#[rstest]
#[case::codex(NotQueued::Codex)]
#[case::read_by_hook(NotQueued::ReadByHook)]
#[case::delivered_in_transcript(NotQueued::DeliveredInTranscript)]
#[case::not_delivered(NotQueued::ProcessGone)]
#[case::action_event(NotQueued::ActionEvent)]
#[tokio::test]
async fn cancel_refuses_a_message_that_is_not_queued(
    #[case] state: NotQueued,
    action_context: ActionContext,
) {
    let mut loaders = live_loaders(&action_context);
    match state {
        NotQueued::Codex | NotQueued::ActionEvent => {
            let mut running = session(SESSION_ID);
            running.status = SessionStatus::Running;
            if matches!(state, NotQueued::Codex) {
                running.engine = Engine::Codex;
            }
            save_with_empty_transcript(&action_context, running);
            store::insert_watch_web_queued_prompt_from(
                &sessions_dir(&action_context),
                SESSION_ID,
                &message_id(1),
                "first",
                &[],
                matches!(state, NotQueued::ActionEvent)
                    .then_some(store::WatchWebActionEventKind::TodoCompleted),
                Utc::now(),
            )
            .unwrap();
        }
        NotQueued::ReadByHook => {
            send_to_busy_session(&action_context, json!([])).await;
            is_readable_by_agent(&action_context);
        }
        NotQueued::DeliveredInTranscript => {
            let (transcript, sent) = send_to_busy_session(&action_context, json!([])).await;
            std::fs::write(
                &transcript,
                json!({
                    "type": "user",
                    "origin": { "kind": "peer", "from": "unknown" },
                    "timestamp": "2026-01-02T03:04:06Z",
                    "message": { "content": sent },
                })
                .to_string(),
            )
            .unwrap();
        }
        NotQueued::ProcessGone => {
            send_to_busy_session(&action_context, json!([])).await;
            loaders = loaders.with_process_liveness_loaders(|_| None, |_| false);
        }
    }

    let before = session_revision(&action_context);

    let response = cancel_with(&action_context, loaders).await;

    assert_eq!(
        (
            response,
            holds(&action_context),
            session_revision(&action_context),
        ),
        (
            json!({
                "status": StatusCode::CONFLICT.as_u16(),
                "body": { "error": "queued prompt is not held" },
            }),
            vec![held("first", None)],
            before,
        ),
    );
}

#[rstest]
#[tokio::test]
async fn cancel_leaves_a_queued_message_when_an_attachment_is_unreadable(
    action_context: ActionContext,
) {
    send_to_busy_session(&action_context, sample_attachments()).await;
    std::fs::remove_dir_all(action_context.temp_dir.path().join("attachments")).unwrap();

    let status =
        cancel_with(&action_context, live_loaders(&action_context)).await["status"].clone();

    assert_eq!(
        (
            status,
            holds(&action_context),
            is_readable_by_agent(&action_context)
        ),
        (
            json!(StatusCode::CONFLICT.as_u16()),
            vec![held("first", None)],
            true,
        ),
    );
}

#[rstest]
#[tokio::test]
async fn cancelling_a_delivered_message_sends_the_next_held_one(action_context: ActionContext) {
    save_with_empty_transcript(&action_context, idle_session(Engine::Claude));
    insert_held(&action_context, 1, "first");
    insert_held(&action_context, 2, "second");
    process(&action_context).await;
    // The delivery touched the session, and the next one would wait for the grace period again.
    save_with_empty_transcript(&action_context, idle_session(Engine::Claude));
    let (sent, sent_receiver) = tokio::sync::oneshot::channel();
    action_context.set_after_message(move || {
        let _ = sent.send(());
    });

    let response = cancel_with(&action_context, live_loaders(&action_context)).await;
    tokio::time::timeout(Duration::from_secs(10), sent_receiver)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(
        (response, calls(&action_context)),
        (
            cancelled_first(),
            vec![
                delivery_text(Engine::Claude, 1, "first"),
                delivery_text(Engine::Claude, 2, "second"),
            ],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn cancel_does_not_wait_for_the_session_action_lock(action_context: ActionContext) {
    save_running(&action_context);
    insert_held(&action_context, 1, "first");
    let _guard = super::super::messages::lock_session_action(
        &action_context.session_action_locks,
        SESSION_ID,
    )
    .await;

    let response = tokio::time::timeout(
        Duration::from_secs(10),
        post_action(&action_context, 1, "cancel"),
    )
    .await
    .unwrap();

    assert_eq!(response, cancelled_first());
}

/// The response that takes back the message "first", sent without attachments.
fn cancelled_first() -> Value {
    json!({
        "status": StatusCode::OK.as_u16(),
        "body": { "ok": true, "content": "first", "attachments": [] },
    })
}
