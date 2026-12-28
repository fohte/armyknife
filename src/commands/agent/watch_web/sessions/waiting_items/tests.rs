use chrono::TimeZone;
use indoc::indoc;
use rstest::rstest;
use serde_json::{Value, json};

use super::*;
use crate::commands::agent::types::SessionStatus;

#[rstest]
#[case::first_nonempty_line(indoc! {"
    First reply line
    Second reply line
"}, Some("First reply line"))]
#[case::trims_line("  First reply line  ", Some("First reply line"))]
#[case::no_nonempty_line("   ", None)]
fn first_line_returns_the_first_nonempty_trimmed_line(
    #[case] reply: &str,
    #[case] expected: Option<&str>,
) {
    assert_eq!(first_line(reply).as_deref(), expected);
}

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

fn reviewing_session(status: SessionStatus) -> Session {
    Session {
        status,
        crit_urls: vec!["https://crit.example/review/1".to_owned()],
        ..session(&[], None)
    }
}

fn request(id: &str, tool: &str, tool_input: Value) -> (String, PermissionRequestData) {
    (
        id.to_owned(),
        PermissionRequestData {
            tool_name: Some(tool.to_owned()),
            tool_input,
            pending: true,
            requested_at: Some(DateTime::UNIX_EPOCH),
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
        { "kind": "Approve", "since": "1970-01-01T00:16:40Z", "requestedAt": "1970-01-01T00:00:00Z", "requestId": "request-a", "tool": "Bash" },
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
        "requestedAt": "1970-01-01T00:00:00Z",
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
        "requestedAt": "1970-01-01T00:00:00Z",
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
#[case::unreadable_subagent_question_is_one_approval(
    Session {
        current_tool_name: Some("AskUserQuestion".to_owned()),
        ..session(&[("agent-a", "request-a")], None)
    },
    None,
    SessionCategory::NeedsAction,
    Vec::new(),
    Vec::new(),
    json!([{ "kind": "Approve", "since": "1970-01-01T00:16:40Z", "requestId": "request-a" }]),
)]
#[case::unreadable_subagent_plan_is_one_approval(
    Session {
        current_tool_name: Some("ExitPlanMode".to_owned()),
        ..session(&[("agent-a", "request-a")], None)
    },
    None,
    SessionCategory::NeedsAction,
    Vec::new(),
    Vec::new(),
    json!([{ "kind": "Approve", "since": "1970-01-01T00:16:40Z", "requestId": "request-a" }]),
)]
#[case::unreadable_main_question_stays_one_while_a_subagent_waits(
    Session {
        current_tool_name: Some("AskUserQuestion".to_owned()),
        ..session(&[(MAIN_THREAD_AGENT_KEY, "request-main"), ("agent-a", "request-a")], None)
    },
    None,
    SessionCategory::NeedsAction,
    Vec::new(),
    Vec::new(),
    json!([
        { "kind": "Question", "since": "1970-01-01T00:16:40Z", "requestId": "request-main" },
        { "kind": "Approve", "since": "1970-01-01T00:16:40Z", "requestId": "request-a" },
    ]),
)]
#[case::unreadable_main_plan_stays_one_while_a_subagent_waits(
    Session {
        current_tool_name: Some("ExitPlanMode".to_owned()),
        ..session(&[(MAIN_THREAD_AGENT_KEY, "request-main"), ("agent-a", "request-a")], None)
    },
    None,
    SessionCategory::NeedsAction,
    Vec::new(),
    Vec::new(),
    json!([
        { "kind": "Approve", "since": "1970-01-01T00:16:40Z", "requestId": "request-a" },
        { "kind": "Plan", "since": "1970-01-01T00:16:40Z", "requestId": "request-main" },
    ]),
)]
#[case::waiting_session_waits_for_its_crit_review(
    reviewing_session(SessionStatus::WaitingInput),
    Some(UserTurnKind::Crit),
    SessionCategory::NeedsAction,
    Vec::new(),
    Vec::new(),
    json!([{ "kind": "Review", "since": "1970-01-01T00:16:40Z" }]),
)]
#[case::running_session_has_no_crit_review(
    reviewing_session(SessionStatus::Running),
    None,
    SessionCategory::Done,
    Vec::new(),
    Vec::new(),
    json!([]),
)]
#[case::stopped_session_without_background_work_has_no_crit_review(
    reviewing_session(SessionStatus::Stopped),
    None,
    SessionCategory::Done,
    Vec::new(),
    Vec::new(),
    json!([]),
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
        display_status: session.display_status(),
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

#[rstest]
fn builds_items_from_proposals_and_unfolded_todos() {
    let todo = |seq, title: &str, folded| IncompleteAgentTodo {
        session_id: "fixture-session".to_owned(),
        seq,
        title: title.to_owned(),
        detail: None,
        folded,
        added_folded: false,
        created_at: DateTime::UNIX_EPOCH,
    };
    let proposals = [(
        "fixture-session".to_owned(),
        1,
        json!({ "title": "Sample proposal", "options": [] }).to_string(),
        DateTime::UNIX_EPOCH,
    )];

    let items = stored_waiting_items(
        &proposals,
        &[todo(2, "Folded todo", true), todo(3, "Sample todo", false)],
    )
    .unwrap();

    assert_eq!(
        serde_json::to_value(items).unwrap(),
        json!({ "fixture-session": [
            { "kind": "Proposal", "since": "1970-01-01T00:00:00Z", "title": "Sample proposal", "seq": 1 },
            { "kind": "Todo", "since": "1970-01-01T00:00:00Z", "title": "Sample todo", "seq": 3 },
        ] }),
    );
}

#[rstest]
fn builds_unlisted_items_from_folded_todos() {
    let todo = |seq, title: &str, folded| IncompleteAgentTodo {
        session_id: "fixture-session".to_owned(),
        seq,
        title: title.to_owned(),
        detail: None,
        folded,
        added_folded: false,
        created_at: DateTime::UNIX_EPOCH,
    };

    let items =
        folded_todo_waiting_items(&[todo(2, "Folded todo", true), todo(3, "Sample todo", false)]);

    assert_eq!(
        serde_json::to_value(items).unwrap(),
        json!({ "fixture-session": [
            { "kind": "Todo", "since": "1970-01-01T00:00:00Z", "title": "Folded todo", "seq": 2 },
        ] }),
    );
}

#[rstest]
#[case::review_waiting_while_the_session_works(
    reviewing_session(SessionStatus::Running),
    json!([{ "kind": "Review", "since": "1970-01-01T00:16:40Z" }]),
)]
#[case::review_listed_while_the_session_waits(
    reviewing_session(SessionStatus::WaitingInput),
    json!([]),
)]
#[case::review_finished(
    Session {
        crit_not_waiting_urls: ["https://crit.example/review/1".to_owned()].into(),
        ..reviewing_session(SessionStatus::Running)
    },
    json!([]),
)]
fn keeps_a_crit_review_left_out_of_the_list(#[case] session: Session, #[case] expected: Value) {
    let items = unlisted_waiting_items(
        &session,
        session.display_status(),
        Utc.timestamp_opt(1_000, 0).unwrap(),
        &[],
    );

    assert_eq!(serde_json::to_value(items).unwrap(), expected);
}
