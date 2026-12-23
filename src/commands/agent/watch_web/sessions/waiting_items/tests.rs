use chrono::TimeZone;
use indoc::indoc;
use rstest::rstest;
use serde_json::{Value, json};

use super::*;

fn session(pending: &[(&str, &str)], last_message: Option<&str>) -> Session {
    let mut session: Session = serde_json::from_value(json!({
        "session_id": "fixture-session",
        "cwd": "/workspace/project",
        "status": "stopped",
        "created_at": "1970-01-01T00:00:00Z",
        "updated_at": "1970-01-01T00:00:00Z",
        "last_message": last_message,
    }))
    .unwrap();
    for &(agent_key, request_id) in pending {
        session
            .pending_permission_agent_ids
            .insert(agent_key.to_string());
        session
            .pending_permission_request_ids
            .insert(agent_key.to_string(), request_id.to_string());
    }
    session
}

fn request(id: &str, tool: &str, tool_input: Value) -> (String, PermissionRequestData) {
    (
        id.to_owned(),
        PermissionRequestData {
            tool_name: Some(tool.to_owned()),
            tool_input,
            pending: true,
        },
    )
}

#[rstest]
#[case::subagent_permissions_wait_one_approval_each(
    session(&[("agent-a", "request-a"), ("agent-b", "request-b")], None),
    None,
    SessionCategory::NeedsAction,
    vec![request("request-a", "Bash", json!({}))],
    Vec::new(),
    json!([
        { "kind": "Approve", "since": "1970-01-01T00:16:40Z", "requestId": "request-a", "tool": "Bash" },
        { "kind": "Approve", "since": "1970-01-01T00:16:40Z", "requestId": "request-b" },
    ]),
)]
#[case::plan_permission_is_not_an_approval(
    session(&[(MAIN_THREAD_AGENT_KEY, "request-plan")], None),
    None,
    SessionCategory::NeedsAction,
    vec![request("request-plan", "ExitPlanMode", json!({
        "plan": indoc! {"
            ```
            # inside a code block
            ```
            ## Sample rollout plan
        "},
    }))],
    Vec::new(),
    json!([{
        "kind": "Plan",
        "since": "1970-01-01T00:16:40Z",
        "title": "Sample rollout plan",
        "requestId": "request-plan",
    }]),
)]
#[case::subagent_question_is_not_an_approval(
    session(&[("agent-a", "request-a")], None),
    None,
    SessionCategory::NeedsAction,
    vec![request("request-a", "AskUserQuestion", json!({
        "questions": [{ "question": "Which layout?" }],
    }))],
    Vec::new(),
    json!([{
        "kind": "Question",
        "since": "1970-01-01T00:16:40Z",
        "title": "Which layout?",
        "requestId": "request-a",
    }]),
)]
#[case::failed_turn_replaces_permission_waits(
    session(&[(MAIN_THREAD_AGENT_KEY, "request-main")], Some(indoc! {"

        Sample failure
        details
    "})),
    Some(UserTurnKind::Failed),
    SessionCategory::NeedsAction,
    vec![request("request-main", "Bash", json!({}))],
    vec![WaitingItem::proposal(2, "Sample proposal".to_owned(), DateTime::UNIX_EPOCH)],
    json!([
        { "kind": "Proposal", "since": "1970-01-01T00:00:00Z", "title": "Sample proposal", "seq": 2 },
        { "kind": "Error", "since": "1970-01-01T00:16:40Z", "title": "Sample failure" },
    ]),
)]
#[case::needs_action_without_a_request_is_stopped(
    session(&[], None),
    None,
    SessionCategory::NeedsAction,
    Vec::new(),
    Vec::new(),
    json!([{ "kind": "Stopped", "since": "1970-01-01T00:16:40Z" }]),
)]
#[case::done_session_waits_for_nothing(
    session(&[], None),
    None,
    SessionCategory::Done,
    Vec::new(),
    Vec::new(),
    json!([]),
)]
fn lists_what_a_session_waits_for(
    #[case] session: Session,
    #[case] turn: Option<UserTurnKind>,
    #[case] category_when_not_later: SessionCategory,
    #[case] requests: Vec<(String, PermissionRequestData)>,
    #[case] stored: Vec<WaitingItem>,
    #[case] expected: Value,
) {
    let items = waiting_items(WaitingContext {
        session: &session,
        turn,
        category_when_not_later,
        last_activity_at: Utc.timestamp_opt(1_000, 0).unwrap(),
        stored: &stored,
        documents: &[],
        permission_requests: &requests.into_iter().collect(),
        question_preview: None,
    });

    assert_eq!(serde_json::to_value(items).unwrap(), expected);
}
