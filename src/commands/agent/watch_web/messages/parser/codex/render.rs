use std::io;

use super::super::super::ChatItem;
use super::super::super::EventKind;
use super::super::super::{ParentSession, RestPeriod, SkillSuggestion};
use super::super::cards::{CardKind, CardTimeline};
use super::super::classifier;
use super::super::{ToolSummary, append_user_text_with_rewind_id, operation_target};
use super::message_ids::CodexMessageIds;
use super::{CodexEffect, CodexParserState};
use crate::commands::agent::store::PermissionRequestData;
use crate::commands::agent::watch_web::messages::parser::cards::TimedCard;

impl CodexParserState {
    pub(super) fn render_events(
        &self,
        parent: Option<&ParentSession>,
        cards: &[TimedCard],
        pending_permission: Option<&PermissionRequestData>,
    ) -> io::Result<(Vec<ChatItem>, Vec<SkillSuggestion>)> {
        let mut items = Vec::new();
        let mut tools = ToolSummary::default();
        let mut card_timeline = CardTimeline::new(cards);
        let mut has_seen_user_message = false;
        let mut message_ids = CodexMessageIds::default();
        for event in &self.events {
            card_timeline.insert_before_record(event.timestamp, &mut items, &mut tools);
            for effect in &event.effects {
                match effect {
                    CodexEffect::AssistantMessage { text, turn_id } => {
                        tools.flush_into(&mut items);
                        let id = message_ids.candidate(turn_id.as_deref());
                        if super::super::append_assistant_text_with_id(
                            &mut items,
                            text.decode()?,
                            id,
                            event.timestamp,
                        ) {
                            message_ids.record(turn_id.as_deref());
                        }
                    }
                    CodexEffect::UserMessage {
                        text,
                        timestamp,
                        rewind_id,
                    } => {
                        tools.flush_into(&mut items);
                        let text = text.decode()?;
                        let is_initial_user_message = !has_seen_user_message;
                        has_seen_user_message = true;
                        let id = message_ids.candidate(rewind_id.as_deref());
                        if append_user_text_with_rewind_id(
                            &mut items,
                            text,
                            is_initial_user_message,
                            parent,
                            *timestamp,
                            id,
                            rewind_id.clone(),
                        ) {
                            message_ids.record(rewind_id.as_deref());
                        }
                    }
                    CodexEffect::Thinking { text } => {
                        tools.record_thinking(text.decode()?, None, event.timestamp);
                    }
                    CodexEffect::TurnFailed { reason, timestamp } => {
                        tools.flush_into(&mut items);
                        let text = match reason {
                            Some(reason) => format!(
                                "Codex turn failed: {}",
                                classifier::one_line(&reason.decode()?),
                            ),
                            None => "Codex turn failed.".to_string(),
                        };
                        items.push(ChatItem::Event {
                            kind: EventKind::System,
                            text,
                            failed: true,
                            timestamp: timestamp.map(|timestamp| timestamp.to_rfc3339()),
                        });
                    }
                    CodexEffect::ToolAction(action) => {
                        tools.record_codex_action(action.clone(), event.timestamp);
                    }
                    CodexEffect::Rest { period, since } => {
                        tools.record_rest(period.clone(), *since);
                    }
                    CodexEffect::FlushTools => tools.flush_into(&mut items),
                    CodexEffect::EditedFiles(paths) => {
                        tools.record_codex_edited_files(paths.clone());
                    }
                }
            }
        }
        // A call an earlier turn left without an output must not hide the rest,
        // though it can still be reported as in progress.
        let mut running = self
            .pending_tool_calls
            .iter()
            .filter(|call| call.turn_id == self.current_turn_id);
        let resting = match (running.next(), running.next()) {
            (Some(only), None) => only.rest.clone().map(|rest| (rest, only.started_at)),
            _ => None,
        };
        let pending_tool_call = pending_permission.and_then(|permission| {
            permission.tool_name.as_deref().and_then(|name| {
                self.pending_tool_calls.iter().rev().find(|pending| {
                    pending.name == name && pending.input.as_ref() == Some(&permission.tool_input)
                })
            })
        });
        let active_tool = pending_tool_call
            .map(|pending| {
                let command = super::super::super::permission_request_command(
                    Some(&pending.name),
                    pending.input.as_ref(),
                );
                let waiting_message = operation_target(&pending.name, pending.input.as_ref())
                    .map(|target| format!("{}: {target}", pending.name))
                    .unwrap_or_else(|| pending.name.clone());
                let description = if command.is_some() {
                    String::new()
                } else {
                    super::super::super::permission_request_description(
                        Some(&pending.name),
                        pending.input.as_ref(),
                        command.as_deref(),
                        &waiting_message,
                    )
                };
                (
                    ChatItem::Permission {
                        request_id: None,
                        tool: pending.name.clone(),
                        description,
                        command,
                    },
                    pending.started_at,
                )
            })
            .or_else(|| {
                self.pending_tool_calls.last().map(|pending| {
                    let tool = pending.name.clone();
                    let target = operation_target(&pending.name, pending.input.as_ref());
                    let item = match resting.clone() {
                        Some((rest, _)) => ChatItem::ToolInProgressResting { tool, target, rest },
                        None => ChatItem::ToolInProgress { tool, target },
                    };
                    (item, pending.started_at)
                })
            });
        if let Some((rest, since)) = resting {
            let period = RestPeriod::Resting {
                since: rest.since,
                until: rest.until,
            };
            tools.record_rest(period, since);
        }
        tools.flush_into(&mut items);
        if let Some((item, timestamp)) = active_tool {
            if matches!(item, ChatItem::Permission { .. }) {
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
        card_timeline.append_remaining(&mut items);
        Ok((items, self.skills.clone()))
    }
}
