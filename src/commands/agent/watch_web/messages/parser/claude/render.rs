use std::collections::{HashMap, HashSet};
use std::path::Path;

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::super::super::{ChatItem, queued_prompt};
use super::super::cards::{CardKind, CardTimeline, TimedCard, cards_from_sources};
use super::super::{ToolSummary, append_assistant_text_with_id, classifier, operation_target};
use super::events::{ClaudeEffect, TimedClaudeEvent};
use super::questions::apply_question_answers;
use super::state::{ClaudeParserState, ToolUse};
use super::transcript_branch::BranchMembership;
use super::{ParsedTranscript, ParserAdditions};
use crate::commands::agent::store::PermissionRequestData;

pub(super) fn render(
    state: &ClaudeParserState,
    image_directory: Option<&Path>,
    now: DateTime<Utc>,
    additions: ParserAdditions<'_>,
    active_record_ids: Option<&HashSet<usize>>,
) -> ParsedTranscript {
    let mut items = Vec::new();
    let mut tools = ToolSummary::default();
    let source_cards = cards_from_sources(
        additions.proposals,
        additions.todos,
        additions.peer_out_messages,
        additions.additional_cards,
    );
    let mut card_timeline = CardTimeline::new(&source_cards);
    let mut question_indices = HashMap::<String, Vec<usize>>::new();
    let event_context = EventRenderContext {
        image_directory,
        additions,
        active_record_ids,
    };

    if active_record_ids.is_some() {
        for event in &state.events {
            if !is_on_active_branch(event.uuid_id, event_context.active_record_ids) {
                continue;
            }
            render_timed_event(
                event,
                &event_context,
                &mut card_timeline,
                &mut tools,
                &mut items,
                &mut question_indices,
            );
        }
    } else {
        for event in &state.events {
            render_timed_event(
                event,
                &event_context,
                &mut card_timeline,
                &mut tools,
                &mut items,
                &mut question_indices,
            );
        }
    }

    let active_tool_item = if let Some(active_record_ids) = active_record_ids {
        let active_tool_uses = state
            .tool_uses
            .iter()
            .filter(|tool_use| {
                is_on_active_branch(tool_use.assistant_uuid_id, Some(active_record_ids))
            })
            .cloned()
            .collect::<Vec<_>>();
        active_tool_item(&active_tool_uses, additions.pending_tool)
    } else {
        active_tool_item(&state.tool_uses, additions.pending_tool)
    };
    let active_tool = active_tool_item.map(|(item, timestamp)| {
        let mut thinking_items = tools.take_pending_thinking();
        if thinking_items.is_empty() {
            return (item, timestamp);
        }
        (
            active_tool_with_thinking(item, &mut thinking_items),
            timestamp,
        )
    });
    tools.flush_into(&mut items);
    if let Some((item, timestamp)) = active_tool {
        if matches!(
            item,
            ChatItem::Permission { .. } | ChatItem::PermissionWithThinking { .. }
        ) {
            if !card_timeline.update_pending(CardKind::Permission, 0, timestamp, item.clone()) {
                card_timeline.push(TimedCard::new(
                    CardKind::Permission,
                    timestamp,
                    i64::MAX,
                    true,
                    item,
                ));
            }
        } else {
            items.push(item);
        }
    }

    let mut queue = super::super::queue::Queue::new(additions.queued_prompts);
    for event in &state.queue_events {
        queue.observe(event);
        let on_active_branch = event.delivery_branch_uuid.as_deref().is_none_or(|uuid| {
            state.transcript_nodes.get(uuid).is_some_and(|node| {
                matches!(
                    node.membership,
                    BranchMembership::Active | BranchMembership::ReachesActive
                )
            })
        });
        if event.rendered_in_transcript && on_active_branch {
            queue.observe_queued_prompt_delivery(event, additions.user_marker);
        }
    }
    let resolved_queued_prompt_ids = queue.resolved_queued_prompt_ids();
    items.extend(queue.pending_items(additions.parent, additions.user_marker, image_directory));
    card_timeline.append_remaining(&mut items);

    (
        items,
        state.background_tasks.clone().into_api_tasks(now),
        resolved_queued_prompt_ids,
        state.skills.clone(),
    )
}

