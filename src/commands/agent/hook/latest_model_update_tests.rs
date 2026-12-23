use rstest::rstest;
use serde_json::json;

use super::{HookEvent, HookInput, SideEffects, process_hook_event_impl};
use crate::commands::agent::store;
use crate::commands::agent::types::{Session, SessionStatus};

#[rstest]
#[case::stop_of_a_resumed_process(HookEvent::Stop, true, |_: &mut Session, _: &mut HookInput| {}, None)]
#[case::stop_of_the_turn_running_at_the_request(
    HookEvent::Stop,
    false,
    |_: &mut Session, _: &mut HookInput| {},
    Some("requested")
)]
#[case::stop_failure(
    HookEvent::StopFailure,
    true,
    |_: &mut Session, _: &mut HookInput| {},
    Some("resumed")
)]
#[case::subagent_stop(
    HookEvent::Stop,
    true,
    |_: &mut Session, input: &mut HookInput| input.agent_id = Some("fixture-agent".to_string()),
    Some("resumed")
)]
#[case::stop_during_a_shutdown(
    HookEvent::Stop,
    true,
    |session: &mut Session, _: &mut HookInput| session.sweep_signaled = true,
    Some("resumed")
)]
#[case::stop_after_a_pause(
    HookEvent::Stop,
    true,
    |session: &mut Session, _: &mut HookInput| session.status = SessionStatus::Paused,
    Some("resumed")
)]
fn only_a_response_after_a_resume_completes_a_model_update(
    #[case] event: HookEvent,
    #[case] resumed: bool,
    #[case] arrange: fn(&mut Session, &mut HookInput),
    #[case] expected: Option<&str>,
) {
    let temp_dir = tempfile::tempdir().unwrap();
    let sessions_dir = temp_dir.path();
    let mut session: Session = serde_json::from_value(json!({
        "session_id": "fixture-session",
        "cwd": "/fixture/worktree",
        "status": "running",
        "created_at": "2000-01-01T00:00:00Z",
        "updated_at": "2000-01-01T00:00:00Z",
    }))
    .unwrap();
    let mut input: HookInput = serde_json::from_value(json!({
        "session_id": "fixture-session",
        "cwd": "/fixture/worktree",
    }))
    .unwrap();
    arrange(&mut session, &mut input);
    store::save_session_to(sessions_dir, &session).unwrap();
    store::request_latest_model_update(sessions_dir, "fixture-session").unwrap();
    if resumed {
        store::mark_latest_model_update_resumed(sessions_dir, "fixture-session").unwrap();
    }

    process_hook_event_impl(event, input, sessions_dir, &SideEffects::none()).unwrap();

    let update: Option<String> = store::open_connection(sessions_dir)
        .unwrap()
        .query_row(
            "SELECT latest_model_update FROM watch_web_session_state WHERE session_id = ?1",
            ["fixture-session"],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(update.as_deref(), expected);
}
