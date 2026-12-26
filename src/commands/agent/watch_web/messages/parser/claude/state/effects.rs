use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

use crate::commands::agent::peer_message::{
    is_answer_waiting_messages, task_notification_envelope,
};

use super::super::super::super::ToolFailure;
use super::super::super::{
    record_timestamp,
    tool_summary::{denied_tool_result, failed_tool_result},
};
use super::super::events::ClaudeEffect;
use super::super::questions::{append_questions, parse_question_answers, tool_use_result_answers};
use super::super::thinking;
use super::super::user_input::{content_blocks, slash_command_text, user_content, user_text};
use super::tool_results::tool_result_blocks;
use super::{ClaudeParserState, ToolUse};

impl ClaudeParserState {
    pub(super) fn record_effects(
        &mut self,
        record: &Value,
        task_notification: Option<&str>,
        now: DateTime<Utc>,
    ) -> Vec<ClaudeEffect> {
        if let Some(text) = task_notification {
            self.background_tasks.finish_notification(text);
        }

        let mut effects = Vec::new();
        let timestamp = record_timestamp(record);
        match record.get("type").and_then(Value::as_str) {
            _ if record
                .get("attachment")
                .and_then(|attachment| attachment.get("type"))
                .and_then(Value::as_str)
                == Some("queued_command") =>
            {
                if let Some(prompt) = record
                    .get("attachment")
                    .and_then(|attachment| attachment.get("prompt"))
                {
                    let (text, images) = user_content(Some(prompt));
                    // The request for replies shows nothing, so it must not split the tool group.
                    if (!text.is_empty() || !images.is_empty())
                        && !is_answer_waiting_messages(&text)
                    {
                        effects.push(ClaudeEffect::FlushTools);
                        effects.push(ClaudeEffect::Inbound {
                            record: classifier_record(record),
                            text: task_notification
                                .and_then(task_notification_display_text)
                                .unwrap_or(&text)
                                .to_owned(),
                            images,
                            use_user_marker: true,
                            simplify_slash_command: false,
                            id: record
                                .get("uuid")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            rewind_id: record
                                .get("uuid")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                        });
                    }
                }
            }
            Some("user") => {
                if let Some(message) = record.get("message") {
                    let tool_use_result = record
                        .get("toolUseResult")
                        .filter(|result| !result.is_null());
                    for block in tool_result_blocks(message) {
                        let Some(id) = block.get("tool_use_id").and_then(Value::as_str) else {
                            continue;
                        };
                        if self.question_uses.remove(id).is_some() {
                            let answers = match tool_use_result {
                                Some(result) => tool_use_result_answers(result),
                                None => block
                                    .get("content")
                                    .and_then(tool_result_text)
                                    .and_then(|text| parse_question_answers(&text)),
                            };
                            effects.push(ClaudeEffect::QuestionAnswers {
                                id: id.to_owned(),
                                answers: answers.unwrap_or_default(),
                            });
                        }
                        if let Some(index) =
                            self.tool_uses.iter().position(|tool_use| tool_use.id == id)
                        {
                            let tool_use = self.tool_uses.remove(index);
                            let output = block
                                .get("content")
                                .and_then(tool_result_text)
                                .or_else(|| tool_use_result.and_then(tool_result_text));
                            let failure = tool_result_failure(record, block, output.as_deref());
                            if tool_use.name == "SendUserFile" {
                                effects.push(ClaudeEffect::SendUserFile { tool_use, failure });
                            } else {
                                effects.push(ClaudeEffect::ToolAction {
                                    tool_assistant_uuid_id: tool_use.assistant_uuid_id,
                                    name: tool_use.name.clone(),
                                    input: tool_use.input.clone(),
                                    failure,
                                    started_at: tool_use.started_at,
                                });
                                self.background_tasks
                                    .complete_tool_use(&tool_use, record, block, now);
                            }
                        }
                    }
                    let (text, images) = user_content(message.get("content"));
                    if (!text.is_empty() || !images.is_empty())
                        && !is_answer_waiting_messages(&text)
                    {
                        effects.push(ClaudeEffect::FlushTools);
                        effects.push(ClaudeEffect::Inbound {
                            record: classifier_record(record),
                            text: task_notification
                                .and_then(task_notification_display_text)
                                .unwrap_or(&text)
                                .to_owned(),
                            images,
                            use_user_marker: true,
                            simplify_slash_command: true,
                            id: record
                                .get("uuid")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            rewind_id: record
                                .get("uuid")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                        });
                    }
                }
            }
            Some("system") => {
                effects.push(ClaudeEffect::FlushTools);
                effects.push(ClaudeEffect::Inbound {
                    record: classifier_record(record),
                    text: system_record_text(record),
                    images: Vec::new(),
                    use_user_marker: false,
                    simplify_slash_command: false,
                    id: None,
                    rewind_id: None,
                });
            }
            Some("assistant") => {
                if let Some(content) = record
                    .get("message")
                    .and_then(|message| message.get("content"))
                {
                    let mut assistant_text_count = 0;
                    for (block_index, block) in content_blocks(content).into_iter().enumerate() {
                        match block.get("type").and_then(Value::as_str) {
                            Some("thinking") => {
                                let Some(text) = block.get("thinking").and_then(Value::as_str)
                                else {
                                    continue;
                                };
                                if text.trim().is_empty() {
                                    continue;
                                }
                                let duration_ms =
                                    record.get("thinkingDurationMs").and_then(Value::as_u64);
                                let signature = block.get("signature").and_then(Value::as_str);
                                if signature.is_some_and(thinking::is_narration_signature) {
                                    effects.push(ClaudeEffect::Narration {
                                        text: text.to_owned(),
                                        duration_ms,
                                    });
                                } else {
                                    effects.push(ClaudeEffect::Thinking {
                                        text: text.to_owned(),
                                        duration_ms,
                                    });
                                }
                            }
                            Some("text") => {
                                if let Some(text) = block.get("text").and_then(Value::as_str) {
                                    effects.push(ClaudeEffect::FlushTools);
                                    let id =
                                        record.get("uuid").and_then(Value::as_str).map(|uuid| {
                                            if assistant_text_count == 0 {
                                                uuid.to_owned()
                                            } else {
                                                format!("{uuid}:{block_index}")
                                            }
                                        });
                                    if !text.trim().is_empty() {
                                        assistant_text_count += 1;
                                    }
                                    effects.push(ClaudeEffect::AssistantText {
                                        id,
                                        text: text.to_owned(),
                                    });
                                }
                            }
                            Some("tool_use") => {
                                let name = block
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default();
                                let input = block.get("input");
                                if name == "AskUserQuestion" {
                                    effects.push(ClaudeEffect::FlushTools);
                                    let mut questions = Vec::new();
                                    let id =
                                        block.get("id").and_then(Value::as_str).map(str::to_owned);
                                    append_questions(&mut questions, input);
                                    if let Some(id) = &id {
                                        self.question_uses.insert(
                                            id.clone(),
                                            record
                                                .get("uuid")
                                                .and_then(Value::as_str)
                                                .map(str::to_owned),
                                        );
                                    }
                                    effects.extend(questions.into_iter().map(|item| {
                                        ClaudeEffect::Question {
                                            id: id.clone(),
                                            item,
                                        }
                                    }));
                                } else if let Some(id) = block.get("id").and_then(Value::as_str) {
                                    self.background_tasks.stop(input, name);
                                    self.tool_uses.push(ToolUse {
                                        id: id.to_owned(),
                                        assistant_uuid: record
                                            .get("uuid")
                                            .and_then(Value::as_str)
                                            .map(str::to_owned),
                                        assistant_uuid_id: record
                                            .get("uuid")
                                            .and_then(Value::as_str)
                                            .and_then(|uuid| self.transcript_nodes.get(uuid))
                                            .map(|node| node.uuid_id),
                                        name: name.to_owned(),
                                        input: input.cloned(),
                                        started_at: timestamp,
                                    });
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
        effects
    }
}

fn task_notification_display_text(text: &str) -> Option<&str> {
    let envelope = task_notification_envelope(text)?;
    Some(
        if envelope
            .trailing_text
            .trim_start()
            .starts_with("<system-reminder>")
        {
            text
        } else {
            envelope.notification
        },
    )
}

fn system_record_text(record: &Value) -> String {
    let Some(content) = record
        .get("content")
        .and_then(Value::as_str)
        .filter(|content| !content.trim().is_empty())
    else {
        return record.get("message").map(user_text).unwrap_or_default();
    };
    // Slash command records would otherwise reach the screen as raw markup.
    content
        .starts_with("<command-name>")
        .then(|| slash_command_text(content))
        .flatten()
        .unwrap_or_else(|| content.to_owned())
}

fn classifier_record(record: &Value) -> Value {
    const FIELDS: &[&str] = &[
        "type",
        "origin",
        "sourceToolAssistantUUID",
        "toolUseResult",
        "isMeta",
        "isSidechain",
        "isCompactSummary",
        "subtype",
        "hookErrors",
        "preventedContinuation",
        "durationMs",
        "is_error",
        "isError",
        "failed",
        "blocked",
        "exit_code",
    ];
    let mut projected = Map::new();
    for field in FIELDS {
        if let Some(value) = record.get(*field) {
            projected.insert((*field).to_owned(), value.clone());
        }
    }
    if let Some(attachment) = record.get("attachment") {
        let mut projected_attachment = Map::new();
        for field in ["origin", "isMeta", "isSidechain", "isCompactSummary"] {
            if let Some(value) = attachment.get(field) {
                projected_attachment.insert(field.to_owned(), value.clone());
            }
        }
        if !projected_attachment.is_empty() {
            projected.insert("attachment".to_owned(), Value::Object(projected_attachment));
        }
    }
    Value::Object(projected)
}

fn tool_result_failure(record: &Value, block: &Value, output: Option<&str>) -> Option<ToolFailure> {
    let denial_kind = record.get("toolDenialKind");
    let interrupted = denial_kind
        .and_then(Value::as_str)
        .is_some_and(|kind| kind == "interrupted");
    let denied = denial_kind.is_some() && !interrupted;
    if denied {
        Some(denied_tool_result(
            denial_kind.and_then(Value::as_str),
            output,
        ))
    } else if interrupted || tool_result_failed(record, block) {
        Some(failed_tool_result(output, None))
    } else {
        None
    }
}

pub(in crate::commands::agent::watch_web::messages::parser::claude) fn tool_result_text(
    content: &Value,
) -> Option<String> {
    match content {
        Value::String(text) => Some(text.clone()),
        Value::Array(blocks) => Some(
            blocks
                .iter()
                .filter_map(|block| block.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => None,
    }
}

fn tool_result_failed(record: &Value, block: &Value) -> bool {
    [Some(block), record.get("toolUseResult")]
        .into_iter()
        .flatten()
        .any(|result| {
            ["is_error", "isError"]
                .into_iter()
                .any(|key| result.get(key).and_then(Value::as_bool) == Some(true))
        })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use indoc::indoc;
    use rstest::rstest;
    use serde_json::json;

    use super::tool_result_failure;
    use crate::commands::agent::watch_web::messages::{ChatItem, EventKind, ToolFailure};

    fn event(kind: EventKind, text: &str) -> ChatItem {
        ChatItem::Event {
            kind,
            text: text.to_owned(),
            failed: false,
            timestamp: None,
        }
    }

    #[rstest]
    #[case::informational_is_a_separate_row_from_the_compact_boundary(
        indoc! {r#"
            {"type":"system","subtype":"compact_boundary","content":"Fictional boundary body."}
            {"type":"system","subtype":"informational","tag":"compacted_while_away","content":"The fictional conversation was compacted while you were away."}
        "#},
        vec![
            event(EventKind::CompactBoundary, "Context compacted"),
            event(EventKind::System, "The fictional conversation was compacted while you were away."),
        ],
    )]
    #[case::scheduled_task_fire(
        r#"{"type":"system","subtype":"scheduled_task_fire","content":"Running the fictional scheduled task."}"#,
        vec![event(EventKind::System, "Running the fictional scheduled task.")],
    )]
    #[case::bridge_status(
        r#"{"type":"system","subtype":"bridge_status","content":"The fictional bridge is active."}"#,
        vec![event(EventKind::System, "The fictional bridge is active.")],
    )]
    #[case::local_command_output_is_a_hook_row(
        r#"{"type":"system","subtype":"local_command","content":"<local-command-stdout>Fictional output.\nSecond line.</local-command-stdout>"}"#,
        vec![event(EventKind::Hook, "Fictional output. Second line.")],
    )]
    #[case::local_command_invocation_hides_the_markup(
        r#"{"type":"system","subtype":"local_command","content":"<command-name>/inspect</command-name>\n<command-message>inspect</command-message>\n<command-args>fixture-argument</command-args>"}"#,
        vec![event(EventKind::System, "/inspect fixture-argument")],
    )]
    #[case::away_summary(
        r#"{"type":"system","subtype":"away_summary","content":"The fictional task finished."}"#,
        vec![event(EventKind::System, "recap: The fictional task finished.")],
    )]
    #[case::content_wins_over_the_message(
        r#"{"type":"system","subtype":"informational","content":"Fictional content body.","message":{"content":"Fictional message body."}}"#,
        vec![event(EventKind::System, "Fictional content body.")],
    )]
    #[case::blank_content_falls_back_to_the_message(
        r#"{"type":"system","subtype":"informational","content":"  ","message":{"content":"Fictional message body."}}"#,
        vec![event(EventKind::System, "Fictional message body.")],
    )]
    fn shows_the_body_of_system_records(#[case] transcript: &str, #[case] expected: Vec<ChatItem>) {
        assert_eq!(
            super::super::super::parse(Cursor::new(transcript), None, None, None).unwrap(),
            expected,
        );
    }

    #[rstest]
    #[case::interrupted(
        "interrupted",
        "[Tool call interrupted: the session ended before this call's result was recorded.]",
        ToolFailure::Failed {
            title: "Failed".to_owned(),
            reason: Some("[Tool call interrupted: the session ended before this call's result was recorded.]".to_owned()),
            output: Some("[Tool call interrupted: the session ended before this call's result was recorded.]".to_owned()),
        }
    )]
    #[case::permission_rule(
        "permission-rule",
        "Rejected from watch-web.",
        ToolFailure::Denied {
            title: "Denied by you".to_owned(),
            reason: None,
        }
    )]
    fn classifies_tool_denial_kinds(
        #[case] denial_kind: &str,
        #[case] output: &str,
        #[case] expected: ToolFailure,
    ) {
        let record = json!({
            "toolDenialKind": denial_kind,
            "message": {
                "content": [{
                    "type": "tool_result",
                    "content": output,
                }],
            },
        });
        let block = &record["message"]["content"][0];

        assert_eq!(
            tool_result_failure(&record, block, Some(output)),
            Some(expected),
        );
    }
}