fn active_tool_with_thinking(
    item: ChatItem,
    thinking_items: &mut Vec<super::super::super::ToolGroupItem>,
) -> ChatItem {
    match item {
        ChatItem::ToolInProgress { tool, target } => {
            thinking_items.push(super::super::super::ToolGroupItem::ToolUse {
                tool: tool.clone(),
                target: target.clone(),
                failed: false,
                failure: None,
            });
            ChatItem::ToolInProgressWithThinking {
                tool,
                target,
                items: std::mem::take(thinking_items),
            }
        }
        ChatItem::Permission {
            request_id,
            tool,
            description,
            command,
        } => {
            thinking_items.push(super::super::super::ToolGroupItem::ToolUse {
                tool: tool.clone(),
                target: None,
                failed: false,
                failure: None,
            });
            ChatItem::PermissionWithThinking {
                request_id,
                tool,
                description,
                command,
                items: std::mem::take(thinking_items),
            }
        }
        item => item,
    }
}

struct EventRenderContext<'a> {
    image_directory: Option<&'a Path>,
    additions: ParserAdditions<'a>,
    active_record_ids: Option<&'a HashSet<usize>>,
}

fn render_timed_event(
    event: &TimedClaudeEvent,
    context: &EventRenderContext<'_>,
    card_timeline: &mut CardTimeline,
    tools: &mut ToolSummary,
    items: &mut Vec<ChatItem>,
    question_indices: &mut HashMap<String, Vec<usize>>,
) {
    card_timeline.insert_before_record(event.timestamp, items, tools);

    for effect in &event.effects {
        match effect {
            ClaudeEffect::FlushTools => tools.flush_into(items),
            ClaudeEffect::AssistantText { id, text } => {
                append_assistant_text_with_id(items, text.clone(), id.clone(), event.timestamp);
            }
            ClaudeEffect::Narration { text, duration_ms } => {
                tools.flush_into(items);
                items.push(ChatItem::Narration {
                    text: text.clone(),
                    thinking_duration_ms: *duration_ms,
                    timestamp: event.timestamp.map(|timestamp| timestamp.to_rfc3339()),
                });
            }
            ClaudeEffect::Thinking { text, duration_ms } => {
                tools.record_thinking(text.clone(), *duration_ms, event.timestamp);
            }
            ClaudeEffect::Inbound {
                record,
                text,
                images,
                use_user_marker,
                simplify_slash_command,
                id,
                rewind_id,
            } => {
                // Claude Code keeps the text of a prompt its hook dropped in a system record.
                if record.get("type").and_then(Value::as_str) == Some("system")
                    // For one sent again, the record must not count as its delivery.
                    && (queued_prompt::names_cancelled(text, context.additions.queued_prompts)
                        || text.contains(queued_prompt::RESEND_NOTICE))
                {
                    continue;
                }
                let marker = use_user_marker
                    .then_some(context.additions.user_marker)
                    .flatten();
                let classification = classifier::classify_inbound(record, text, marker);
                let classification = match classification {
                    classifier::MessageKind::User { text } if *simplify_slash_command => {
                        classifier::MessageKind::User {
                            text: super::user_input::slash_command_text(&text).unwrap_or(text),
                        }
                    }
                    classification => classification,
                };
                let _ = super::super::append_classification(
                    items,
                    classification,
                    images.clone(),
                    context.image_directory,
                    context.additions.parent,
                    event.timestamp,
                    super::super::TextMessageIds::new(id.clone(), rewind_id.clone()),
                );
            }
            ClaudeEffect::ToolAction {
                tool_assistant_uuid_id,
                name,
                input,
                failure,
                started_at,
            } if is_on_active_branch(*tool_assistant_uuid_id, context.active_record_ids) => tools
                .record_failure(
                    name,
                    input.as_ref(),
                    failure.clone(),
                    started_at.or(event.timestamp),
                ),
            ClaudeEffect::ToolAction { .. } => {}
            ClaudeEffect::SendUserFile { tool_use, failure } => {
                if !is_on_active_branch(tool_use.assistant_uuid_id, context.active_record_ids) {
                    continue;
                }
                let failed = failure.is_some();
                let file_item = send_user_file_item(
                    tool_use,
                    failed,
                    context.additions.session_id,
                    event.timestamp,
                );
                if let Some(file_item) = file_item {
                    tools.flush_into(items);
                    items.push(file_item);
                } else {
                    tools.record_failure(
                        "SendUserFile",
                        tool_use.input.as_ref(),
                        failure.clone(),
                        tool_use.started_at.or(event.timestamp),
                    );
                }
            }
            ClaudeEffect::Question { id, item } => {
                let index = items.len();
                let mut item = item.clone();
                if let ChatItem::Question { timestamp, .. } = &mut item {
                    *timestamp = event.timestamp.map(|timestamp| timestamp.to_rfc3339());
                }
                items.push(item);
                if let Some(id) = id {
                    question_indices.entry(id.clone()).or_default().push(index);
                }
            }
            ClaudeEffect::QuestionAnswers { id, answers } => {
                if let Some(indices) = question_indices.get(id) {
                    apply_question_answers(items, indices, answers);
                }
            }
        }
    }
}

