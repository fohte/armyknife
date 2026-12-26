use super::super::types::{Engine, HookInput, Session};
use super::super::watch_web::finished_task_ids;

/// Applies what a `PostToolUse` result says about background work.
pub(super) fn record_tool_result(session: &mut Session, input: &HookInput) {
    if let Some(task_id) = input.launched_background_task_id() {
        session.pending_bg_task_ids.insert(task_id.to_string());
    }

    if input.engine != Engine::Claude || input.agent_id.is_some() {
        return;
    }
    let Some(response) = input.tool_response.as_ref() else {
        return;
    };
    let field = |key: &str| response.get(key).and_then(serde_json::Value::as_str);
    match input.tool_name.as_deref() {
        // A foreground subagent has already finished when its result arrives.
        Some("Agent") if field("status") == Some("async_launched") => {
            if let Some(agent_id) = field("agentId") {
                session.pending_agent_task_ids.insert(agent_id.to_string());
            }
        }
        Some("SendMessage") => {
            if let Some(agent_id) = field("resumedAgentId") {
                session.pending_agent_task_ids.insert(agent_id.to_string());
            }
        }
        // A stopped task usually never sends a completion notification.
        Some("TaskStop") => {
            if let Some(task_id) = field("task_id") {
                session.pending_bg_task_ids.remove(task_id);
                session.pending_agent_task_ids.remove(task_id);
            }
        }
        _ => {}
    }
}

