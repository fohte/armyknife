use axum::body::to_bytes;
use axum::http::StatusCode;
use rstest::rstest;
use serde_json::{Value, json};
use tokio::time::Instant;
use tower::ServiceExt;

use super::{ActionContext, action_context, post_empty, session};
use crate::commands::agent::claude_registry::TurnStatus;
use crate::commands::agent::types::SessionStatus;

const BUSY: Option<TurnStatus> = Some(TurnStatus::Busy { since: 1 });
const NEXT_TURN: Option<TurnStatus> = Some(TurnStatus::Busy { since: 2 });
const IDLE: Option<TurnStatus> = Some(TurnStatus::Idle);
const OTHER: Option<TurnStatus> = Some(TurnStatus::Other);
const UNREADABLE: Option<TurnStatus> = None;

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

/// `statuses[n]` is what Claude Code reports after `n` Escapes; the last one repeats.
#[rstest]
#[case::stops_on_the_first_escape(&[BUSY, IDLE], stopped(), &[0])]
#[case::stops_on_the_second_escape(&[BUSY, BUSY, IDLE], stopped(), &[0, 1])]
#[case::stops_on_the_third_escape(&[BUSY, BUSY, BUSY, IDLE], stopped(), &[0, 1, 2])]
#[case::queued_message_starts_the_next_turn(&[BUSY, NEXT_TURN], stopped(), &[0])]
#[case::never_stops(&[BUSY], still_running(), &[0, 1, 2])]
#[case::reports_another_status_after_escape(&[BUSY, OTHER], still_running(), &[0])]
#[case::becomes_unreadable_after_escape(&[BUSY, UNREADABLE], unconfirmed(), &[0])]
#[case::unreadable_before_escape(&[UNREADABLE], unconfirmed(), &[0])]
#[case::already_idle(&[IDLE], not_running(), &[])]
#[case::another_status_before_escape(&[OTHER], not_running(), &[])]
#[tokio::test(start_paused = true)]
async fn interrupt_repeats_escape_only_while_the_same_turn_runs(
    #[case] statuses: &[Option<TurnStatus>],
    #[case] expected_response: (StatusCode, Value),
    #[case] expected_escape_seconds: &[u64],
    action_context: ActionContext,
) {
    let mut session = session("sample-session");
    session.status = SessionStatus::Running;
    action_context.save_session(&session);
    *action_context.runtime.turn_statuses.lock().unwrap() = statuses.to_vec();
    let started = Instant::now();

    let response = action_context
        .router()
        .oneshot(post_empty("/sessions/sample-session/interrupt"))
        .await
        .unwrap();

    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let escape_seconds: Vec<u64> = action_context
        .runtime
        .escape_times
        .lock()
        .unwrap()
        .iter()
        .map(|sent_at| sent_at.duration_since(started).as_secs())
        .collect();
    assert_eq!(
        (
            (status, serde_json::from_slice::<Value>(&body).unwrap()),
            escape_seconds,
        ),
        (expected_response, expected_escape_seconds.to_vec()),
    );
}