fn is_on_active_branch(uuid_id: Option<usize>, active_record_ids: Option<&HashSet<usize>>) -> bool {
    let Some(active_record_ids) = active_record_ids else {
        return true;
    };
    let Some(uuid_id) = uuid_id else {
        return true;
    };
    active_record_ids.contains(&uuid_id)
}

fn send_user_file_item(
    tool_use: &ToolUse,
    failed: bool,
    session_id: &str,
    timestamp: Option<DateTime<Utc>>,
) -> Option<ChatItem> {
    if failed {
        return None;
    }
    let input = tool_use.input.as_ref()?;
    let paths = input.get("files")?.as_array()?;
    let files = paths
        .iter()
        .enumerate()
        .filter_map(|(index, value)| {
            value.as_str().map(|path| {
                super::super::super::super::file_attachments::transcript_chat_file(
                    session_id,
                    &tool_use.id,
                    index,
                    path,
                )
            })
        })
        .collect::<Vec<_>>();
    if files.is_empty() {
        return None;
    }
    Some(ChatItem::FileAttachment {
        files,
        caption: input
            .get("caption")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        origin: super::super::super::FileAttachmentOrigin::Transcript,
        timestamp: timestamp.map(|timestamp| timestamp.to_rfc3339()),
    })
}

fn active_tool_item(
    tool_uses: &[ToolUse],
    pending_tool: Option<&PermissionRequestData>,
) -> Option<(ChatItem, Option<DateTime<Utc>>)> {
    let pending_tool_use =
        pending_tool.and_then(|pending| latest_matching_pending_tool_use(tool_uses, pending));
    let tool_use = pending_tool_use.or_else(|| tool_uses.last())?;
    if pending_tool_use.is_some() {
        let command = super::super::super::permission_request_command(
            Some(&tool_use.name),
            tool_use.input.as_ref(),
        );
        let description = if command.is_some() {
            String::new()
        } else if tool_use.name == "Bash" {
            super::super::super::permission_request_command_summary(tool_use.input.as_ref())
                .map(|preview| format!("Command preview: {preview}"))
                .unwrap_or_else(|| tool_detail(&tool_use.name, tool_use.input.as_ref()))
        } else {
            tool_detail(&tool_use.name, tool_use.input.as_ref())
        };
        Some((
            ChatItem::Permission {
                request_id: None,
                tool: tool_use.name.clone(),
                description,
                command,
            },
            tool_use.started_at,
        ))
    } else {
        Some((
            ChatItem::ToolInProgress {
                tool: tool_use.name.clone(),
                target: operation_target(&tool_use.name, tool_use.input.as_ref()),
            },
            tool_use.started_at,
        ))
    }
}

fn latest_matching_pending_tool_use<'a>(
    tool_uses: &'a [ToolUse],
    pending: &PermissionRequestData,
) -> Option<&'a ToolUse> {
    tool_uses
        .iter()
        .rev()
        .find(|tool_use| tool_use.matches_permission_request(pending))
}

fn tool_detail(name: &str, input: Option<&Value>) -> String {
    let Some(target) = operation_target(name, input) else {
        return name.to_owned();
    };
    format!("{name}: {target}")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::latest_matching_pending_tool_use;
    use crate::commands::agent::store::PermissionRequestData;
    use crate::commands::agent::watch_web::messages::parser::claude::state::ToolUse;

    #[test]
    fn pending_permission_selects_the_latest_equal_unresolved_tool_use() {
        let tool_uses = [
            ToolUse {
                id: "first-call".to_string(),
                assistant_uuid: None,
                assistant_uuid_id: None,
                name: "Bash".to_string(),
                input: Some(json!({"command": "run fixture"})),
                started_at: None,
            },
            ToolUse {
                id: "different-call".to_string(),
                assistant_uuid: None,
                assistant_uuid_id: None,
                name: "Read".to_string(),
                input: Some(json!({"file_path": "fixture.txt"})),
                started_at: None,
            },
            ToolUse {
                id: "latest-call".to_string(),
                assistant_uuid: None,
                assistant_uuid_id: None,
                name: "Bash".to_string(),
                input: Some(json!({"command": "run fixture"})),
                started_at: None,
            },
        ];
        let permission = PermissionRequestData {
            tool_name: Some("Bash".to_string()),
            tool_input: json!({"command": "run fixture"}),
            pending: true,
            requested_at: None,
        };

        assert_eq!(
            latest_matching_pending_tool_use(&tool_uses, &permission)
                .map(|tool_use| tool_use.id.as_str()),
            Some("latest-call"),
        );
    }
}
