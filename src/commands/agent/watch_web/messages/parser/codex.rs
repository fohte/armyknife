use std::collections::HashMap;
use std::io::{self, BufRead};

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::super::ChatItem;
use super::super::ParentSession;
use super::super::Rest;
use super::super::RestPeriod;
use super::super::SkillSuggestion;
use super::super::parser::cards::TimedCard;
#[cfg(test)]
use super::super::parser::cards::cards_from_sources;
use super::super::parser::jsonl::JsonlLineBuffer;
use super::super::parser::{
    CodexToolSummaryRecord, codex_edited_file_paths, codex_tool_summary_record, record_timestamp,
};
use crate::commands::agent::store::PermissionRequestData;
#[cfg(test)]
use crate::commands::agent::store::{AgentTodo, WatchWebPeerOutMessage};

mod message_ids;
mod render;
mod rest;
mod tool_failure;

use self::message_ids::CodexMessageIds;
use self::rest::{ended_rest, sleep_rest, unanswered_rest};
use self::tool_failure::codex_tool_failure;
use super::tool_summary::failed_tool_result;

#[cfg(test)]
fn parse(reader: impl BufRead, parent: Option<&ParentSession>) -> std::io::Result<Vec<ChatItem>> {
    parse_with_skills(reader, parent, &[]).map(|(messages, _)| messages)
}

#[cfg(test)]
fn parse_with_skills(
    reader: impl BufRead,
    parent: Option<&ParentSession>,
    todos: &[AgentTodo],
) -> std::io::Result<(Vec<ChatItem>, Vec<SkillSuggestion>)> {
    let mut parser = CodexParserState::new();
    parser.append(reader)?;
    parser.render_with_todos(parent, todos)
}

#[derive(Clone, Default)]
pub(in crate::commands::agent::watch_web::messages) struct CodexParserState {
    events: Vec<TimedCodexEvent>,
    pending_tool_calls: Vec<PendingTool>,
    skills: Vec<SkillSuggestion>,
    lines: JsonlLineBuffer,
    current_turn_id: Option<String>,
}

#[derive(Clone)]
struct TimedCodexEvent {
    timestamp: Option<DateTime<Utc>>,
    effects: Vec<CodexEffect>,
}

#[derive(Clone)]
enum CodexEffect {
    AssistantMessage {
        text: CodexText,
        turn_id: Option<String>,
    },
    UserMessage {
        text: CodexText,
        timestamp: Option<DateTime<Utc>>,
        rewind_id: Option<String>,
    },
    Thinking {
        text: CodexText,
    },
    TurnFailed {
        reason: Option<CodexText>,
        timestamp: Option<DateTime<Utc>>,
    },
    ToolAction(CodexToolSummaryRecord),
    Rest {
        period: RestPeriod,
        since: Option<DateTime<Utc>>,
    },
    /// Ends the group of tool calls, so that the next turn's calls start a new one.
    FlushTools,
    EditedFiles(Vec<String>),
}

#[derive(Clone)]
enum CodexText {
    Plain(String),
    Compressed(Vec<u8>),
}

impl CodexText {
    fn new(text: String) -> io::Result<Self> {
        if text.len() < 256 {
            return Ok(Self::Plain(text));
        }
        let compressed = zstd::stream::encode_all(text.as_bytes(), 1)?;
        if compressed.len() < text.len() {
            Ok(Self::Compressed(compressed))
        } else {
            Ok(Self::Plain(text))
        }
    }

    fn decode(&self) -> io::Result<String> {
        match self {
            Self::Plain(text) => Ok(text.clone()),
            Self::Compressed(bytes) => {
                let bytes = zstd::stream::decode_all(bytes.as_slice())?;
                String::from_utf8(bytes)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
            }
        }
    }
}

impl CodexParserState {
    pub(in crate::commands::agent::watch_web::messages) fn new() -> Self {
        Self::default()
    }

    pub(in crate::commands::agent::watch_web::messages) fn append(
        &mut self,
        mut reader: impl BufRead,
    ) -> io::Result<()> {
        let mut lines = std::mem::take(&mut self.lines);
        let mut parser_error = None;
        let read_result = lines.read_from(&mut reader, |line| {
            if parser_error.is_none()
                && let Err(error) = self.process_line(line)
            {
                parser_error = Some(error);
            }
        });
        self.lines = lines;
        read_result?;
        parser_error.map_or(Ok(()), Err)
    }

    pub(in crate::commands::agent::watch_web::messages) fn transcript_timestamps_by_message_id(
        &self,
    ) -> io::Result<HashMap<String, DateTime<Utc>>> {
        let mut parser = self.clone();
        if let Ok(record) = serde_json::from_slice::<Value>(parser.lines.pending()) {
            parser.process_record(record)?;
        }
        let mut message_ids = CodexMessageIds::default();
        let mut timestamps = HashMap::new();
        for event in &parser.events {
            for effect in &event.effects {
                let CodexEffect::AssistantMessage { text, turn_id } = effect else {
                    continue;
                };
                if text.decode()?.trim().is_empty() {
                    continue;
                }
                if let (Some(id), Some(timestamp)) =
                    (message_ids.candidate(turn_id.as_deref()), event.timestamp)
                {
                    timestamps.insert(id, timestamp);
                }
                message_ids.record(turn_id.as_deref());
            }
        }
        Ok(timestamps)
    }

    #[cfg(test)]
    fn render(
        &self,
        parent: Option<&ParentSession>,
    ) -> io::Result<(Vec<ChatItem>, Vec<SkillSuggestion>)> {
        self.render_with_todos(parent, &[])
    }

    #[cfg(test)]
    fn render_with_todos(
        &self,
        parent: Option<&ParentSession>,
        todos: &[AgentTodo],
    ) -> io::Result<(Vec<ChatItem>, Vec<SkillSuggestion>)> {
        self.render_with_todos_and_peer_out_messages(parent, todos, &[])
    }

    #[cfg(test)]
    pub(in crate::commands::agent::watch_web::messages) fn render_with_todos_and_peer_out_messages(
        &self,
        parent: Option<&ParentSession>,
        todos: &[AgentTodo],
        peer_out_messages: &[WatchWebPeerOutMessage],
    ) -> io::Result<(Vec<ChatItem>, Vec<SkillSuggestion>)> {
        let cards = cards_from_sources(&[], todos, peer_out_messages, &[]);
        self.render_with_placement_cards(parent, &cards, None)
    }

    pub(in crate::commands::agent::watch_web::messages) fn render_with_placement_cards(
        &self,
        parent: Option<&ParentSession>,
        cards: &[TimedCard],
        pending_permission: Option<&PermissionRequestData>,
    ) -> io::Result<(Vec<ChatItem>, Vec<SkillSuggestion>)> {
        if self.lines.pending().is_empty() {
            return self.render_events(parent, cards, pending_permission);
        }
        let mut parser = self.clone();
        let mut lines = std::mem::take(&mut parser.lines);
        let mut parser_error = None;
        lines.feed(b"\n", |line| {
            if parser_error.is_none()
                && let Err(error) = parser.process_line(line)
            {
                parser_error = Some(error);
            }
        });
        parser.lines = lines;
        if let Some(error) = parser_error {
            return Err(error);
        }
        parser.render_events(parent, cards, pending_permission)
    }

    fn process_line(&mut self, line: &[u8]) -> io::Result<()> {
        if let Ok(line) = std::str::from_utf8(line)
            && let Ok(record) = serde_json::from_str(line)
        {
            self.process_record(record)?;
        }
        Ok(())
    }