/// Drops the work the transcript shows as finished. Anything uncertain stays
/// pending, because waiting too long is safer than stopping running work.
pub(super) fn drop_finished_tasks(session: &mut Session, input: &HookInput) {
    if input.engine != Engine::Claude || input.agent_id.is_some() {
        return;
    }
    let Some(transcript_path) = input.transcript_path.as_deref() else {
        return;
    };
    let pending = session
        .pending_bg_task_ids
        .union(&session.pending_agent_task_ids)
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    if pending.is_empty() {
        return;
    }
    match finished_task_ids(transcript_path, pending) {
        Ok(finished) => {
            session
                .pending_bg_task_ids
                .retain(|id| !finished.contains(id));
            session
                .pending_agent_task_ids
                .retain(|id| !finished.contains(id));
        }
        Err(error) => tracing::warn!(
            event = "agent.hook.finished_task_scan_failed",
            session_id = %session.session_id,
            error = %error,
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use indoc::{formatdoc, indoc};
    use rstest::rstest;
    use serde_json::{Value, json};

    use super::super::{HookEvent, HookInput, SideEffects, process_hook_event_impl};
    use crate::commands::agent::store;
    use crate::commands::agent::types::Session;

    fn set_of(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|id| (*id).to_string()).collect()
    }

    /// Runs one hook on a session with `fixture-shell` and `fixture-agent`
    /// pending, and returns both pending sets.
    fn pending_after(event: HookEvent, payload: Value) -> (BTreeSet<String>, BTreeSet<String>) {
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
        session.pending_bg_task_ids = set_of(&["fixture-shell"]);
        session.pending_agent_task_ids = set_of(&["fixture-agent"]);
        store::save_session_to(sessions_dir, &session).unwrap();

        let input: HookInput = serde_json::from_value(payload).unwrap();
        process_hook_event_impl(event, input, sessions_dir, &SideEffects::none()).unwrap();

        let reloaded = store::load_session_from(sessions_dir, "fixture-session")
            .unwrap()
            .unwrap();
        (
            reloaded.pending_bg_task_ids,
            reloaded.pending_agent_task_ids,
        )
    }

    #[rstest]
    #[case::background_subagent(
        "Agent",
        json!({"status": "async_launched", "agentId": "fixture-new"}),
        None,
        &["fixture-shell"],
        &["fixture-agent", "fixture-new"],
    )]
    #[case::foreground_subagent(
        "Agent",
        json!({"status": "completed", "agentId": "fixture-new"}),
        None,
        &["fixture-shell"],
        &["fixture-agent"],
    )]
    #[case::resumed_subagent(
        "SendMessage",
        json!({"success": true, "resumedAgentId": "fixture-new"}),
        None,
        &["fixture-shell"],
        &["fixture-agent", "fixture-new"],
    )]
    #[case::stopped_shell(
        "TaskStop",
        json!({"task_id": "fixture-shell"}),
        None,
        &[],
        &["fixture-agent"],
    )]
    #[case::stopped_subagent(
        "TaskStop",
        json!({"task_id": "fixture-agent"}),
        None,
        &["fixture-shell"],
        &[],
    )]
    #[case::launch_inside_a_subagent(
        "Agent",
        json!({"status": "async_launched", "agentId": "fixture-new"}),
        Some("fixture-parent"),
        &["fixture-shell"],
        &["fixture-agent"],
    )]
    #[case::stop_inside_a_subagent(
        "TaskStop",
        json!({"task_id": "fixture-shell"}),
        Some("fixture-parent"),
        &["fixture-shell"],
        &["fixture-agent"],
    )]
    fn post_tool_use_tracks_background_work(
        #[case] tool_name: &str,
        #[case] tool_response: Value,
        #[case] agent_id: Option<&str>,
        #[case] expected_bg: &[&str],
        #[case] expected_agent: &[&str],
    ) {
        let actual = pending_after(
            HookEvent::PostToolUse,
            json!({
                "session_id": "fixture-session",
                "cwd": "/fixture/worktree",
                "tool_name": tool_name,
                "tool_response": tool_response,
                "agent_id": agent_id,
            }),
        );

        assert_eq!(actual, (set_of(expected_bg), set_of(expected_agent)));
    }

    fn notification(task_id: &str, extra: &str) -> String {
        formatdoc! {"
            <task-notification>
            <task-id>{task_id}</task-id>
            <status>completed</status>
            {extra}</task-notification>
        "}
    }

    /// A notification delivered in the middle of a turn.
    fn queued(task_id: &str) -> Value {
        json!({"type": "attachment", "attachment": {
            "type": "queued_command",
            "prompt": notification(task_id, ""),
        }})
    }

    /// A notification delivered between turns.
    fn delivered(task_id: &str, extra: &str) -> Value {
        json!({
            "type": "user",
            "origin": {"kind": "task-notification"},
            "message": {"content": notification(task_id, extra)},
        })
    }

    fn at(mut record: Value, second: u8) -> Value {
        record["timestamp"] = json!(format!("2000-01-01T00:00:0{second}.000Z"));
        record
    }

    const RESUMING_NOTE: &str = indoc! {"
        <note>The agent is being resumed with them and will notify again.</note>
    "};

    const RESUME_CALL_TAG: &str = "<tool-use-id>fixture-tool</tool-use-id>";
    const EARLIER_CALL_TAG: &str = "<tool-use-id>fixture-earlier-tool</tool-use-id>";

    fn resumed(agent_id: &str) -> Value {
        let body = json!({"success": true, "resumedAgentId": agent_id}).to_string();
        json!({"type": "user", "message": {"content": [{
            "type": "tool_result",
            "tool_use_id": "fixture-tool",
            "content": [{"type": "text", "text": body}],
        }]}})
    }

    #[rstest]
    #[case::finished_mid_turn(
        vec![queued("fixture-shell"), queued("fixture-agent")],
        &[],
        &[],
    )]
    #[case::finished_between_turns(
        vec![delivered("fixture-shell", ""), delivered("fixture-agent", "")],
        &[],
        &[],
    )]
    #[case::no_notification(vec![], &["fixture-shell"], &["fixture-agent"])]
    #[case::resumed_after_finishing(
        vec![queued("fixture-agent"), resumed("fixture-agent")],
        &["fixture-shell"],
        &["fixture-agent"],
    )]
    #[case::finished_after_resuming(
        vec![resumed("fixture-agent"), queued("fixture-agent")],
        &["fixture-shell"],
        &[],
    )]
    #[case::resuming_with_late_messages(
        vec![delivered("fixture-agent", RESUMING_NOTE)],
        &["fixture-shell"],
        &["fixture-agent"],
    )]
    #[case::finished_after_late_messages(
        vec![delivered("fixture-agent", RESUMING_NOTE), delivered("fixture-agent", "")],
        &["fixture-shell"],
        &[],
    )]
    #[case::older_notification_written_after_resume(
        vec![at(resumed("fixture-agent"), 2), at(queued("fixture-agent"), 1)],
        &["fixture-shell"],
        &["fixture-agent"],
    )]
    #[case::newer_notification_after_an_older_one(
        vec![
            at(resumed("fixture-agent"), 2),
            at(queued("fixture-agent"), 1),
            at(queued("fixture-agent"), 3),
        ],
        &["fixture-shell"],
        &[],
    )]
    #[case::notification_at_the_resume_time(
        vec![at(resumed("fixture-agent"), 1), at(queued("fixture-agent"), 1)],
        &["fixture-shell"],
        &["fixture-agent"],
    )]
    #[case::resume_without_a_timestamp(
        vec![resumed("fixture-agent"), at(queued("fixture-agent"), 1)],
        &["fixture-shell"],
        &[],
    )]
    #[case::earlier_run_notification_after_resume(
        vec![
            at(resumed("fixture-agent"), 1),
            at(delivered("fixture-agent", EARLIER_CALL_TAG), 2),
        ],
        &["fixture-shell"],
        &["fixture-agent"],
    )]
    #[case::resumed_run_notification_older_than_resume(
        vec![
            at(resumed("fixture-agent"), 2),
            at(delivered("fixture-agent", RESUME_CALL_TAG), 1),
        ],
        &["fixture-shell"],
        &[],
    )]
    #[case::waiting_on_its_own_work(
        vec![delivered(
            "fixture-agent",
            "<note>This agent stopped with background work of its own still running</note>\n",
        )],
        &["fixture-shell"],
        &["fixture-agent"],
    )]
    fn turns_ending_without_stop_drop_only_finished_work(
        #[values(HookEvent::StopFailure, HookEvent::Interrupt)] event: HookEvent,
        #[case] records: Vec<Value>,
        #[case] expected_bg: &[&str],
        #[case] expected_agent: &[&str],
    ) {
        let transcript = tempfile::NamedTempFile::new().unwrap();
        let lines = records
            .iter()
            .map(|record| format!("{record}\n"))
            .collect::<String>();
        std::fs::write(transcript.path(), lines).unwrap();

        let actual = pending_after(
            event,
            json!({
                "session_id": "fixture-session",
                "cwd": "/fixture/worktree",
                "transcript_path": transcript.path(),
            }),
        );

        assert_eq!(actual, (set_of(expected_bg), set_of(expected_agent)));
    }

    #[rstest]
    #[case::missing_transcript(None, None, false)]
    #[case::subagent_hook(Some("fixture-parent"), None, true)]
    #[case::codex(None, Some("codex"), true)]
    fn leaves_pending_work_unchanged(
        #[values(HookEvent::StopFailure, HookEvent::Interrupt)] event: HookEvent,
        #[case] agent_id: Option<&str>,
        #[case] engine: Option<&str>,
        #[case] transcript_exists: bool,
    ) {
        let temp_dir = tempfile::tempdir().unwrap();
        let transcript_path = temp_dir.path().join("fixture-transcript.jsonl");
        if transcript_exists {
            std::fs::write(&transcript_path, format!("{}\n", queued("fixture-agent"))).unwrap();
        }
        let mut payload = json!({
            "session_id": "fixture-session",
            "cwd": "/fixture/worktree",
            "agent_id": agent_id,
            "transcript_path": transcript_path,
        });
        if let Some(engine) = engine {
            payload["engine"] = json!(engine);
        }

        let actual = pending_after(event, payload);

        assert_eq!(
            actual,
            (set_of(&["fixture-shell"]), set_of(&["fixture-agent"]))
        );
    }
}
