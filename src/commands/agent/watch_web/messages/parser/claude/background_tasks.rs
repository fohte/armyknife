use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::commands::agent::peer_message::task_notification_envelope;

use super::super::super::claude_content_text;
use super::super::super::{BackgroundTask, BackgroundTaskKind};
use super::state::ToolUse;
use super::state::tool_result_text;
use super::user_input::user_text;

#[derive(Clone, Default)]
pub(super) struct BackgroundTaskTracker {
    tasks: Vec<RunningBackgroundTask>,
}

impl BackgroundTaskTracker {
    pub(super) fn complete_tool_use(
        &mut self,
        tool_use: &ToolUse,
        record: &Value,
        result: &Value,
        now: DateTime<Utc>,
    ) {
        if !is_background_tool(&tool_use.name, tool_use.input.as_ref(), record) {
            return;
        }
        let Some(task_id) = background_task_id(&tool_use.name, record, result) else {
            return;
        };
        self.tasks.retain(|task| task.id != task_id);
        let kind = background_task_kind(&tool_use.name, record);
        self.tasks.push(RunningBackgroundTask {
            id: task_id,
            description: tool_use_description(tool_use),
            started_at: tool_use.started_at.unwrap_or(now),
            kind,
            agent_type: if kind == BackgroundTaskKind::Subagent {
                tool_use
                    .input
                    .as_ref()
                    .and_then(|input| input.get("subagent_type"))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            } else {
                None
            },
            output_path: background_task_output_path(kind, record, result),
        });
    }

    pub(super) fn finish_notification(&mut self, text: &str) {
        if let Some(task_id) = finished_task_notification_id(text) {
            self.tasks.retain(|task| task.id != task_id);
        }
    }

    pub(super) fn stop(&mut self, input: Option<&Value>, name: &str) {
        if !is_task_stop_tool(name) {
            return;
        }
        let Some(task_id) = input.and_then(|input| {
            [
                "task_id", "taskId", "agent_id", "agentId", "shell_id", "shellId",
            ]
            .into_iter()
            .find_map(|key| input.get(key).and_then(Value::as_str))
        }) else {
            return;
        };
        self.tasks.retain(|task| task.id != task_id);
    }

    pub(super) fn into_api_tasks(self, now: DateTime<Utc>) -> Vec<BackgroundTask> {
        self.tasks
            .into_iter()
            .map(|task| BackgroundTask {
                id: task.id,
                description: task.description,
                elapsed_seconds: u64::try_from(
                    now.signed_duration_since(task.started_at)
                        .num_seconds()
                        .max(0),
                )
                .unwrap_or_default(),
                kind: task.kind,
                agent_type: task.agent_type,
                output_path: task.output_path,
            })
            .collect()
    }
}

pub(super) fn task_notification_text(record: &Value) -> Option<String> {
    let origin = record.get("origin").or_else(|| {
        record
            .get("attachment")
            .and_then(|attachment| attachment.get("origin"))
    });
    let origin_kind = origin
        .and_then(|origin| origin.get("kind"))
        .and_then(Value::as_str);
    if origin_kind == Some("human") {
        return None;
    }
    let is_task_notification_origin = origin_kind == Some("task-notification");
    if !is_task_notification_origin && !has_task_notification_marker(record) {
        return None;
    }
    let text = notification_text(record)?;
    (is_task_notification_origin || task_notification_body(&text).is_some()).then_some(text)
}

fn has_task_notification_marker(record: &Value) -> bool {
    let user_content = (record.get("type").and_then(Value::as_str) == Some("user"))
        .then(|| {
            record
                .get("message")
                .and_then(|message| message.get("content"))
        })
        .flatten();
    let attachment_prompt = record
        .get("attachment")
        .filter(|attachment| {
            attachment.get("type").and_then(Value::as_str) == Some("queued_command")
        })
        .and_then(|attachment| attachment.get("prompt"));
    let content = user_content.or(attachment_prompt);
    const MARKER: &str = "<task-notification>";
    match content {
        Some(Value::String(text)) => text.contains(MARKER),
        Some(Value::Array(blocks)) => blocks.iter().any(|block| {
            block.get("type").and_then(Value::as_str) != Some("tool_result")
                && block
                    .get("text")
                    .and_then(Value::as_str)
                    .is_some_and(|text| text.contains(MARKER))
        }),
        _ => false,
    }
}

pub(super) fn finished_task_notification_id(text: &str) -> Option<&str> {
    let body = task_notification_body(text)?;
    if will_notify_again(body) {
        return None;
    }
    let task_id = tagged_value(body, "task-id")?;
    let status = tagged_value(body, "status")?;
    matches!(status, "completed" | "failed" | "killed" | "stopped").then_some(task_id)
}

pub(super) fn task_notification_tool_use_id(text: &str) -> Option<&str> {
    tagged_value(task_notification_body(text)?, "tool-use-id")
}

