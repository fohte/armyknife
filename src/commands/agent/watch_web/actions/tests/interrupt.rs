use std::io::Write;

use axum::body::to_bytes;
use axum::http::StatusCode;
use indoc::indoc;
use rstest::rstest;
use serde_json::{Value, json};
use tokio::time::Instant;
use tower::ServiceExt;

use super::{ActionContext, action_context, post_empty, session};
use crate::commands::agent::claude_registry::TurnStatus;
use crate::commands::agent::types::{Session, SessionStatus};

const BUSY: Option<TurnStatus> = Some(TurnStatus::Busy { since: 1 });
const NEXT_TURN: Option<TurnStatus> = Some(TurnStatus::Busy { since: 2 });
const IDLE: Option<TurnStatus> = Some(TurnStatus::Idle);
const OTHER: Option<TurnStatus> = Some(TurnStatus::Other);
const UNREADABLE: Option<TurnStatus> = None;

const INTERRUPT_RECORD: &str = indoc! {r#"
    {"type":"user","message":{"content":[{"type":"text","text":"[Request interrupted by user]"}]}}
"#};
const NEXT_INPUT_RECORD: &str = indoc! {r#"
    {"type":"user","origin":{"kind":"peer"},"message":{"content":"Next request."}}
"#};
const LOOKALIKE_RECORDS: &str = indoc! {r#"
    {"type":"user","message":{"content":[{"type":"tool_result","content":"[Request interrupted by user]"}]}}
    {"type":"assistant","message":{"content":[{"type":"text","text":"[Request interrupted by user]"}]}}
"#};
const HALF_WRITTEN_RECORD: &str =
    r#"{"type":"user","message":{"content":"[Request interrupted by user"#;

fn stopped() -> (StatusCode, Value) {
    (StatusCode::OK, json!({ "ok": true }))
}

fn not_running() -> (StatusCode, Value) {
    (
        StatusCode::CONFLICT,
        json!({ "error": "session is not running" }),
    )
}

fn still_running() -> (StatusCode, Value) {
    (
        StatusCode::BAD_GATEWAY,
        json!({ "error": "Claude Code is still running after the interrupt. Try again, or open it in the terminal." }),
    )
}

fn unconfirmed() -> (StatusCode, Value) {
    (
        StatusCode::BAD_GATEWAY,
        json!({ "error": "Could not confirm that Claude Code stopped. Open it in the terminal to check." }),
    )
}

#[derive(Debug, PartialEq)]
struct Outcome {
    response: (StatusCode, Value),
    escape_seconds: Vec<u64>,
    /// When the response came back, which is also when the lock is released.
    answered_after_seconds: u64,
}

fn outcome(
    response: (StatusCode, Value),
    escape_seconds: &[u64],
    answered_after_seconds: u64,
) -> Outcome {
    Outcome {
        response,
        escape_seconds: escape_seconds.to_vec(),
        answered_after_seconds,
    }
}

fn running_session() -> Session {
    let mut session = session("sample-session");
    session.status = SessionStatus::Running;
    session
}

/// `statuses[n]` is what Claude Code reports after `n` Escapes; the last one repeats.
async fn interrupt(
    context: &ActionContext,
    session: &Session,
    statuses: &[Option<TurnStatus>],
) -> Outcome {
    context.save_session(session);
    *context.runtime.turn_statuses.lock().unwrap() = statuses.to_vec();
    let started = Instant::now();

    let response = context
        .router()
        .oneshot(post_empty("/sessions/sample-session/interrupt"))
        .await
        .unwrap();

    let answered_after_seconds = started.elapsed().as_secs();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    Outcome {
        response: (status, serde_json::from_slice(&body).unwrap()),
        escape_seconds: context
            .runtime
            .escape_times
            .lock()
            .unwrap()
            .iter()
            .map(|sent_at| sent_at.duration_since(started).as_secs())
            .collect(),
        answered_after_seconds,
    }
}

#[rstest]
#[case::stops_on_the_first_escape(&[BUSY, IDLE], outcome(stopped(), &[0], 0))]
#[case::stops_on_the_second_escape(&[BUSY, BUSY, IDLE], outcome(stopped(), &[0, 1], 1))]
#[case::stops_on_the_third_escape(&[BUSY, BUSY, BUSY, IDLE], outcome(stopped(), &[0, 1, 2], 2))]
#[case::queued_message_starts_the_next_turn(&[BUSY, NEXT_TURN], outcome(stopped(), &[0], 0))]
#[case::never_stops(&[BUSY], outcome(still_running(), &[0, 1, 2], 3))]
#[case::reports_another_status_after_escape(&[BUSY, OTHER], outcome(still_running(), &[0], 1))]
#[case::becomes_unreadable_after_escape(&[BUSY, UNREADABLE], outcome(unconfirmed(), &[0], 1))]
#[case::unreadable_before_escape(&[UNREADABLE], outcome(unconfirmed(), &[0], 1))]
#[case::already_idle(&[IDLE], outcome(not_running(), &[], 0))]
#[case::another_status_before_escape(&[OTHER], outcome(not_running(), &[], 0))]
#[tokio::test(start_paused = true)]
async fn interrupt_repeats_escape_only_while_the_same_turn_runs(
    #[case] statuses: &[Option<TurnStatus>],
    #[case] expected: Outcome,
    action_context: ActionContext,
) {
    let outcome = interrupt(&action_context, &running_session(), statuses).await;

    assert_eq!(outcome, expected);
}

/// The registry stays `busy` throughout, as it does while a subagent runs.
#[rstest]
#[case::interrupt_record("", INTERRUPT_RECORD, true, outcome(stopped(), &[0], 0))]
#[case::input_of_the_next_turn("", NEXT_INPUT_RECORD, true, outcome(stopped(), &[0], 0))]
#[case::same_text_in_a_tool_result_and_a_reply(
    "",
    LOOKALIKE_RECORDS,
    true,
    outcome(unconfirmed(), &[0, 1, 2], 3)
)]
#[case::record_still_being_written(
    "",
    HALF_WRITTEN_RECORD,
    true,
    outcome(unconfirmed(), &[0, 1, 2], 3)
)]
#[case::nothing_added_with_a_subagent("", "", true, outcome(unconfirmed(), &[0, 1, 2], 3))]
#[case::nothing_added_without_a_subagent("", "", false, outcome(still_running(), &[0, 1, 2], 3))]
#[case::input_from_before_the_escape(
    NEXT_INPUT_RECORD,
    "",
    true,
    outcome(unconfirmed(), &[0, 1, 2], 3)
)]
#[case::already_interrupted(INTERRUPT_RECORD, "", true, outcome(not_running(), &[], 0))]
#[tokio::test(start_paused = true)]
async fn interrupt_reads_the_end_of_the_turn_from_the_transcript(
    #[case] before: &str,
    #[case] after_escape: &'static str,
    #[case] has_subagent: bool,
    #[case] expected: Outcome,
    action_context: ActionContext,
) {
    let transcript = action_context.temp_dir.path().join("transcript.jsonl");
    std::fs::write(&transcript, before).unwrap();
    let mut session = running_session();
    session.transcript_path = Some(transcript.clone());
    if has_subagent {
        session
            .pending_agent_task_ids
            .insert("sample-agent".to_string());
    }
    *action_context.runtime.after_escape.lock().unwrap() = Some(Box::new(move || {
        std::fs::OpenOptions::new()
            .append(true)
            .open(transcript)
            .unwrap()
            .write_all(after_escape.as_bytes())
            .unwrap();
    }));

    let outcome = interrupt(&action_context, &session, &[BUSY]).await;

    assert_eq!(outcome, expected);
}