    fn process_record(&mut self, record: Value) -> io::Result<()> {
        super::skill_suggestions::capture_codex_listing(&record, &mut self.skills);
        let timestamp = record_timestamp(&record);
        let mut effects = Vec::new();
        let record_type = record.get("type").and_then(Value::as_str);
        if record_type == Some("turn_context") {
            self.current_turn_id = record
                .pointer("/payload/turn_id")
                .or_else(|| record.get("turn_id"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            if self.cut_off_earlier_rests() {
                effects.push(CodexEffect::FlushTools);
            }
        }
        let payload = match record_type {
            Some("response_item") | Some("event_msg") => record.get("payload"),
            _ => None,
        };
        if let Some(payload) = payload {
            if record_type == Some("response_item") {
                let item_type = payload.get("type").and_then(Value::as_str);
                match item_type {
                    Some("message") => {
                        let role = payload.get("role").and_then(Value::as_str);
                        // User role records can include injected instructions; UserMessage is the visible source.
                        if role == Some("assistant") {
                            let text = content_text(payload.get("content"));
                            if !text.is_empty() {
                                effects.push(CodexEffect::AssistantMessage {
                                    text: CodexText::new(text)?,
                                    turn_id: self.current_turn_id.clone(),
                                });
                            }
                        }
                    }
                    Some("reasoning") => {
                        if let Some(text) = reasoning_summary_text(payload) {
                            effects.push(CodexEffect::Thinking {
                                text: CodexText::new(text)?,
                            });
                        }
                    }
                    Some("custom_tool_call") | Some("function_call") => {
                        let name = payload
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        let input = parse_tool_input(
                            payload.get("input").or_else(|| payload.get("arguments")),
                        );
                        if let Some(call_id) = payload.get("call_id").and_then(Value::as_str) {
                            let namespace = payload.get("namespace").and_then(Value::as_str);
                            let rest = (namespace == Some("clock") && name == "sleep")
                                .then(|| sleep_rest(timestamp, input.as_ref()))
                                .flatten();
                            self.pending_tool_calls.push(PendingTool {
                                turn_id: self.current_turn_id.clone(),
                                rest,
                                call_id: call_id.to_owned(),
                                name: name.to_owned(),
                                input,
                                started_at: timestamp,
                                event_index: self.events.len(),
                            });
                        } else {
                            effects.push(CodexEffect::ToolAction(codex_tool_summary_record(
                                name,
                                input.as_ref(),
                                None,
                            )));
                        }
                    }
                    Some("custom_tool_call_output") | Some("function_call_output") => {
                        if let Some(call_id) = payload.get("call_id").and_then(Value::as_str)
                            && let Some(index) = self
                                .pending_tool_calls
                                .iter()
                                .position(|pending| pending.call_id == call_id)
                        {
                            let completed = self.pending_tool_calls.remove(index);
                            let rest = completed
                                .rest
                                .as_ref()
                                .and_then(|rest| ended_rest(rest, payload, timestamp));
                            effects.push(match rest {
                                Some(period) => CodexEffect::Rest {
                                    period,
                                    since: completed.started_at,
                                },
                                None => CodexEffect::ToolAction(
                                    codex_tool_summary_record(
                                        &completed.name,
                                        completed.input.as_ref(),
                                        codex_tool_failure(payload),
                                    )
                                    .with_started_at(completed.started_at),
                                ),
                            });
                        }
                    }
                    Some("fileChange") => {
                        if self.pending_tool_calls.is_empty() {
                            effects.push(CodexEffect::ToolAction(codex_tool_summary_record(
                                "edit_file",
                                Some(payload),
                                codex_tool_failure(payload),
                            )));
                        } else {
                            effects.push(CodexEffect::EditedFiles(codex_edited_file_paths(
                                "edit_file",
                                Some(payload),
                            )));
                        }
                    }
                    _ => {}
                }
            } else if matches!(
                payload.get("type").and_then(Value::as_str),
                Some("task_complete" | "turn_aborted")
            ) {
                let is_task_complete =
                    payload.get("type").and_then(Value::as_str) == Some("task_complete");
                let (failed_task_complete, failure_reason) = if is_task_complete {
                    let message = payload.get("message").and_then(Value::as_str);
                    let has_error_info = payload
                        .get("codex_error_info")
                        .is_some_and(|error_info| !error_info.is_null());
                    let failed = message.is_some() || has_error_info;
                    let reason = if failed {
                        message
                            .filter(|message| !message.trim().is_empty())
                            .map(|message| CodexText::new(message.to_owned()))
                            .transpose()?
                    } else {
                        None
                    };
                    (failed, reason)
                } else {
                    (false, None)
                };
                // Missing tool outputs must not suppress actions from the next turn.
                let failed = !is_task_complete || failed_task_complete;
                for pending in self.pending_tool_calls.drain(..) {
                    if let Some(rest) = &pending.rest {
                        effects.push(CodexEffect::Rest {
                            period: unanswered_rest(rest, timestamp.filter(|_| !is_task_complete)),
                            since: pending.started_at,
                        });
                        continue;
                    }
                    effects.push(CodexEffect::ToolAction(
                        codex_tool_summary_record(
                            &pending.name,
                            pending.input.as_ref(),
                            failed.then(|| failed_tool_result(None, None)),
                        )
                        .with_started_at(pending.started_at),
                    ));
                }
                if failed_task_complete {
                    effects.push(CodexEffect::TurnFailed {
                        reason: failure_reason,
                        timestamp,
                    });
                }
            } else if payload.get("type").and_then(Value::as_str) == Some("item_completed")
                && let Some(item) = payload.get("item")
            {
                // AgentMessage repeats the assistant response_item and would duplicate its bubble.
                match item.get("type").and_then(Value::as_str) {
                    Some("UserMessage") => {
                        if let Some(text) = item.get("content").and_then(value_text) {
                            effects.push(CodexEffect::UserMessage {
                                text: CodexText::new(text)?,
                                timestamp,
                                rewind_id: self.current_turn_id.clone(),
                            });
                        }
                    }
                    Some("CommandExecution") | Some("commandExecution") => {
                        // CommandExecution can describe work performed by an open custom call.
                        if self.pending_tool_calls.is_empty() {
                            effects.push(CodexEffect::ToolAction(codex_tool_summary_record(
                                item.get("type").and_then(Value::as_str).unwrap_or_default(),
                                Some(item),
                                codex_tool_failure(item),
                            )));
                        }
                    }
                    Some("FileChange") | Some("McpToolCall") | Some("fileChange")
                    | Some("mcpToolCall") => {
                        let item_type =
                            item.get("type").and_then(Value::as_str).unwrap_or_default();
                        if self.pending_tool_calls.is_empty() {
                            effects.push(CodexEffect::ToolAction(codex_tool_summary_record(
                                item_type,
                                Some(item),
                                codex_tool_failure(item),
                            )));
                        } else {
                            effects.push(CodexEffect::EditedFiles(codex_edited_file_paths(
                                item_type,
                                Some(item),
                            )));
                        }
                    }
                    _ => {}
                }
            }
        }
        self.events.push(TimedCodexEvent { timestamp, effects });
        Ok(())
    }
}

#[derive(Clone)]
struct PendingTool {
    call_id: String,
    name: String,
    input: Option<Value>,
    started_at: Option<DateTime<Utc>>,
    turn_id: Option<String>,
    /// Set for a `clock.sleep` call whose period can be read.
    rest: Option<Rest>,
    /// Index in `events` of the record that made the call.
    event_index: usize,
}

fn reasoning_summary_text(item: &Value) -> Option<String> {
    let summary = item.get("summary")?.as_array()?;
    let text = summary
        .iter()
        .filter(|entry| entry.get("type").and_then(Value::as_str) == Some("summary_text"))
        .filter_map(|entry| entry.get("text").and_then(Value::as_str))
        .filter(|text| !text.trim().is_empty())
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n");
    (!text.is_empty()).then_some(text)
}

fn content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|block| {
                let kind = block.get("type").and_then(Value::as_str)?;
                matches!(kind, "input_text" | "output_text" | "text")
                    .then(|| block.get("text").and_then(Value::as_str))
                    .flatten()
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Some(value) => value_text(value).unwrap_or_default(),
        None => String::new(),
    }
}

fn value_text(value: &Value) -> Option<String> {
    match value {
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

fn parse_tool_input(input: Option<&Value>) -> Option<Value> {
    match input {
        Some(Value::String(raw)) => match serde_json::from_str(raw) {
            Ok(Value::Object(value)) => Some(Value::Object(value)),
            _ => Some(Value::String(raw.clone())),
        },
        Some(value) => Some(value.clone()),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use chrono::{DateTime, Utc};
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use serde_json::json;

    use super::super::cards::cards_from_sources;
    use super::{CodexParserState, parse, parse_with_skills};
    use crate::commands::agent::store::{
        AgentTodo, PermissionRequestData, TodoResolution, WatchWebActionEventKind,
        WatchWebQueuedAttachment, WatchWebQueuedPrompt,
    };
    use crate::commands::agent::watch_web::messages::{
        ChatItem, EventKind, ParentSession, PeerDirection, Rest, SkillSuggestion, ToolFailure,
        ToolGroupItem, ToolOperation, UserContentPart, queued_prompt,
    };

    #[rstest]
    fn assistant_texts_get_distinct_ordinals_within_a_turn() {
        let transcript = indoc! {r#"
            {"type":"turn_context","payload":{"turn_id":"fixture-turn"}}
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"A fictional request."}}}
            {"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"First fictional response."}]}}
            {"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Second fictional response."}]}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![
                ChatItem::User {
                    id: Some("fixture-turn:0".to_owned()),
                    text: "A fictional request.".to_owned(),
                    rewind_id: Some("fixture-turn".to_owned()),
                    queued_prompt_id: None,
                    timestamp: None,
                    from: None,
                },
                ChatItem::Assistant {
                    id: Some("fixture-turn:1".to_owned()),
                    text: "First fictional response.".to_owned(),
                    timestamp: None,
                },
                ChatItem::Assistant {
                    id: Some("fixture-turn:2".to_owned()),
                    text: "Second fictional response.".to_owned(),
                    timestamp: None,
                },
            ],
        );
    }