fn notification_text(record: &Value) -> Option<String> {
    if record.get("type").and_then(Value::as_str) == Some("user")
        && let Some(message) = record.get("message")
    {
        return Some(user_text(message));
    }
    let attachment = record.get("attachment")?;
    (attachment.get("type").and_then(Value::as_str) == Some("queued_command"))
        .then(|| claude_content_text(attachment.get("prompt")))
}

fn task_notification_body(text: &str) -> Option<&str> {
    task_notification_envelope(text)?
        .notification
        .strip_prefix("<task-notification>")?
        .strip_suffix("</task-notification>")
}

const WAITING_FOR_OWN_BACKGROUND_WORK_SUMMARY: &str = "is waiting on its own background work";
const WAITING_FOR_OWN_BACKGROUND_WORK_NOTE: &str =
    "This agent stopped with background work of its own still running";
// Claude Code resumes the agent by itself, leaving no resume result to read.
const RESUMING_WITH_LATE_MESSAGES_NOTE: &str =
    "The agent is being resumed with them and will notify again";

/// Whether the agent keeps running and sends another notification.
fn will_notify_again(body: &str) -> bool {
    [
        ("summary", WAITING_FOR_OWN_BACKGROUND_WORK_SUMMARY),
        ("note", WAITING_FOR_OWN_BACKGROUND_WORK_NOTE),
        ("note", RESUMING_WITH_LATE_MESSAGES_NOTE),
    ]
    .into_iter()
    .any(|(tag, marker)| tagged_value(body, tag).is_some_and(|value| value.contains(marker)))
}

#[derive(Clone)]
struct RunningBackgroundTask {
    id: String,
    description: String,
    started_at: DateTime<Utc>,
    kind: BackgroundTaskKind,
    agent_type: Option<String>,
    output_path: Option<PathBuf>,
}

fn background_task_output_path(
    kind: BackgroundTaskKind,
    record: &Value,
    result: &Value,
) -> Option<PathBuf> {
    if kind != BackgroundTaskKind::BackgroundTask {
        return None;
    }
    if let Some(path) = record
        .get("toolUseResult")
        .and_then(|result| result.get("backgroundOutputPath"))
        .and_then(Value::as_str)
    {
        return Some(PathBuf::from(path));
    }
    // Slimmed transcripts drop the structured value and keep only this text.
    let text = tool_result_text(result.get("content")?)?;
    let path = text
        .split_once("Output is being written to:")?
        .1
        .trim()
        .lines()
        .next()?
        // The next sentence follows the path on the same line.
        .split(". ")
        .next()?
        .trim();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

fn background_task_kind(name: &str, record: &Value) -> BackgroundTaskKind {
    if name == "Task" || (name == "Agent" && is_async_agent_result(record.get("toolUseResult"))) {
        BackgroundTaskKind::Subagent
    } else {
        BackgroundTaskKind::BackgroundTask
    }
}

fn is_background_tool(name: &str, input: Option<&Value>, record: &Value) -> bool {
    (matches!(name, "Bash" | "Task")
        && input
            .and_then(|input| input.get("run_in_background"))
            .and_then(Value::as_bool)
            == Some(true))
        // A Bash command moved to the background by its timeout has no
        // `run_in_background` input; only its structured result tells.
        || (name == "Bash"
            && record
                .get("toolUseResult")
                .and_then(|result| result.get("backgroundTaskId"))
                .is_some_and(Value::is_string))
        || (name == "Agent" && is_async_agent_result(record.get("toolUseResult")))
}

fn is_async_agent_result(result: Option<&Value>) -> bool {
    result.is_some_and(|result| {
        result.get("isAsync").and_then(Value::as_bool) == Some(true)
            && result.get("status").and_then(Value::as_str) == Some("async_launched")
    })
}

fn is_task_stop_tool(name: &str) -> bool {
    matches!(name, "TaskStop" | "KillShell")
}

fn tool_use_description(tool_use: &ToolUse) -> String {
    let description = tool_use
        .input
        .as_ref()
        .and_then(|input| {
            ["description", "command", "prompt"]
                .into_iter()
                .find_map(|key| input.get(key).and_then(Value::as_str))
        })
        .filter(|description| !description.trim().is_empty())
        .unwrap_or(&tool_use.name);
    description.chars().take(240).collect()
}

fn background_task_id(name: &str, record: &Value, result: &Value) -> Option<String> {
    let structured_result = record.get("toolUseResult");
    if name == "Agent"
        && is_async_agent_result(structured_result)
        && let Some(agent_id) = structured_result
            .and_then(|result| result.get("agentId"))
            .and_then(Value::as_str)
    {
        return Some(agent_id.to_owned());
    }
    let id = structured_result.and_then(|result| {
        [
            "task_id",
            "taskId",
            "background_task_id",
            "backgroundTaskId",
            "shell_id",
            "shellId",
        ]
        .into_iter()
        .find_map(|key| result.get(key).and_then(Value::as_str))
    });
    id.map(str::to_owned).or_else(|| {
        tool_result_text(result.get("content")?)
            .as_deref()
            .and_then(background_task_id_from_text)
    })
}

fn background_task_id_from_text(text: &str) -> Option<String> {
    let lowercase_text = text.to_ascii_lowercase();
    let background_index = lowercase_text.find("background")?;
    let id_index = lowercase_text[background_index..].find("id:")? + background_index + "id:".len();
    let candidate = text[id_index..].split_whitespace().next()?;
    let id = candidate.trim_matches(|character: char| {
        !character.is_ascii_alphanumeric() && !matches!(character, '-' | '_')
    });
    (!id.is_empty()).then(|| id.to_owned())
}

fn tagged_value<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let start = format!("<{tag}>");
    let end = format!("</{tag}>");
    text.split_once(&start)?
        .1
        .split_once(&end)
        .map(|(value, _)| value)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::path::PathBuf;

    use chrono::{DateTime, Utc};
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use serde_json::{Value, json};

    use super::super::parse_with_background_tasks_and_peer_out_messages;
    use crate::commands::agent::watch_web::messages::{
        BackgroundTask, BackgroundTaskKind, ChatItem, ToolOperation,
    };

    #[rstest]
    #[case::background(true)]
    #[case::foreground(false)]
    fn classifies_bash_tasks_by_background_mode(
        background_bash_transcript: String,
        running_background_task: BackgroundTask,
        #[case] run_in_background: bool,
    ) {
        let transcript = background_bash_transcript.replace(
            "\"run_in_background\":true",
            &format!("\"run_in_background\":{run_in_background}"),
        );
        let expected_tasks = if run_in_background {
            vec![running_background_task]
        } else {
            Vec::new()
        };
        assert_eq!(
            parse_with_background_tasks_and_peer_out_messages(
                Cursor::new(transcript),
                None,
                None,
                None,
                timestamp("2026-01-01T00:01:30Z"),
                &[],
            )
            .unwrap(),
            (background_bash_messages(), expected_tasks),
        );
    }

    #[rstest]
    fn lists_bash_tasks_moved_to_background_by_timeout(
        timed_out_bash_transcript: String,
        running_background_task: BackgroundTask,
    ) {
        assert_eq!(
            parse_with_background_tasks_and_peer_out_messages(
                Cursor::new(timed_out_bash_transcript),
                None,
                None,
                None,
                timestamp("2026-01-01T00:01:30Z"),
                &[],
            )
            .unwrap(),
            (background_bash_messages(), vec![running_background_task]),
        );
    }

    #[rstest]
    #[case::structured_value(
        background_bash_transcript()
            .replace(
                r#""toolUseResult":{}"#,
                r#""toolUseResult":{"backgroundOutputPath":"/fixture/structured-output.log"}"#,
            )
            .replace(
                "/fixture/task-output.log",
                "/fixture/task-output.log. You will be notified when it completes — do not poll that file or sleep while waiting.",
            ),
        "/fixture/structured-output.log"
    )]
    #[case::run_in_background_text(
        background_bash_transcript().replace(
            "/fixture/task-output.log",
            "/fixture/task-output.log. You will be notified when it completes — do not poll that file or sleep while waiting.",
        ),
        "/fixture/task-output.log"
    )]
    #[case::timed_out_text(
        timed_out_bash_transcript().replace(
            "/fixture/task-output.log",
            "/fixture/task-output.log. You will be notified when it completes. It is running now: do not start a second copy while it runs.",
        ),
        "/fixture/task-output.log"
    )]
    fn reads_the_output_path_of_a_background_bash_task(
        running_background_task: BackgroundTask,
        #[case] transcript: String,
        #[case] expected_path: &str,
    ) {
        assert_eq!(
            parse_with_background_tasks_and_peer_out_messages(
                Cursor::new(transcript),
                None,
                None,
                None,
                timestamp("2026-01-01T00:01:30Z"),
                &[],
            )
            .unwrap(),
            (
                background_bash_messages(),
                vec![BackgroundTask {
                    output_path: Some(PathBuf::from(expected_path)),
                    ..running_background_task
                }],
            ),
        );
    }

    #[rstest]
    #[case::completed(background_bash_transcript(), "completed", Vec::new(), true, false)]
    #[case::timed_out_bash_completed(
        timed_out_bash_transcript(),
        "completed",
        Vec::new(),
        true,
        false
    )]
    #[case::failed_status_field_marks_event_failed(
        background_bash_transcript(),
        "failed",
        Vec::new(),
        true,
        true
    )]
    #[case::killed(background_bash_transcript(), "killed", Vec::new(), true, false)]
    #[case::stopped(background_bash_transcript(), "stopped", Vec::new(), true, false)]
    #[case::still_running(background_bash_transcript(), "running", vec![BackgroundTask {
        id: "fixture-task-id".to_string(),
        description: "Watch the synthetic build".to_string(),
        elapsed_seconds: 90,
        kind: BackgroundTaskKind::BackgroundTask,
        agent_type: None,
        output_path: Some(PathBuf::from("/fixture/task-output.log")),
    }], true, false)]
    #[case::legacy_notification(
        background_bash_transcript(),
        "completed",
        Vec::new(),
        false,
        false
    )]
    fn task_notifications_only_remove_finished_tasks(
        #[case] transcript: String,
        #[case] status: &str,
        #[case] expected_tasks: Vec<BackgroundTask>,
        #[case] include_origin: bool,
        #[case] expected_failed: bool,
    ) {
        let mut notification = json!({
            "uuid": "fixture-notification-row",
            "parentUuid": "fixture-disconnected-parent-row",
            "type": "user",
            "message": {"content": format!(
                "<task-notification><task-id>fixture-task-id</task-id><status>{status}</status></task-notification>"
            )},
        });
        if include_origin {
            notification["origin"] = json!({"kind": "task-notification"});
        }
        let mut expected_messages = background_bash_messages();
        expected_messages.push(ChatItem::Event {
            kind: super::super::super::super::EventKind::System,
            text: format!("Background task fixture-task-id {status}"),
            timestamp: None,
            failed: expected_failed,
        });
        assert_notification_transcript(transcript, notification, expected_messages, expected_tasks);
    }

    #[rstest]
    #[case::completed_without_origin("completed", false)]
    #[case::failed_without_origin("failed", false)]
    #[case::killed_without_origin("killed", false)]
    #[case::completed_with_attachment_origin("completed", true)]
    fn queued_command_notifications_remove_finished_tasks(
        background_bash_transcript: String,
        #[case] status: &str,
        #[case] include_origin: bool,
    ) {
        let mut notification = json!({
            "uuid": "fixture-queued-notification-row",
            "parentUuid": "fixture-disconnected-parent-row",
            "attachment": {
                "type": "queued_command",
                "prompt": format!(
                    "<task-notification><task-id>fixture-task-id</task-id><status>{status}</status></task-notification>"
                ),
            },
        });
        if include_origin {
            notification["attachment"]["origin"] = json!({"kind": "task-notification"});
        }
        let mut expected_messages = background_bash_messages();
        expected_messages.push(ChatItem::Event {
            kind: super::super::super::super::EventKind::System,
            text: format!("Background task fixture-task-id {status}"),
            timestamp: None,
            failed: status == "failed",
        });
        assert_notification_transcript(
            background_bash_transcript,
            notification,
            expected_messages,
            Vec::new(),
        );
    }

    #[rstest]
    #[case::user_content(false)]
    #[case::queued_command_prompt(true)]
    fn array_text_blocks_finish_task_notifications(
        background_bash_transcript: String,
        #[case] queued_command: bool,
    ) {
        let text = "<task-notification><task-id>fixture-task-id</task-id><status>completed</status></task-notification>";
        let notification = if queued_command {
            json!({
                "uuid": "fixture-array-notification-row",
                "parentUuid": "fixture-disconnected-parent-row",
                "attachment": {
                    "type": "queued_command",
                    "prompt": [{"type": "text", "text": text}],
                },
            })
        } else {
            json!({
                "uuid": "fixture-array-notification-row",
                "parentUuid": "fixture-disconnected-parent-row",
                "type": "user",
                "message": {"content": [{"type": "text", "text": text}]},
            })
        };
        let mut expected_messages = background_bash_messages();
        expected_messages.push(ChatItem::Event {
            kind: super::super::super::super::EventKind::System,
            text: "Background task fixture-task-id completed".to_string(),
            timestamp: None,
            failed: false,
        });

        assert_notification_transcript(
            background_bash_transcript,
            notification,
            expected_messages,
            Vec::new(),
        );
    }

    #[rstest]
    fn tool_result_marker_does_not_finish_a_running_task(
        background_bash_transcript: String,
        running_background_task: BackgroundTask,
    ) {
        let notification = json!({
            "uuid": "fixture-tool-result-marker-row",
            "parentUuid": "fixture-bash-call-row",
            "sourceToolAssistantUUID": "fixture-bash-call-row",
            "type": "user",
            "message": {"content": [{
                "type": "tool_result",
                "tool_use_id": "fixture-unmatched-tool-id",
                "content": "<task-notification><task-id>fixture-task-id</task-id><status>completed</status></task-notification>",
            }]},
        });

        assert_notification_transcript(
            background_bash_transcript,
            notification,
            background_bash_messages(),
            vec![running_background_task],
        );
    }

    #[rstest]
    fn prefixed_task_notifications_remove_finished_tasks(background_bash_transcript: String) {
        let notification = indoc! {r#"
            [SYSTEM NOTIFICATION - NOT USER INPUT]
            <task-notification><task-id>fixture-task-id</task-id><status>completed</status></task-notification>
        "#};
        let notification_record = json!({
            "uuid": "fixture-prefixed-notification-row",
            "parentUuid": "fixture-disconnected-parent-row",
            "type": "user",
            "message": {"content": notification},
        });

        let mut expected_messages = background_bash_messages();
        expected_messages.push(ChatItem::Event {
            kind: super::super::super::super::EventKind::System,
            text: "Background task fixture-task-id completed".to_string(),
            timestamp: None,
            failed: false,
        });

        assert_notification_transcript(
            background_bash_transcript,
            notification_record,
            expected_messages,
            Vec::new(),
        );
    }

    #[rstest]
    #[case::inner_tags(
        "I saw <task-id>fixture-task-id</task-id> with <status>completed</status> in the output."
    )]
    #[case::quoted_notification(
        "The documentation quotes <task-notification><task-id>fixture-task-id</task-id><status>completed</status></task-notification>."
    )]
    fn quoted_task_tags_in_user_text_do_not_finish_a_running_task(
        background_bash_transcript: String,
        running_background_task: BackgroundTask,
        #[case] user_text: &str,
    ) {
        let mut transcript = background_bash_transcript;
        transcript.push_str(
            &serde_json::to_string(&json!({
                "type": "user",
                "message": {"content": user_text},
            }))
            .unwrap(),
        );
        transcript.push('\n');

        let mut expected_messages = background_bash_messages();
        expected_messages.push(ChatItem::User {
            id: None,
            rewind_id: None,
            text: user_text.to_string(),
            timestamp: None,
            from: None,
            queued_prompt_id: None,
        });

        assert_eq!(
            parse_with_background_tasks_and_peer_out_messages(
                Cursor::new(transcript),
                None,
                None,
                None,
                timestamp("2026-01-01T00:01:30Z"),
                &[],
            )
            .unwrap(),
            (expected_messages, vec![running_background_task],),
        );
    }

    fn assert_notification_transcript(
        mut transcript: String,
        notification: Value,
        expected_messages: Vec<ChatItem>,
        expected_tasks: Vec<BackgroundTask>,
    ) {
        transcript.push_str(&serde_json::to_string(&notification).unwrap());
        transcript.push('\n');
        transcript.push_str(
            &serde_json::to_string(&json!({
                "uuid": "fixture-current-row",
                "parentUuid": "fixture-bash-result-row",
                "type": "system",
            }))
            .unwrap(),
        );
        transcript.push('\n');

        assert_eq!(
            parse_with_background_tasks_and_peer_out_messages(
                Cursor::new(transcript),
                None,
                None,
                None,
                timestamp("2026-01-01T00:01:30Z"),
                &[],
            )
            .unwrap(),
            (expected_messages, expected_tasks),
        );
    }

    #[rstest]
    #[case::task_stop(
        "TaskStop",
        json!({"task_id": "fixture-task-id"}),
        "TaskStop",
        r#"{"task_id":"fixture-task-id"}"#,
    )]
    #[case::kill_shell(
        "KillShell",
        json!({"shell_id": "fixture-task-id"}),
        "KillShell",
        r#"{"shell_id":"fixture-task-id"}"#,
    )]
    fn stop_tool_calls_remove_running_tasks(
        background_bash_transcript: String,
        #[case] tool: &str,
        #[case] input: Value,
        #[case] result_tool: &str,
        #[case] result_target: &str,
    ) {
        let mut transcript = background_bash_transcript;
        let stop_call = json!({
            "uuid": "fixture-stop-call-row",
            "parentUuid": "fixture-bash-result-row",
            "type": "assistant",
            "message": {"content": [{
                "type": "tool_use",
                "id": "fixture-stop-tool-use-id",
                "name": tool,
                "input": input,
            }]},
        });
        let stop_result = json!({
            "uuid": "fixture-stop-result-row",
            "parentUuid": "fixture-stop-call-row",
            "type": "user",
            "toolUseResult": {},
            "sourceToolAssistantUUID": "fixture-stop-call-row",
            "message": {"content": [{
                "type": "tool_result",
                "tool_use_id": "fixture-stop-tool-use-id",
                "content": "Synthetic stop result.",
            }]},
        });
        transcript.push_str(&serde_json::to_string(&stop_call).unwrap());
        transcript.push('\n');
        transcript.push_str(&serde_json::to_string(&stop_result).unwrap());
        transcript.push('\n');

        assert_eq!(
            parse_with_background_tasks_and_peer_out_messages(
                Cursor::new(transcript),
                None,
                None,
                None,
                timestamp("2026-01-01T00:01:30Z"),
                &[],
            )
            .unwrap(),
            (
                vec![
                    ChatItem::User {
                        id: Some("fixture-prompt-row".to_owned()),
                        rewind_id: Some("fixture-prompt-row".to_owned()),
                        text: "Watch the fixture build.".to_string(),
                        timestamp: None,
                        from: None,
                        queued_prompt_id: None,
                    },
                    ChatItem::ToolSummary {
                        summary: format!("Bash ×1  {result_tool} ×1"),
                        operations: vec![
                            ToolOperation {
                                tool: "Bash".to_string(),
                                target: Some("watch fixture build".to_string()),
                                failed: false,
                                failure: None,
                            },
                            ToolOperation {
                                tool: result_tool.to_string(),
                                target: Some(result_target.to_string()),
                                failed: false,
                                failure: None,
                            },
                        ],
                        timestamp: Some("2026-01-01T00:00:00+00:00".to_string()),
                    },
                ],
                Vec::new(),
            ),
        );
    }

    #[test]
    fn reports_a_running_task_tool_subagent() {
        let transcript = indoc! {r#"
            {"uuid":"fixture-task-prompt-row","parentUuid":null,"type":"user","message":{"content":"Delegate a synthetic task."}}
            {"uuid":"fixture-task-call-row","parentUuid":"fixture-task-prompt-row","type":"assistant","timestamp":"2026-01-01T00:00:00Z","message":{"content":[{"type":"tool_use","id":"fixture-task-tool-use-id","name":"Task","input":{"description":"Review the synthetic task","prompt":"Review a fictional task.","subagent_type":"FixtureExplorer","run_in_background":true}}]}}
            {"uuid":"fixture-task-result-row","parentUuid":"fixture-task-call-row","type":"user","sourceToolAssistantUUID":"fixture-task-call-row","toolUseResult":{"task_id":"fixture-task-id"},"message":{"content":[{"type":"tool_result","tool_use_id":"fixture-task-tool-use-id","content":"The task was launched."}]}}
        "#};

        assert_eq!(
            parse_with_background_tasks_and_peer_out_messages(
                Cursor::new(transcript),
                None,
                None,
                None,
                timestamp("2026-01-01T00:00:30Z"),
                &[],
            )
            .unwrap(),
            (
                vec![
                    ChatItem::User {
                        id: Some("fixture-task-prompt-row".to_owned()),
                        rewind_id: Some("fixture-task-prompt-row".to_owned()),
                        text: "Delegate a synthetic task.".to_string(),
                        timestamp: None,
                        from: None,
                        queued_prompt_id: None,
                    },
                    ChatItem::ToolSummary {
                        summary: "Task ×1".to_string(),
                        operations: vec![ToolOperation {
                            tool: "Task".to_string(),
                            target: Some("FixtureExplorer · Review the synthetic task".to_string()),
                            failed: false,
                            failure: None,
                        }],
                        timestamp: Some("2026-01-01T00:00:00+00:00".to_string()),
                    },
                ],
                vec![BackgroundTask {
                    id: "fixture-task-id".to_string(),
                    description: "Review the synthetic task".to_string(),
                    elapsed_seconds: 30,
                    kind: BackgroundTaskKind::Subagent,
                    agent_type: Some("FixtureExplorer".to_string()),
                    output_path: None,
                }],
            ),
        );
    }

    #[rstest]
    #[case::asynchronous(true, "async_launched", true)]
    #[case::not_async(false, "async_launched", false)]
    #[case::not_launched(true, "running", false)]
    fn reports_only_asynchronous_agent_results(
        mut async_agent_transcript: String,
        #[case] is_async: bool,
        #[case] status: &str,
        #[case] is_reported: bool,
    ) {
        let result_record = json!({
            "uuid": "fixture-agent-result-row",
            "parentUuid": "fixture-agent-call-row",
            "type": "user",
            "sourceToolAssistantUUID": "fixture-agent-call-row",
            "toolUseResult": {
                "agentId": "fixture-agent-id",
                "isAsync": is_async,
                "status": status,
            },
            "message": {"content": [{
                "type": "tool_result",
                "tool_use_id": "fixture-agent-tool-use-id",
                "content": "agentId: fixture-agent-id (internal ID)",
            }]},
        });
        async_agent_transcript.push_str(&serde_json::to_string(&result_record).unwrap());
        async_agent_transcript.push('\n');
        let expected_tasks = if is_reported {
            vec![BackgroundTask {
                id: "fixture-agent-id".to_string(),
                description: "Review the synthetic change".to_string(),
                elapsed_seconds: 45,
                kind: BackgroundTaskKind::Subagent,
                agent_type: Some("FixtureExplorer".to_string()),
                output_path: None,
            }]
        } else {
            Vec::new()
        };

        assert_eq!(
            parse_with_background_tasks_and_peer_out_messages(
                Cursor::new(async_agent_transcript),
                None,
                None,
                None,
                timestamp("2026-01-01T00:00:45Z"),
                &[],
            )
            .unwrap(),
            (
                vec![
                    ChatItem::User {
                        id: Some("fixture-agent-prompt-row".to_owned()),
                        rewind_id: Some("fixture-agent-prompt-row".to_owned()),
                        text: "Review the synthetic change.".to_string(),
                        timestamp: None,
                        from: None,
                        queued_prompt_id: None,
                    },
                    ChatItem::ToolSummary {
                        summary: "Agent ×1".to_string(),
                        operations: vec![ToolOperation {
                            tool: "Agent".to_string(),
                            target: Some(
                                "FixtureExplorer · Review the synthetic change".to_string(),
                            ),
                            failed: false,
                            failure: None,
                        }],
                        timestamp: Some("2026-01-01T00:00:00+00:00".to_string()),
                    },
                ],
                expected_tasks,
            ),
        );
    }

    #[rstest]
    #[case::summary(
        "summary",
        "Agent \"Fixture agent\" is waiting on its own background work"
    )]
    #[case::note("note", "Agent \"Fixture agent\" has interim work")]
    #[case::resuming_with_late_messages("resume", "Agent \"Fixture agent\" has interim work")]
    fn keeps_subagent_until_its_own_background_work_finishes(
        mut async_agent_transcript: String,
        #[case] retained_reason_tag: &str,
        #[case] expected_interim_event_text: &str,
    ) {
        let result_record = json!({
            "uuid": "fixture-agent-result-row",
            "parentUuid": "fixture-agent-call-row",
            "type": "user",
            "sourceToolAssistantUUID": "fixture-agent-call-row",
            "toolUseResult": {
                "agentId": "fixture-agent-id",
                "isAsync": true,
                "status": "async_launched",
            },
            "message": {"content": [{
                "type": "tool_result",
                "tool_use_id": "fixture-agent-tool-use-id",
                "content": "Agent launched.",
            }]},
        });
        async_agent_transcript.push_str(&serde_json::to_string(&result_record).unwrap());
        async_agent_transcript.push('\n');
        let mut interim_notification = indoc! {r#"
            {"type":"user","origin":{"kind":"task-notification"},"message":{"content":"<task-notification>\n<task-id>fixture-agent-id</task-id>\n<tool-use-id>fixture-tool-use-id</tool-use-id>\n<output-file>/fixture/agent-output.log</output-file>\n<status>completed</status>\n<summary>Agent \"Fixture agent\" is waiting on its own background work</summary>\n<note>This agent stopped with background work of its own still running. It may resume on its own when that work completes or reports, and the same task-id notifies again if it does; the result below may be interim.</note>\n</task-notification>"}}
        "#}
        .to_string();
        if retained_reason_tag == "summary" {
            interim_notification = interim_notification.replace(
                "<note>This agent stopped with background work of its own still running. It may resume on its own when that work completes or reports, and the same task-id notifies again if it does; the result below may be interim.</note>",
                "<note>Additional details are unavailable.</note>",
            );
        } else {
            interim_notification = interim_notification.replace(
                "Agent \\\"Fixture agent\\\" is waiting on its own background work",
                "Agent \\\"Fixture agent\\\" has interim work",
            );
        }
        if retained_reason_tag == "resume" {
            interim_notification = interim_notification.replace(
                "This agent stopped with background work of its own still running. It may resume on its own when that work completes or reports, and the same task-id notifies again if it does; the result below may be interim.",
                "One or more messages sent to this agent arrived after this run's last step, too late for the result below. The agent is being resumed with them and will notify again. Wait for that notification before resending.",
            );
        }
        let final_notification = indoc! {r#"
            {"type":"user","origin":{"kind":"task-notification"},"message":{"content":"<task-notification>\n<task-id>fixture-agent-id</task-id>\n<tool-use-id>fixture-tool-use-id</tool-use-id>\n<output-file>/fixture/agent-output.log</output-file>\n<status>completed</status>\n<summary>Agent \"Fixture agent\" completed its work</summary>\n</task-notification>"}}
        "#};
        async_agent_transcript.push_str(&interim_notification);
        let interim_result = parse_with_background_tasks_and_peer_out_messages(
            Cursor::new(async_agent_transcript.clone()),
            None,
            None,
            None,
            timestamp("2026-01-01T00:00:45Z"),
            &[],
        )
        .unwrap();
        assert_eq!(
            interim_result,
            (
                vec![
                    ChatItem::User {
                        id: Some("fixture-agent-prompt-row".to_owned()),
                        rewind_id: Some("fixture-agent-prompt-row".to_owned()),
                        text: "Review the synthetic change.".to_string(),
                        timestamp: None,
                        from: None,
                        queued_prompt_id: None,
                    },
                    ChatItem::ToolSummary {
                        summary: "Agent ×1".to_string(),
                        operations: vec![ToolOperation {
                            tool: "Agent".to_string(),
                            target: Some(
                                "FixtureExplorer · Review the synthetic change".to_string(),
                            ),
                            failed: false,
                            failure: None,
                        }],
                        timestamp: Some("2026-01-01T00:00:00+00:00".to_string()),
                    },
                    ChatItem::Event {
                        kind: super::super::super::super::EventKind::System,
                        text: expected_interim_event_text.to_string(),
                        timestamp: None,
                        failed: false,
                    },
                ],
                vec![BackgroundTask {
                    id: "fixture-agent-id".to_string(),
                    description: "Review the synthetic change".to_string(),
                    elapsed_seconds: 45,
                    kind: BackgroundTaskKind::Subagent,
                    agent_type: Some("FixtureExplorer".to_string()),
                    output_path: None,
                }],
            ),
        );

        async_agent_transcript.push_str(final_notification);

        assert_eq!(
            parse_with_background_tasks_and_peer_out_messages(
                Cursor::new(async_agent_transcript),
                None,
                None,
                None,
                timestamp("2026-01-01T00:00:45Z"),
                &[],
            )
            .unwrap(),
            (
                vec![
                    ChatItem::User {
                        id: Some("fixture-agent-prompt-row".to_owned()),
                        rewind_id: Some("fixture-agent-prompt-row".to_owned()),
                        text: "Review the synthetic change.".to_string(),
                        timestamp: None,
                        from: None,
                        queued_prompt_id: None,
                    },
                    ChatItem::ToolSummary {
                        summary: "Agent ×1".to_string(),
                        operations: vec![ToolOperation {
                            tool: "Agent".to_string(),
                            target: Some(
                                "FixtureExplorer · Review the synthetic change".to_string(),
                            ),
                            failed: false,
                            failure: None,
                        }],
                        timestamp: Some("2026-01-01T00:00:00+00:00".to_string()),
                    },
                    ChatItem::Event {
                        kind: super::super::super::super::EventKind::System,
                        text: expected_interim_event_text.to_string(),
                        timestamp: None,
                        failed: false,
                    },
                    ChatItem::Event {
                        kind: super::super::super::super::EventKind::System,
                        text: "Agent \"Fixture agent\" completed its work".to_string(),
                        timestamp: None,
                        failed: false,
                    },
                ],
                Vec::new(),
            ),
        );
    }

    #[fixture]
    fn async_agent_transcript() -> String {
        indoc! {r#"
            {"uuid":"fixture-agent-prompt-row","parentUuid":null,"type":"user","message":{"content":"Review the synthetic change."}}
            {"uuid":"fixture-agent-call-row","parentUuid":"fixture-agent-prompt-row","type":"assistant","timestamp":"2026-01-01T00:00:00Z","message":{"content":[{"type":"tool_use","id":"fixture-agent-tool-use-id","name":"Agent","input":{"subagent_type":"FixtureExplorer","description":"Review the synthetic change","prompt":"Review a fictional change."}}]}}
        "#}
        .to_string()
    }

    #[fixture]
    fn background_bash_transcript() -> String {
        indoc! {r#"
            {"uuid":"fixture-prompt-row","parentUuid":null,"type":"user","message":{"content":"Watch the fixture build."}}
            {"uuid":"fixture-bash-call-row","parentUuid":"fixture-prompt-row","type":"assistant","timestamp":"2026-01-01T00:00:00Z","message":{"content":[{"type":"tool_use","id":"fixture-bash-tool-use-id","name":"Bash","input":{"command":"watch fixture build","description":"Watch the synthetic build","run_in_background":true}}]}}
            {"uuid":"fixture-bash-result-row","parentUuid":"fixture-bash-call-row","type":"user","sourceToolAssistantUUID":"fixture-bash-call-row","toolUseResult":{},"message":{"content":[{"type":"tool_result","tool_use_id":"fixture-bash-tool-use-id","content":"Command running in background with ID: fixture-task-id. Output is being written to: /fixture/task-output.log"}]}}
        "#}
        .to_string()
    }

    #[fixture]
    fn timed_out_bash_transcript() -> String {
        indoc! {r#"
            {"uuid":"fixture-prompt-row","parentUuid":null,"type":"user","message":{"content":"Watch the fixture build."}}
            {"uuid":"fixture-bash-call-row","parentUuid":"fixture-prompt-row","type":"assistant","timestamp":"2026-01-01T00:00:00Z","message":{"content":[{"type":"tool_use","id":"fixture-bash-tool-use-id","name":"Bash","input":{"command":"watch fixture build","description":"Watch the synthetic build"}}]}}
            {"uuid":"fixture-bash-result-row","parentUuid":"fixture-bash-call-row","type":"user","sourceToolAssistantUUID":"fixture-bash-call-row","toolUseResult":{"backgroundTaskId":"fixture-task-id","timedOutAfterMs":3000},"message":{"content":[{"type":"tool_result","tool_use_id":"fixture-bash-tool-use-id","content":"Command did not complete within its 3s timeout and was moved to the background (ID: fixture-task-id). Output is being written to: /fixture/task-output.log"}]}}
        "#}
        .to_string()
    }

    #[fixture]
    fn running_background_task() -> BackgroundTask {
        BackgroundTask {
            id: "fixture-task-id".to_string(),
            description: "Watch the synthetic build".to_string(),
            elapsed_seconds: 90,
            kind: BackgroundTaskKind::BackgroundTask,
            agent_type: None,
            output_path: Some(PathBuf::from("/fixture/task-output.log")),
        }
    }

    fn background_bash_messages() -> Vec<ChatItem> {
        vec![
            ChatItem::User {
                id: Some("fixture-prompt-row".to_owned()),
                rewind_id: Some("fixture-prompt-row".to_owned()),
                text: "Watch the fixture build.".to_string(),
                timestamp: None,
                from: None,
                queued_prompt_id: None,
            },
            ChatItem::ToolSummary {
                summary: "Bash ×1".to_string(),
                operations: vec![ToolOperation {
                    tool: "Bash".to_string(),
                    target: Some("watch fixture build".to_string()),
                    failed: false,
                    failure: None,
                }],
                timestamp: Some("2026-01-01T00:00:00+00:00".to_string()),
            },
        ]
    }

    fn timestamp(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value)
            .unwrap()
            .with_timezone(&Utc)
    }
}