    #[test]
    fn groups_codex_reasoning_summary_with_the_following_tool_call() {
        let transcript = indoc! {r#"
            {"type":"response_item","timestamp":"2026-06-01T12:00:00Z","payload":{"type":"reasoning","summary":[{"type":"summary_text","text":"Review the fictional request."}]}}
            {"type":"response_item","timestamp":"2026-06-01T12:01:00Z","payload":{"type":"custom_tool_call","name":"Read","input":{"file_path":"src/fixture.rs"}}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::ToolSummaryWithThinking {
                summary: "Thought ×1 · Read ×1".to_string(),
                operations: vec![ToolOperation {
                    tool: "Read".to_string(),
                    target: Some("src/fixture.rs".to_string()),
                    failed: false,
                    failure: None,
                }],
                items: vec![
                    ToolGroupItem::Thinking {
                        text: "Review the fictional request.".to_string(),
                        thinking_duration_ms: None,
                    },
                    ToolGroupItem::ToolUse {
                        tool: "Read".to_string(),
                        target: Some("src/fixture.rs".to_string()),
                        failed: false,
                        failure: None,
                    },
                ],
                timestamp: Some("2026-06-01T12:00:00+00:00".to_string()),
            }],
        );
    }

    #[test]
    fn omits_empty_codex_reasoning_summaries() {
        let transcript = indoc! {r#"
            {"type":"response_item","payload":{"type":"reasoning","summary":[]}}
            {"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Fixture response."}]}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::Assistant {
                id: None,
                text: "Fixture response.".to_string(),
                timestamp: None,
            }],
        );
    }

    #[test]
    fn permission_request_matches_codex_call_name_and_json_input() {
        let transcript = concat!(
            r#"{"type":"response_item","payload":{"type":"function_call","call_id":"call-one","name":"Bash","arguments":"{\"command\":\"run fixture\"}"}}"#,
            "\n",
            r#"{"type":"response_item","payload":{"type":"function_call","call_id":"call-two","name":"Bash","arguments":"{\"command\":\"different fixture\"}"}}"#,
        );
        let mut parser = CodexParserState::new();
        parser.append(Cursor::new(transcript)).unwrap();
        let permission = PermissionRequestData {
            tool_name: Some("Bash".to_string()),
            tool_input: json!({"command": "run fixture"}),
            pending: true,
            requested_at: None,
        };
        let cards = cards_from_sources(&[], &[], &[], &[]);

        assert_eq!(
            parser
                .render_with_placement_cards(None, &cards, Some(&permission))
                .unwrap()
                .0,
            vec![ChatItem::Permission {
                request_id: None,
                tool: "Bash".to_string(),
                description: String::new(),
                command: Some("run fixture".to_string()),
            }],
        );
    }

    #[fixture]
    fn todo() -> AgentTodo {
        AgentTodo {
            session_id: "fixture-session".to_string(),
            seq: 1,
            title: "Review the fictional report".to_string(),
            detail: None,
            folded: false,
            added_folded: false,
            created_at: DateTime::parse_from_rfc3339("2026-06-01T12:03:00Z")
                .unwrap()
                .with_timezone(&Utc),
            completed_at: Some(
                DateTime::parse_from_rfc3339("2026-06-01T12:04:00Z")
                    .unwrap()
                    .with_timezone(&Utc),
            ),
            resolution: Some(TodoResolution::Completed),
            withdrawal_reason: None,
            comment: Some("The sample is ready.".to_string()),
        }
    }

    #[rstest]
    #[case::partial_tool_call_is_completed_after_append(
        indoc! {r#"
            {"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Before the tool."}]}}
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-
        "#},
        indoc! {r#"
            call","name":"exec","input":{"command":"echo fixture"}}}
            {"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"fixture-call","output":{"exit_code":0}}}
            {"type":"event_msg","payload":{"type":"task_complete"}}
            {"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"After the tool."}]}}
        "#},
        indoc! {r#"
            {"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Before the tool."}]}}
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-call","name":"exec","input":{"command":"echo fixture"}}}
            {"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"fixture-call","output":{"exit_code":0}}}
            {"type":"event_msg","payload":{"type":"task_complete"}}
            {"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"After the tool."}]}}
        "#}
    )]
    #[case::eof_keeps_pending_tools_and_latest_skill_listing(
        indoc! {r#"
            {"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","input":{"command":"echo fixture"}}}
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-call","name":"exec","input":{"command":"echo pending"}}}
            {"type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"<skills_instructions>\n## Skills\n### Available skills\n- fixture-skill: A fixture skill.\n</skills_instructions>"}]}}
        "#},
        "",
        indoc! {r#"
            {"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","input":{"command":"echo fixture"}}}
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-call","name":"exec","input":{"command":"echo pending"}}}
            {"type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"<skills_instructions>\n## Skills\n### Available skills\n- fixture-skill: A fixture skill.\n</skills_instructions>"}]}}
        "#}
    )]
    fn incremental_parse_matches_full_parse(
        #[case] prefix: &str,
        #[case] suffix: &str,
        #[case] full_transcript: &str,
    ) {
        let prefix = prefix.trim_end_matches('\n');
        let suffix = suffix.trim_end_matches('\n');
        let full_transcript = full_transcript.trim_end_matches('\n');
        let mut parser = CodexParserState::new();
        parser.append(Cursor::new(prefix)).unwrap();
        parser.append(Cursor::new(suffix)).unwrap();

        assert_eq!(
            parser.render(None).unwrap(),
            parse_with_skills(Cursor::new(full_transcript), None, &[]).unwrap(),
        );
    }

    #[test]
    fn incremental_appends_keep_codex_message_ids_equal_to_a_full_parse() {
        let prefix = indoc! {r#"
            {"type":"turn_context","payload":{"turn_id":"fixture-turn"}}
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"A fictional request."}}}
        "#};
        let suffix = indoc! {r#"
            {"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"First fictional response."}]}}
            {"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Second fictional response."}]}}
        "#};
        let transcript = format!("{prefix}{suffix}");
        let mut parser = CodexParserState::new();
        parser.append(Cursor::new(prefix)).unwrap();
        parser.append(Cursor::new(suffix)).unwrap();
        let expected = (
            vec![
                ChatItem::User {
                    id: Some("fixture-turn:0".to_owned()),
                    text: "A fictional request.".to_owned(),
                    rewind_id: Some("fixture-turn".to_owned()),
                    queued_prompt_id: None,
                    timestamp: None,
                    from: None,
                },
                ChatItem::Assistant {
                    id: Some("fixture-turn:1".to_owned()),
                    text: "First fictional response.".to_owned(),
                    timestamp: None,
                },
                ChatItem::Assistant {
                    id: Some("fixture-turn:2".to_owned()),
                    text: "Second fictional response.".to_owned(),
                    timestamp: None,
                },
            ],
            Vec::new(),
        );

        assert_eq!(
            (
                parser.render(None).unwrap(),
                parse_with_skills(Cursor::new(transcript), None, &[]).unwrap()
            ),
            (expected.clone(), expected),
        );
    }

    #[test]
    fn large_message_text_preserves_the_conversation_output() {
        let text = "A fictional transcript paragraph with repeated details. ".repeat(16);
        let record = json!({
            "type": "response_item",
            "timestamp": "2026-06-01T12:00:00Z",
            "payload": {
                "type": "message",
                "role": "assistant",
                "content": [{ "type": "output_text", "text": text.clone() }],
            },
        });
        let transcript = format!("{record}\n");
        let mut parser = CodexParserState::new();
        parser.append(Cursor::new(transcript.as_bytes())).unwrap();

        let output = parser.render(None).unwrap();
        assert_eq!(
            output,
            (
                vec![ChatItem::Assistant {
                    id: None,
                    text,
                    timestamp: Some("2026-06-01T12:00:00+00:00".to_owned())
                }],
                Vec::new()
            )
        );
    }

    #[test]
    fn user_message_carries_its_turn_id_for_rewind() {
        let transcript = indoc! {r#"
            {"type":"turn_context","payload":{"turn_id":"fixture-turn-id"}}
            {"type":"event_msg","timestamp":"2026-06-01T12:05:00Z","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"Selected request."}}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::User {
                id: Some("fixture-turn-id:0".to_owned()),
                rewind_id: Some("fixture-turn-id".to_owned()),
                text: "Selected request.".to_string(),
                timestamp: Some("2026-06-01T12:05:00+00:00".to_string()),
                from: None,
                queued_prompt_id: None,
            }],
        );
    }

    #[rstest]
    fn codex_parser_state_renders_updated_todos_without_new_transcript_bytes(todo: AgentTodo) {
        let transcript = indoc! {r#"
            {"type":"response_item","timestamp":"2026-06-01T12:00:00Z","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Before the todo."}]}}
            {"type":"event_msg","timestamp":"2026-06-01T12:05:00Z","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"After the todo."}}}
        "#};
        let todos = [todo];
        let mut parser = CodexParserState::new();
        parser.append(Cursor::new(transcript)).unwrap();

        assert_eq!(
            (
                parser.render_with_todos(None, &[]).unwrap(),
                parser.render_with_todos(None, &todos).unwrap(),
            ),
            (
                (
                    vec![
                        ChatItem::Assistant {
                            id: None,
                            text: "Before the todo.".to_string(),
                            timestamp: Some("2026-06-01T12:00:00+00:00".to_string()),
                        },
                        ChatItem::User {
                            id: None,
                            rewind_id: None,
                            text: "After the todo.".to_string(),
                            timestamp: Some("2026-06-01T12:05:00+00:00".to_string()),
                            from: None,
                            queued_prompt_id: None,
                        },
                    ],
                    Vec::new(),
                ),
                (
                    vec![
                        ChatItem::Assistant {
                            id: None,
                            text: "Before the todo.".to_string(),
                            timestamp: Some("2026-06-01T12:00:00+00:00".to_string()),
                        },
                        ChatItem::Todo {
                            seq: 1,
                            title: "Review the fictional report".to_string(),
                            detail: None,
                            folded: false,
                            added_folded: false,
                            completed: true,
                            resolution: Some(TodoResolution::Completed),
                            session_ended_at: None,
                            comment: Some("The sample is ready.".to_string()),
                        },
                        ChatItem::User {
                            id: None,
                            rewind_id: None,
                            text: "After the todo.".to_string(),
                            timestamp: Some("2026-06-01T12:05:00+00:00".to_string()),
                            from: None,
                            queued_prompt_id: None,
                        },
                    ],
                    Vec::new(),
                ),
            ),
        );
    }

    #[test]
    fn codex_parser_uses_the_current_parent_title_when_rendering() {
        let transcript = indoc! {r#"
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"Text","text":"<peer-message>\n- From session_id: fixture-parent-id\n\nPlease keep the summary brief.\n</peer-message>"}]}}}
        "#};
        let first_parent = ParentSession {
            session_id: "fixture-parent-id".to_string(),
            title: "First parent title".to_string(),
        };
        let updated_parent = ParentSession {
            session_id: "fixture-parent-id".to_string(),
            title: "Updated parent title".to_string(),
        };
        let mut parser = CodexParserState::new();
        parser.append(Cursor::new(transcript)).unwrap();

        assert_eq!(
            (
                parser.render(Some(&first_parent)).unwrap(),
                parser.render(Some(&updated_parent)).unwrap(),
            ),
            (
                (
                    vec![ChatItem::Peer {
                        direction: PeerDirection::From,
                        session_id: "fixture-parent-id".to_string(),
                        session_title: Some("First parent title".to_string()),
                        failed: false,
                        content: vec![UserContentPart::Text {
                            text: "Please keep the summary brief.".to_string(),
                        }],
                        timestamp: None,
                    }],
                    Vec::new(),
                ),
                (
                    vec![ChatItem::Peer {
                        direction: PeerDirection::From,
                        session_id: "fixture-parent-id".to_string(),
                        session_title: Some("Updated parent title".to_string()),
                        failed: false,
                        content: vec![UserContentPart::Text {
                            text: "Please keep the summary brief.".to_string(),
                        }],
                        timestamp: None,
                    }],
                    Vec::new(),
                ),
            ),
        );
    }

    #[test]
    fn codex_peer_message_preserves_its_transport_notice_suffix() {
        let transcript = indoc! {r#"
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"<peer-message>\n- From session_id: fixture-peer-id\n\nFictional request.\n\nThis came from another Claude session — synthetic transport notice.\n</peer-message>"}}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::Peer {
                direction: PeerDirection::From,
                session_id: "fixture-peer-id".to_string(),
                session_title: None,
                content: vec![UserContentPart::Text {
                    text: indoc! {"
                        Fictional request.

                        This came from another Claude session — synthetic transport notice."}
                    .to_string(),
                }],
                timestamp: None,
                failed: false,
            }],
        );
    }

    #[rstest]
    #[case::generated_context_is_hidden(
        indoc! {r#"
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"Please inspect this fictional issue.\n\n<session-context>\n- Working directory: /fictional/project\n- Branch: fixture/branch\n- Base: origin/main\n- Parent working directory: /fictional\n</session-context>"}}}
        "#},
        vec![ChatItem::User {
            id: None,
            rewind_id: None,
            text: "Please inspect this fictional issue.".to_string(),
            timestamp: None,
            from: None,
            queued_prompt_id: None,
        }],
    )]
    #[case::tagged_initial_prompt_keeps_rewind_control(
        indoc! {r#"
            {"type":"turn_context","payload":{"turn_id":"fixture-turn-id"}}
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"<task>Review the fictional change.</task>\n\n<session-context>\n- Working directory: /fictional/project\n- Parent working directory: /fictional\n</session-context>"}}}
        "#},
        vec![ChatItem::User {
            id: Some("fixture-turn-id:0".to_owned()),
            rewind_id: Some("fixture-turn-id".to_owned()),
            text: "<task>Review the fictional change.</task>".to_string(),
            timestamp: None,
            from: None,
            queued_prompt_id: None,
        }],
    )]
    #[case::leading_user_context_does_not_expose_generated_context(
        indoc! {r#"
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"<session-context>\nUser-authored note.\n</session-context>\n\n<session-context>\n- Working directory: /fictional/project\n- Parent working directory: /fictional\n</session-context>"}}}
        "#},
        vec![ChatItem::User {
            id: None,
            rewind_id: None,
            text: indoc! {"
                <session-context>
                User-authored note.
                </session-context>"}
            .to_string(),
            timestamp: None,
            from: None,
            queued_prompt_id: None,
        }],
    )]
    #[case::user_context_before_generated_context_remains_visible(
        indoc! {r#"
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"<session-context>\nUser-authored note.\n</session-context>\n\nPlease inspect this fictional issue.\n\n<session-context>\n- Working directory: /fictional/project\n- Parent working directory: /fictional\n</session-context>"}}}
        "#},
        vec![ChatItem::User {
            id: None,
            rewind_id: None,
            text: indoc! {"
                <session-context>
                User-authored note.
                </session-context>

                Please inspect this fictional issue."}
            .to_string(),
            timestamp: None,
            from: None,
            queued_prompt_id: None,
        }],
    )]
    #[case::peer_context_remains_visible(
        indoc! {r#"
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"<peer-message>\n- From session_id: fixture-peer-id\n\nFictional request.\n\n<session-context>\n- Working directory: /fictional/peer\n</session-context>\n</peer-message>"}}}
        "#},
        vec![ChatItem::Peer {
            direction: PeerDirection::From,
            session_id: "fixture-peer-id".to_string(),
            session_title: None,
            content: vec![UserContentPart::Text {
                text: indoc! {"
                    Fictional request.

                    <session-context>
                    - Working directory: /fictional/peer
                    </session-context>"}
                .to_string(),
            }],
            timestamp: None,
            failed: false,
        }],
    )]
    #[case::later_user_context_remains_visible(
        indoc! {r#"
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"Earlier fictional prompt."}}}
            {"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Fictional response."}]}}
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"Keep this later context.\n\n<session-context>\n- Working directory: /fictional/project\n- Parent working directory: /fictional\n</session-context>"}}}
        "#},
        vec![
            ChatItem::User {
                id: None,
                rewind_id: None,
                text: "Earlier fictional prompt.".to_string(),
                timestamp: None,
                from: None,
                queued_prompt_id: None,
            },
            ChatItem::Assistant {
                id: None,
                text: "Fictional response.".to_string(),
                timestamp: None,
            },
            ChatItem::User {
                id: None,
                rewind_id: None,
                text: indoc! {"
                    Keep this later context.

                    <session-context>
                    - Working directory: /fictional/project
                    - Parent working directory: /fictional
                    </session-context>"}
                .to_string(),
                timestamp: None,
                from: None,
                queued_prompt_id: None,
            },
        ],
    )]
    fn codex_context_filtering_preserves_user_and_peer_content(
        #[case] transcript: &str,
        #[case] expected: Vec<ChatItem>,
    ) {
        assert_eq!(parse(Cursor::new(transcript), None).unwrap(), expected);
    }

    #[test]
    fn parses_the_latest_injected_skill_listing() {
        let transcript = indoc! {r###"
            {"type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"<skills_instructions>\n## Skills\n### Available skills\n- old-tool: Old description.\n</skills_instructions>"}]}}
            {"type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"<skills_instructions>\n## Skills\n### Available skills\n- design-flow: Help shape a design.\n  location: /fixture/path\n- debug-flow: Investigate a failure.\n</skills_instructions>"}]}}
            {"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"## Skills\n### Available skills\n- nonexistent-tool: Quoted by the user."}]}}
        "###};

        assert_eq!(
            parse_with_skills(Cursor::new(transcript), None, &[]).unwrap(),
            (
                Vec::new(),
                vec![
                    SkillSuggestion {
                        name: "design-flow".to_string(),
                        description: "Help shape a design.".to_string(),
                    },
                    SkillSuggestion {
                        name: "debug-flow".to_string(),
                        description: "Investigate a failure.".to_string(),
                    },
                ],
            ),
        );
    }

    #[rstest]
    fn places_completed_todos_at_their_creation_time(todo: AgentTodo) {
        let transcript = indoc! {r#"
            {"type":"response_item","timestamp":"2026-06-01T12:00:00Z","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"before"}]}}
            {"type":"event_msg","timestamp":"2026-06-01T12:05:00Z","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"after"}}}
        "#};
        assert_eq!(
            parse_with_skills(Cursor::new(transcript), None, &[todo]).unwrap(),
            (
                vec![
                    ChatItem::Assistant {
                        id: None,
                        text: "before".to_string(),
                        timestamp: Some("2026-06-01T12:00:00+00:00".to_string()),
                    },
                    ChatItem::Todo {
                        seq: 1,
                        title: "Review the fictional report".to_string(),
                        detail: None,
                        folded: false,
                        added_folded: false,
                        completed: true,
                        resolution: Some(TodoResolution::Completed),
                        session_ended_at: None,
                        comment: Some("The sample is ready.".to_string()),
                    },
                    ChatItem::User {
                        id: None,
                        rewind_id: None,
                        text: "after".to_string(),
                        timestamp: Some("2026-06-01T12:05:00+00:00".to_string()),
                        from: None,
                        queued_prompt_id: None,
                    },
                ],
                Vec::new(),
            ),
        );
    }

    #[rstest]
    fn appends_pending_todos_after_the_transcript_in_creation_order(mut todo: AgentTodo) {
        let transcript = indoc! {r#"
            {"type":"response_item","timestamp":"2026-06-01T12:00:00Z","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"before"}]}}
            {"type":"event_msg","timestamp":"2026-06-01T12:05:00Z","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"after"}}}
        "#};
        todo.completed_at = None;
        todo.resolution = None;
        todo.comment = None;
        let mut earlier_todo = todo.clone();
        earlier_todo.seq = 2;
        earlier_todo.title = "Review the fictional checklist".to_string();
        earlier_todo.created_at = DateTime::parse_from_rfc3339("2026-06-01T12:02:00Z")
            .unwrap()
            .with_timezone(&Utc);

        assert_eq!(
            parse_with_skills(Cursor::new(transcript), None, &[todo, earlier_todo]).unwrap(),
            (
                vec![
                    ChatItem::Assistant {
                        id: None,
                        text: "before".to_string(),
                        timestamp: Some("2026-06-01T12:00:00+00:00".to_string()),
                    },
                    ChatItem::User {
                        id: None,
                        rewind_id: None,
                        text: "after".to_string(),
                        timestamp: Some("2026-06-01T12:05:00+00:00".to_string()),
                        from: None,
                        queued_prompt_id: None,
                    },
                    ChatItem::Todo {
                        seq: 2,
                        title: "Review the fictional checklist".to_string(),
                        detail: None,
                        folded: false,
                        added_folded: false,
                        completed: false,
                        resolution: None,
                        session_ended_at: None,
                        comment: None,
                    },
                    ChatItem::Todo {
                        seq: 1,
                        title: "Review the fictional report".to_string(),
                        detail: None,
                        folded: false,
                        added_folded: false,
                        completed: false,
                        resolution: None,
                        session_ended_at: None,
                        comment: None,
                    },
                ],
                Vec::new(),
            ),
        );
    }

    #[rstest]
    #[case::completion("armyknife-todo-completed", "Fixture action text.")]
    #[case::rejection("armyknife-todo-rejected", "Fixture rejection text.")]
    fn keeps_unrecorded_tagged_todo_messages_as_user_content(
        #[case] tag: &str,
        #[case] body: &str,
    ) {
        let queued_prompt_marker =
            "<!-- armyknife-queued-prompt-id:armyknife-action:fixture-message-gold -->";
        let content = format!("<{tag}>{body}</{tag}>\n{queued_prompt_marker}");
        let transcript = serde_json::json!({
            "type": "event_msg",
            "timestamp": "2026-06-01T12:05:00Z",
            "payload": {
                "type": "item_completed",
                "item": {"type": "UserMessage", "content": content.clone()},
            },
        })
        .to_string();

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::User {
                id: None,
                rewind_id: None,
                text: format!("<{tag}>{body}</{tag}>\n{queued_prompt_marker}"),
                queued_prompt_id: None,
                timestamp: Some("2026-06-01T12:05:00+00:00".to_string()),
                from: None,
            }],
        );
    }

    #[test]
    fn keeps_user_text_with_a_vibe_tag_as_a_user_message() {
        let transcript = indoc! {r#"
            {"type":"event_msg","timestamp":"2026-06-01T12:05:00Z","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"<armyknife-vibe-mode-on>Here is user-authored text.</armyknife-vibe-mode-on>"}}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::User {
                id: None,
                rewind_id: None,
                text:
                    "<armyknife-vibe-mode-on>Here is user-authored text.</armyknife-vibe-mode-on>"
                        .to_owned(),
                timestamp: Some("2026-06-01T12:05:00+00:00".to_owned()),
                from: None,
                queued_prompt_id: None,
            }],
        );
    }

    #[test]
    fn keeps_an_unqueued_vibe_notice_as_a_user_message() {
        let transcript = indoc! {r#"
            {"type":"turn_context","payload":{"turn_id":"fixture-turn-id"}}
            {"type":"event_msg","timestamp":"2026-06-01T12:05:00Z","payload":{"type":"item_completed","item":{"type":"UserMessage","content":"<armyknife-vibe-mode-on>watch-web からユーザーが vibe mode を on にしました。</armyknife-vibe-mode-on>"}}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::User {
                id: Some("fixture-turn-id:0".to_owned()),
                rewind_id: Some("fixture-turn-id".to_owned()),
                text: "<armyknife-vibe-mode-on>watch-web からユーザーが vibe mode を on にしました。</armyknife-vibe-mode-on>"
                    .to_owned(),
                timestamp: Some("2026-06-01T12:05:00+00:00".to_owned()),
                from: None,
                queued_prompt_id: None,
            }],
        );
    }

    #[rstest]
    #[case::vibe_notice(
        "<armyknife-vibe-mode-on>watch-web からユーザーが vibe mode を on にしました。</armyknife-vibe-mode-on>"
    )]
    #[case::generic_tagged_prompt("<delegation-update>Review this syntax</delegation-update>")]
    fn keeps_a_queued_tagged_prompt_as_user_content_without_action_id(#[case] content: &str) {
        let message_id = "fixture-message-coral";
        let delivered_content = queued_prompt::add_id_marker(content, message_id);
        let turn_context = json!({"type":"turn_context","payload":{"turn_id":"fixture-turn-id"}});
        let delivery = json!({"type":"event_msg","timestamp":"2026-06-01T12:05:00Z","payload":{"type":"item_completed","item":{"type":"UserMessage","content":delivered_content}}});
        let transcript = indoc::formatdoc! {r#"
            {turn_context}
            {delivery}
        "#};
        let queued_prompts = [WatchWebQueuedPrompt {
            id: 9,
            message_id: Some(message_id.to_owned()),
            content: content.to_owned(),
            action_event_kind: None,
            action_event_data: None,
            attachments: Vec::<WatchWebQueuedAttachment>::new(),
            resolved: false,
            receiver_pid: None,
            sent_at: Utc::now(),
            hold: None,
        }];
        let mut messages = parse(Cursor::new(transcript), None).unwrap();
        let resolved_ids =
            queued_prompt::resolve_transcript_messages(&mut messages, &queued_prompts);

        assert_eq!(
            (messages, resolved_ids),
            (
                vec![ChatItem::User {
                    id: Some("fixture-turn-id:0".to_owned()),
                    rewind_id: Some("fixture-turn-id".to_owned()),
                    text: content.to_owned(),
                    timestamp: Some("2026-06-01T12:05:00+00:00".to_owned()),
                    from: None,
                    queued_prompt_id: Some(message_id.to_owned()),
                }],
                vec![9],
            ),
        );
    }

    #[rstest]
    #[case::enabled(
        "armyknife-vibe-mode-on",
        "watch-web からユーザーが vibe mode を on にしました。",
        WatchWebActionEventKind::VibeModeOn,
        "Vibe mode turned on"
    )]
    #[case::disabled(
        "armyknife-vibe-mode-off",
        "watch-web からユーザーが vibe mode を off にしました。祖先セッションから引き継いでいる場合、vibe mode は引き続き有効です。",
        WatchWebActionEventKind::VibeModeOff,
        "Vibe mode turned off"
    )]
    #[case::recorded_kind_wins_over_the_transcript_tag(
        "armyknife-todo-completed",
        "This tag differs from the recorded event kind.",
        WatchWebActionEventKind::VibeModeOn,
        "Vibe mode turned on"
    )]
    fn renders_the_recorded_action_kind_as_an_armyknife_event(
        #[case] tag: &str,
        #[case] body: &str,
        #[case] action_event_kind: WatchWebActionEventKind,
        #[case] expected_text: &str,
    ) {
        let message_id = "armyknife-action:fixture-message-cyan";
        let user_message = format!("<{tag}>{body}</{tag}>");
        let delivered_message = queued_prompt::add_id_marker(&user_message, message_id);
        let transcript = format!(
            "{{\"type\":\"event_msg\",\"timestamp\":\"2026-06-01T12:05:00Z\",\"payload\":{{\"type\":\"item_completed\",\"item\":{{\"type\":\"UserMessage\",\"content\":{}}}}}}}\n",
            serde_json::to_string(&delivered_message).expect("fixture message serializes"),
        );
        let mut messages = parse(Cursor::new(transcript), None).unwrap();
        let queued_prompts = [WatchWebQueuedPrompt {
            id: 7,
            message_id: Some(message_id.to_owned()),
            content: expected_text.to_owned(),
            action_event_kind: Some(action_event_kind),
            action_event_data: None,
            attachments: Vec::<WatchWebQueuedAttachment>::new(),
            resolved: false,
            receiver_pid: None,
            sent_at: Utc::now(),
            hold: None,
        }];
        let resolved_prompt_ids =
            queued_prompt::resolve_transcript_messages(&mut messages, &queued_prompts);

        assert_eq!(
            (messages, resolved_prompt_ids),
            (
                vec![ChatItem::Event {
                    kind: EventKind::Armyknife,
                    text: expected_text.to_owned(),
                    failed: false,
                    timestamp: Some("2026-06-01T12:05:00+00:00".to_string()),
                }],
                vec![7],
            ),
        );
    }

    #[test]
    fn parses_rollout_items_and_skips_unknown_rows() {
        let transcript = indoc! {r#"
            {"type":"session_meta","payload":{"id":"fixture-session"}}
            {"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Synthetic AGENTS instructions."}]}}
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"Text","text":"Summarize these settings."}]}}}
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-call","name":"exec","input":"printf 'fictional command output'"}}
            {"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"fixture-call","output":"fixture result"}}
            {"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"The settings now use the shared parser."}]}}
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","content":[{"type":"Text","text":"The settings now use the shared parser."}]}}}
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"Text","text":"<peer-message>\n- From session_id: fixture-parent-id\n\nPlease keep the summary brief.\n</peer-message>"}]}}}
            {"type":"future_record","payload":{}}
            {not-json
        "#};

        let parent = ParentSession {
            session_id: "fixture-parent-id".to_string(),
            title: "fixture-parent-title".to_string(),
        };

        assert_eq!(
            parse(Cursor::new(transcript), Some(&parent)).unwrap(),
            vec![
                ChatItem::User {
                    id: None,
                    rewind_id: None,
                    text: "Summarize these settings.".to_string(),
                    timestamp: None,
                    from: None,
                    queued_prompt_id: None,
                },
                ChatItem::ToolSummary {
                    summary: "exec ×1".to_string(),
                    operations: vec![operation("exec", Some("printf 'fictional command output'"))],
                    timestamp: None,
                },
                ChatItem::Assistant {
                    id: None,
                    text: "The settings now use the shared parser.".to_string(),
                    timestamp: None,
                },
                ChatItem::Peer {
                    direction: PeerDirection::From,
                    session_id: "fixture-parent-id".to_string(),
                    session_title: Some("fixture-parent-title".to_string()),
                    failed: false,
                    timestamp: None,
                    content: vec![UserContentPart::Text {
                        text: "Please keep the summary brief.".to_string(),
                    }],
                },
            ]
        );
    }

    #[test]
    fn records_timestamps_for_user_messages_and_assistant_text() {
        let transcript = indoc! {r#"
            {"type":"event_msg","timestamp":"2026-11-11T10:00:00Z","payload":{"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"Text","text":"Human request."}]}}}
            {"type":"response_item","timestamp":"2026-11-11T10:01:00Z","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Assistant response."}]}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![
                ChatItem::User {
                    id: None,
                    rewind_id: None,
                    text: "Human request.".to_string(),
                    from: None,
                    timestamp: Some("2026-11-11T10:00:00+00:00".to_string()),
                    queued_prompt_id: None,
                },
                ChatItem::Assistant {
                    id: None,
                    text: "Assistant response.".to_string(),
                    timestamp: Some("2026-11-11T10:01:00+00:00".to_string()),
                },
            ]
        );
    }

    #[test]
    fn records_timestamps_for_assistant_message_ids() {
        let transcript = indoc! {r#"
            {"type":"turn_context","payload":{"turn_id":"fixture-turn"}}
            {"type":"response_item","timestamp":"2026-06-03T08:09:10Z","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Fixture response."}]}}
        "#};
        let mut parser = CodexParserState::new();
        parser.append(Cursor::new(transcript)).unwrap();

        assert_eq!(
            parser.transcript_timestamps_by_message_id().unwrap(),
            std::collections::HashMap::from([(
                "fixture-turn:0".to_owned(),
                DateTime::parse_from_rfc3339("2026-06-03T08:09:10Z")
                    .unwrap()
                    .with_timezone(&Utc),
            )]),
        );
    }

    #[rstest]
    #[case::successful_exit(0, None)]
    #[case::nonzero_exit(
        1,
        Some(ToolFailure::Failed {
            title: "Exit 1".to_string(),
            reason: None,
            output: None,
        })
    )]
    fn parses_command_execution_exit_codes(
        #[case] exit_code: i32,
        #[case] failure: Option<ToolFailure>,
    ) {
        let failed = failure.is_some();
        let transcript = serde_json::json!({
            "type": "event_msg",
            "payload": {
                "type": "item_completed",
                "item": {
                    "type": "CommandExecution",
                    "id": "fixture-command",
                    "command": "echo fixture",
                    "cwd": "/fixture/project",
                    "duration": 1,
                    "exit_code": exit_code,
                },
            },
        })
        .to_string();

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::ToolSummary {
                summary: if failed {
                    "CommandExecution ×1 · 1 failed".to_string()
                } else {
                    "CommandExecution ×1".to_string()
                },
                operations: vec![ToolOperation {
                    tool: "CommandExecution".to_string(),
                    target: Some("echo fixture".to_string()),
                    failed,
                    failure,
                }],
                timestamp: None,
            }]
        );
    }

    #[test]
    fn command_output_with_denial_words_stays_a_failure() {
        let output = "PreToolUse hook error: command output mentions a hook";

        assert_eq!(
            super::tool_failure::codex_tool_failure(&json!({
                "exit_code": 1,
                "aggregated_output": output,
            })),
            Some(ToolFailure::Failed {
                title: "Exit 1".to_string(),
                reason: Some(output.to_string()),
                output: Some(output.to_string()),
            }),
        );
    }

    #[test]
    fn does_not_count_command_execution_again_for_an_open_custom_tool_call() {
        let transcript = indoc! {r#"
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-call-id","name":"exec","input":"printf 'fictional command output'"}}
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"CommandExecution","id":"fixture-command-id","command":"echo fixture","cwd":"/fixture/project","duration":1,"exit_code":0,"status":"completed"}}}
            {"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"fixture-call-id","output":"fixture output"}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::ToolSummary {
                summary: "exec ×1".to_string(),
                operations: vec![operation("exec", Some("printf 'fictional command output'"))],
                timestamp: None,
            }]
        );
    }

    #[test]
    fn times_an_action_without_a_call_at_its_record() {
        let transcript = indoc! {r#"
            {"type":"event_msg","timestamp":"2026-06-01T12:00:30Z","payload":{"type":"item_completed","item":{"type":"CommandExecution","id":"fixture-command-id","command":"echo fixture","cwd":"/fixture/project","duration":1,"exit_code":0,"status":"completed"}}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::ToolSummary {
                summary: "CommandExecution ×1".to_string(),
                operations: vec![operation("CommandExecution", Some("echo fixture"))],
                timestamp: Some("2026-06-01T12:00:30+00:00".to_string()),
            }]
        );
    }

    #[test]
    fn marks_failed_custom_tool_call_outputs() {
        let transcript = indoc! {r#"
            {"type":"response_item","timestamp":"2026-06-01T12:00:00Z","payload":{"type":"custom_tool_call","call_id":"fixture-call-id","name":"exec","input":"false"}}
            {"type":"response_item","timestamp":"2026-06-01T12:00:30Z","payload":{"type":"custom_tool_call_output","call_id":"fixture-call-id","is_error":true}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::ToolSummary {
                summary: "exec ×1 · 1 failed".to_string(),
                operations: vec![operation_with_failure("exec", Some("false"), true)],
                timestamp: Some("2026-06-01T12:00:00+00:00".to_string()),
            }]
        );
    }

    #[rstest]
    #[case::script_failed(
        indoc! {r#"
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-call","name":"exec","input":"echo fixture"}}
            {"type":"response_item","timestamp":"2030-01-02T03:04:05Z","payload":{"type":"custom_tool_call_output","call_id":"fixture-call","output":[{"type":"text","text":"Script failed"},{"type":"text","text":"Wall time 1s"},{"type":"text","text":"Script error:"},{"type":"text","text":"SyntaxError: invalid fixture"}]}}
        "#},
        Some(ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("SyntaxError: invalid fixture".to_string()),
            output: Some(indoc! {r#"
                Script failed
                Wall time 1s
                Script error:
                SyntaxError: invalid fixture
            "#}.trim_end().to_string()),
        }),
    )]
    #[case::script_failure_uses_text_after_last_error_marker(
        indoc! {r#"
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-call","name":"exec","input":"echo fixture"}}
            {"type":"response_item","timestamp":"2030-01-02T03:04:05Z","payload":{"type":"custom_tool_call_output","call_id":"fixture-call","output":[{"type":"text","text":"Script failed"},{"type":"text","text":"Wall time 1s"},{"type":"text","text":"Script error:"},{"type":"text","text":"first fixture detail"},{"type":"text","text":"Script error:"},{"type":"text","text":"SyntaxError: invalid fixture"}]}}
        "#},
        Some(ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("SyntaxError: invalid fixture".to_string()),
            output: Some(indoc! {r#"
                Script failed
                Wall time 1s
                Script error:
                first fixture detail
                Script error:
                SyntaxError: invalid fixture
            "#}.trim_end().to_string()),
        }),
    )]
    #[case::script_completed_keeps_inner_exit_code_successful(
        indoc! {r#"
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-call","name":"exec","input":"echo fixture"}}
            {"type":"response_item","timestamp":"2030-01-02T03:04:05Z","payload":{"type":"custom_tool_call_output","call_id":"fixture-call","output":[{"type":"text","text":"Script completed"},{"type":"text","text":"Wall time 1s"}],"exit_code":9}}
        "#},
        None,
    )]
    #[case::hook_denial(
        indoc! {r#"
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-call","name":"exec","input":"echo fixture"}}
            {"type":"response_item","timestamp":"2030-01-02T03:04:05Z","payload":{"type":"custom_tool_call_output","call_id":"fixture-call","output":[{"type":"text","text":"Script failed"},{"type":"text","text":"Script error:"},{"type":"text","text":"Command blocked by PreToolUse hook: fixture rule denied it. Command: echo fixture"}]}}
        "#},
        Some(ToolFailure::Denied {
            title: "Denied by hook".to_string(),
            reason: Some("fixture rule denied it".to_string()),
        }),
    )]
    #[case::user_rejection(
        indoc! {r#"
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-call","name":"exec","input":"echo fixture"}}
            {"type":"response_item","timestamp":"2030-01-02T03:04:05Z","payload":{"type":"custom_tool_call_output","call_id":"fixture-call","output":[{"type":"text","text":"Script failed"},{"type":"text","text":"Script error:"},{"type":"text","text":"exec command rejected by user"}]}}
        "#},
        Some(ToolFailure::Denied {
            title: "Denied by you".to_string(),
            reason: None,
        }),
    )]
    #[case::script_output_before_last_error_does_not_determine_denial(
        indoc! {r#"
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-call","name":"exec","input":"echo fixture"}}
            {"type":"response_item","timestamp":"2030-01-02T03:04:05Z","payload":{"type":"custom_tool_call_output","call_id":"fixture-call","output":[{"type":"text","text":"Script failed"},{"type":"text","text":"Command blocked by PreToolUse hook: fixture output text"},{"type":"text","text":"Script error:"},{"type":"text","text":"SyntaxError: invalid fixture"}]}}
        "#},
        Some(ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("SyntaxError: invalid fixture".to_string()),
            output: Some(indoc! {r#"
                Script failed
                Command blocked by PreToolUse hook: fixture output text
                Script error:
                SyntaxError: invalid fixture
            "#}.trim_end().to_string()),
        }),
    )]
    fn interprets_custom_tool_script_results(
        #[case] transcript: &str,
        #[case] failure: Option<ToolFailure>,
    ) {
        let failed = failure.is_some();
        let expected_summary = if failed {
            "exec ×1 · 1 failed"
        } else {
            "exec ×1"
        };
        let expected = vec![ChatItem::ToolSummary {
            summary: expected_summary.to_string(),
            operations: vec![ToolOperation {
                tool: "exec".to_string(),
                target: Some("echo fixture".to_string()),
                failed,
                failure,
            }],
            timestamp: Some("2030-01-02T03:04:05+00:00".to_string()),
        }];

        assert_eq!(parse(Cursor::new(transcript), None).unwrap(), expected);
    }

    #[test]
    fn marks_declined_command_execution_as_denied() {
        let transcript = indoc! {r#"
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"CommandExecution","command":"echo fixture","status":"declined"}}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::ToolSummary {
                summary: "CommandExecution ×1 · 1 failed".to_string(),
                operations: vec![ToolOperation {
                    tool: "CommandExecution".to_string(),
                    target: Some("echo fixture".to_string()),
                    failed: true,
                    failure: Some(ToolFailure::Denied {
                        title: "Denied".to_string(),
                        reason: None,
                    }),
                }],
                timestamp: None,
            }],
        );
    }

    #[test]
    fn times_parallel_tool_calls_at_the_earliest_call() {
        let transcript = indoc! {r#"
            {"type":"response_item","timestamp":"2026-06-01T12:00:00Z","payload":{"type":"custom_tool_call","call_id":"fixture-first-call","name":"exec","input":"echo first"}}
            {"type":"response_item","timestamp":"2026-06-01T12:00:05Z","payload":{"type":"custom_tool_call","call_id":"fixture-second-call","name":"exec","input":"echo second"}}
            {"type":"response_item","timestamp":"2026-06-01T12:00:10Z","payload":{"type":"custom_tool_call_output","call_id":"fixture-second-call","output":"second"}}
            {"type":"response_item","timestamp":"2026-06-01T12:00:30Z","payload":{"type":"custom_tool_call_output","call_id":"fixture-first-call","output":"first"}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::ToolSummary {
                summary: "exec ×2".to_string(),
                operations: vec![
                    operation("exec", Some("echo second")),
                    operation("exec", Some("echo first")),
                ],
                timestamp: Some("2026-06-01T12:00:00+00:00".to_string()),
            }]
        );
    }

    #[test]
    fn counts_file_changes_once_and_uses_object_keys_for_edited_files() {
        let transcript = indoc! {r#"
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-call-id","name":"exec","input":"printf 'fictional command output'"}}
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"FileChange","changes":{"src/fixture-one.rs":{"type":"update","content":"fictional change content"},"src/fixture-two.rs":{"type":"update","unified_diff":"fictional diff","move_path":null}}}}}
            {"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"fixture-call-id","output":"fictional output"}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::ToolSummary {
                summary: "Edit fixture-one.rs, fixture-two.rs  exec ×1".to_string(),
                operations: vec![operation("exec", Some("printf 'fictional command output'"))],
                timestamp: None,
            }]
        );
    }

    #[test]
    fn counts_file_changes_outside_a_custom_tool_call_as_an_action() {
        let transcript = indoc! {r#"
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"FileChange","changes":{"src/fixture.rs":{"type":"update","unified_diff":"fictional diff","move_path":null}}}}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::ToolSummary {
                summary: "Edit fixture.rs".to_string(),
                operations: vec![operation("FileChange", Some("src/fixture.rs"))],
                timestamp: None,
            }]
        );
    }

    #[rstest]
    #[case::failure_with_reason(
        json!({
            "type": "event_msg",
            "timestamp": "2026-11-11T10:02:00Z",
            "payload": {
                "type": "task_complete",
                "message": "Synthetic response limit reached.",
                "codex_error_info": "other",
            },
        }),
        vec![ChatItem::Event {
            kind: EventKind::System,
            text: "Codex turn failed: Synthetic response limit reached.".to_string(),
            failed: true,
            timestamp: Some("2026-11-11T10:02:00+00:00".to_string()),
        }],
    )]
    #[case::failure_without_reason(
        json!({
            "type": "event_msg",
            "payload": {
                "type": "task_complete",
                "codex_error_info": "other",
            },
        }),
        vec![ChatItem::Event {
            kind: EventKind::System,
            text: "Codex turn failed.".to_string(),
            failed: true,
            timestamp: None,
        }],
    )]
    #[case::message_only_failure(
        json!({
            "type": "event_msg",
            "payload": {
                "type": "task_complete",
                "message": "Synthetic request rejected.",
            },
        }),
        vec![ChatItem::Event {
            kind: EventKind::System,
            text: "Codex turn failed: Synthetic request rejected.".to_string(),
            failed: true,
            timestamp: None,
        }],
    )]
    #[case::successful_completion(
        json!({
            "type": "event_msg",
            "payload": {
                "type": "task_complete",
                "codex_error_info": null,
            },
        }),
        Vec::new(),
    )]
    fn task_complete_reports_failures_but_not_successes(
        #[case] record: serde_json::Value,
        #[case] expected: Vec<ChatItem>,
    ) {
        assert_eq!(
            parse(Cursor::new(record.to_string()), None).unwrap(),
            expected
        );
    }

    #[rstest]
    #[case::aborted("turn_aborted", true)]
    #[case::completed("task_complete", false)]
    fn terminal_turn_events_clear_unanswered_tool_calls(
        #[case] event_type: &str,
        #[case] tool_failed: bool,
    ) {
        let transcript = [
            json!({
                "type": "response_item",
                "timestamp": "2026-06-01T12:00:00Z",
                "payload": {
                    "type": "custom_tool_call",
                    "call_id": "fixture-unanswered-call",
                    "name": "exec",
                    "input": "printf 'fictional command output'",
                },
            }),
            json!({
                "type": "event_msg",
                "timestamp": "2026-06-01T12:00:30Z",
                "payload": {"type": event_type},
            }),
            json!({
                "type": "event_msg",
                "payload": {
                    "type": "item_completed",
                    "item": {
                        "type": "CommandExecution",
                        "id": "fixture-command-id",
                        "command": "printf fixture",
                        "cwd": "/fixture/project",
                        "duration": 1,
                        "exit_code": 0,
                        "status": "completed",
                    },
                },
            }),
            json!({
                "type": "event_msg",
                "payload": {
                    "type": "item_completed",
                    "item": {
                        "type": "FileChange",
                        "changes": {
                            "src/fixture.rs": {
                                "type": "update",
                                "unified_diff": "fictional diff",
                                "move_path": null,
                            },
                        },
                    },
                },
            }),
        ]
        .into_iter()
        .map(|record| serde_json::to_string(&record).unwrap())
        .collect::<Vec<_>>()
        .join("\n");

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::ToolSummary {
                summary: if tool_failed {
                    "Edit fixture.rs  exec ×1  CommandExecution ×1 · 1 failed".to_string()
                } else {
                    "Edit fixture.rs  exec ×1  CommandExecution ×1".to_string()
                },
                operations: vec![
                    operation_with_failure(
                        "exec",
                        Some("printf 'fictional command output'"),
                        tool_failed,
                    ),
                    operation("CommandExecution", Some("printf fixture")),
                    operation("FileChange", Some("src/fixture.rs")),
                ],
                timestamp: Some("2026-06-01T12:00:00+00:00".to_string()),
            }]
        );
    }

    #[test]
    fn failure_marked_task_complete_marks_pending_tool_calls_failed() {
        let transcript = indoc! {r#"
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-call","name":"exec","input":"echo fixture"}}
            {"type":"event_msg","payload":{"type":"task_complete","codex_error_info":"other"}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![
                ChatItem::ToolSummary {
                    summary: "exec ×1 · 1 failed".to_string(),
                    operations: vec![operation_with_failure("exec", Some("echo fixture"), true)],
                    timestamp: None,
                },
                ChatItem::Event {
                    kind: EventKind::System,
                    text: "Codex turn failed.".to_string(),
                    failed: true,
                    timestamp: None,
                },
            ],
        );
    }

    #[rstest]
    #[case::plain_command("echo fixture")]
    #[case::json_boolean_literal("true")]
    fn raw_exec_input_is_preserved_as_a_command_target(#[case] command: &str) {
        let transcript = [
            json!({
                "type": "response_item",
                "payload": {
                    "type": "custom_tool_call",
                    "call_id": "fixture-command-call",
                    "name": "exec",
                    "input": command,
                },
            }),
            json!({
                "type": "response_item",
                "payload": {
                    "type": "custom_tool_call_output",
                    "call_id": "fixture-command-call",
                    "output": "fixture result",
                },
            }),
        ]
        .into_iter()
        .map(|record| serde_json::to_string(&record).unwrap())
        .collect::<Vec<_>>()
        .join("\n");

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::ToolSummary {
                summary: "exec ×1".to_string(),
                operations: vec![operation("exec", Some(command))],
                timestamp: None,
            }]
        );
    }

    #[test]
    fn returns_the_last_tool_call_without_a_result() {
        let transcript = indoc! {r#"
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-completed","name":"exec","input":"printf done"}}
            {"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"fixture-completed","output":"fixture result"}}
            {"type":"response_item","payload":{"type":"function_call","call_id":"fixture-active-one","name":"read_file","arguments":"{\"path\":\"fixture/one.rs\"}"}}
            {"type":"response_item","payload":{"type":"function_call","call_id":"fixture-active-two","name":"exec","arguments":"cargo test"}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![
                ChatItem::ToolSummary {
                    summary: "exec ×1".to_string(),
                    operations: vec![operation("exec", Some("printf done"))],
                    timestamp: None,
                },
                ChatItem::ToolInProgress {
                    tool: "exec".to_string(),
                    target: Some("cargo test".to_string()),
                },
            ]
        );
    }

    const TURN_ONE: &str = r#"{"type":"turn_context","payload":{"turn_id":"fixture-turn-one"}}"#;
    const TURN_TWO: &str = r#"{"type":"turn_context","payload":{"turn_id":"fixture-turn-two"}}"#;
    const SLEEP: &str = r#"{"timestamp":"2026-01-02T03:00:00Z","type":"response_item","payload":{"type":"function_call","call_id":"fixture-sleep","namespace":"clock","name":"sleep","arguments":"{\"duration_ms\":1800000}"}}"#;
    const SLEEP_DONE: &str = r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"fixture-sleep","output":"fixture result"}}"#;
    const EXEC: &str = r#"{"type":"response_item","payload":{"type":"custom_tool_call","call_id":"fixture-exec","name":"exec","input":"printf sample"}}"#;
    const ABORTED: &str = r#"{"type":"event_msg","payload":{"type":"turn_aborted"}}"#;
    const UNTIMED_SLEEP: &str = r#"{"type":"response_item","payload":{"type":"function_call","call_id":"fixture-sleep","namespace":"clock","name":"sleep","arguments":"{\"duration_ms\":1800000}"}}"#;
    const UNSIZED_SLEEP: &str = r#"{"timestamp":"2026-01-02T03:00:00Z","type":"response_item","payload":{"type":"function_call","call_id":"fixture-sleep","namespace":"clock","name":"sleep","arguments":"{}"}}"#;
    const OTHER_SLEEP: &str = r#"{"timestamp":"2026-01-02T03:00:00Z","type":"response_item","payload":{"type":"function_call","call_id":"fixture-sleep","namespace":"sample","name":"sleep","arguments":"{\"duration_ms\":1800000}"}}"#;

    fn in_progress(tool: &str, target: &str) -> ChatItem {
        ChatItem::ToolInProgress {
            tool: tool.to_string(),
            target: Some(target.to_string()),
        }
    }

    fn sleeping() -> ChatItem {
        in_progress("sleep", r#"{"duration_ms":1800000}"#)
    }

    fn resting() -> ChatItem {
        ChatItem::ToolInProgressResting {
            tool: "sleep".to_string(),
            target: Some(r#"{"duration_ms":1800000}"#.to_string()),
            rest: Rest {
                since: "2026-01-02T03:00:00+00:00".to_string(),
                until: "2026-01-02T03:30:00+00:00".to_string(),
            },
        }
    }

    #[rstest]
    #[case::only_a_sleep(&[TURN_ONE, SLEEP], Some(resting()))]
    #[case::beside_a_call_left_by_an_earlier_turn(&[TURN_ONE, EXEC, TURN_TWO, SLEEP], Some(resting()))]
    #[case::another_tool_still_running(&[TURN_ONE, EXEC, SLEEP], Some(sleeping()))]
    #[case::left_by_an_earlier_turn(&[TURN_ONE, SLEEP, TURN_TWO], None)]
    #[case::left_beside_a_new_call(&[TURN_ONE, SLEEP, TURN_TWO, EXEC], Some(in_progress("exec", "printf sample")))]
    #[case::no_start_time(&[TURN_ONE, UNTIMED_SLEEP], Some(sleeping()))]
    #[case::no_duration(&[TURN_ONE, UNSIZED_SLEEP], Some(ChatItem::ToolInProgress {
        tool: "sleep".to_string(),
        target: None,
    }))]
    #[case::another_namespace(&[TURN_ONE, OTHER_SLEEP], Some(sleeping()))]
    #[case::finished(&[TURN_ONE, SLEEP, SLEEP_DONE], None)]
    #[case::interrupted(&[TURN_ONE, SLEEP, ABORTED], None)]
    fn reports_a_rest_only_while_a_sleep_is_the_only_running_call(
        #[case] records: &[&str],
        #[case] expected: Option<ChatItem>,
    ) {
        let running = parse(Cursor::new(records.join("\n")), None)
            .unwrap()
            .into_iter()
            .find(|item| {
                matches!(
                    item,
                    ChatItem::ToolInProgress { .. } | ChatItem::ToolInProgressResting { .. }
                )
            });

        assert_eq!(running, expected);
    }

    #[test]
    fn parses_mcp_tool_calls_with_their_name_and_target() {
        let transcript = indoc! {r#"
            {"type":"event_msg","payload":{"type":"item_completed","item":{"type":"McpToolCall","tool":"read_resource","arguments":{"path":"fixture/resource.json"}}}}
        "#};

        assert_eq!(
            parse(Cursor::new(transcript), None).unwrap(),
            vec![ChatItem::ToolSummary {
                summary: "read_resource ×1".to_string(),
                operations: vec![operation("read_resource", Some("fixture/resource.json"))],
                timestamp: None,
            }]
        );
    }

    fn operation(tool: &str, target: Option<&str>) -> super::super::super::ToolOperation {
        operation_with_failure(tool, target, false)
    }

    fn operation_with_failure(
        tool: &str,
        target: Option<&str>,
        failed: bool,
    ) -> super::super::super::ToolOperation {
        super::super::super::ToolOperation {
            tool: tool.to_string(),
            target: target.map(str::to_owned),
            failed,
            failure: failed.then(|| ToolFailure::Failed {
                title: "Failed".to_string(),
                reason: None,
                output: None,
            }),
        }
    }
}
