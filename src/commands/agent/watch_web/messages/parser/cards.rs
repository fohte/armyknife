use std::collections::HashSet;

use chrono::{DateTime, Utc};

use super::super::items::is_pending_card;
use super::super::proposals::ProposalItem;
use super::super::{ChatItem, PeerDirection, UserContentPart};
use super::ToolSummary;
use crate::commands::agent::store::{AgentTodo, WatchWebPeerOutMessage};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(in crate::commands::agent::watch_web::messages) enum CardKind {
    Proposal,
    Todo,
    PeerOut,
    Permission,
    PermissionDenied,
}

#[derive(Clone)]
pub(in crate::commands::agent::watch_web::messages) struct TimedCard {
    kind: CardKind,
    created_at: Option<DateTime<Utc>>,
    seq: i64,
    awaiting_user: bool,
    item: ChatItem,
}

impl TimedCard {
    pub(in crate::commands::agent::watch_web::messages) fn new(
        kind: CardKind,
        created_at: Option<DateTime<Utc>>,
        seq: i64,
        awaiting_user: bool,
        item: ChatItem,
    ) -> Self {
        Self {
            kind,
            created_at,
            seq,
            awaiting_user,
            item,
        }
    }

    fn key(&self) -> (bool, Option<DateTime<Utc>>, CardKind, i64) {
        (
            self.created_at.is_none(),
            self.created_at,
            self.kind,
            self.seq,
        )
    }
}

pub(in crate::commands::agent::watch_web::messages) fn filter_additional_cards_after_tail_window(
    cards: &[TimedCard],
    cutoff: DateTime<Utc>,
) -> Vec<TimedCard> {
    cards
        .iter()
        .filter(|card| {
            card.awaiting_user
                || card
                    .created_at
                    .is_some_and(|created_at| created_at >= cutoff)
        })
        .cloned()
        .collect()
}

pub(in crate::commands::agent::watch_web::messages) struct CardTimeline {
    cards: Vec<TimedCard>,
    inserted: HashSet<(CardKind, i64)>,
    positioned: HashSet<(CardKind, i64)>,
}

impl CardTimeline {
    pub(in crate::commands::agent::watch_web::messages) fn new(cards: &[TimedCard]) -> Self {
        Self {
            cards: cards.to_vec(),
            inserted: HashSet::new(),
            positioned: HashSet::new(),
        }
    }

    pub(in crate::commands::agent::watch_web::messages) fn insert_before_record(
        &mut self,
        timestamp: Option<DateTime<Utc>>,
        items: &mut Vec<ChatItem>,
        tools: &mut ToolSummary,
    ) {
        let Some(timestamp) = timestamp else {
            return;
        };
        let mut due = self
            .cards
            .iter()
            .filter(|card| {
                (!card.awaiting_user || matches!(card.kind, CardKind::Proposal | CardKind::Todo))
                    && card
                        .created_at
                        .is_some_and(|created_at| created_at <= timestamp)
                    && !self.positioned.contains(&(card.kind, card.seq))
            })
            .collect::<Vec<_>>();
        due.sort_by_key(|card| card.key());
        if due.is_empty() {
            return;
        }

        tools.flush_into(items);
        for card in due {
            let key = (card.kind, card.seq);
            if !card.awaiting_user {
                items.push(card.item.clone());
                self.inserted.insert(key);
            }
            self.positioned.insert(key);
        }
    }

    pub(in crate::commands::agent::watch_web::messages) fn push(&mut self, card: TimedCard) {
        self.cards.push(card);
    }

    pub(in crate::commands::agent::watch_web::messages) fn update_pending(
        &mut self,
        kind: CardKind,
        seq: i64,
        created_at: Option<DateTime<Utc>>,
        item: ChatItem,
    ) -> bool {
        let Some(card) = self
            .cards
            .iter_mut()
            .find(|card| card.kind == kind && card.seq == seq && card.awaiting_user)
        else {
            return false;
        };
        card.created_at = created_at;
        card.item = item;
        true
    }

    pub(in crate::commands::agent::watch_web::messages) fn append_remaining(
        &mut self,
        items: &mut Vec<ChatItem>,
    ) {
        let mut remaining = self
            .cards
            .iter()
            .filter(|card| !self.inserted.contains(&(card.kind, card.seq)))
            .collect::<Vec<_>>();
        remaining.sort_by_key(|card| (card.awaiting_user, card.key()));
        items.extend(remaining.into_iter().map(|card| card.item.clone()));
        self.inserted
            .extend(self.cards.iter().map(|card| (card.kind, card.seq)));
    }
}

pub(in crate::commands::agent::watch_web::messages) fn cards_from_sources(
    proposals: &[ProposalItem],
    todos: &[AgentTodo],
    peer_out_messages: &[WatchWebPeerOutMessage],
    additional_cards: &[TimedCard],
) -> Vec<TimedCard> {
    let mut cards = Vec::new();
    cards.extend(proposals.iter().map(|proposal| {
        TimedCard::new(
            CardKind::Proposal,
            Some(proposal.created_at),
            proposal.seq,
            is_pending_card(&proposal.item),
            proposal.item.clone(),
        )
    }));
    cards.extend(todos.iter().map(|todo| {
        let item = super::super::pending_cards::todo_chat_item(todo.clone());
        TimedCard::new(
            CardKind::Todo,
            Some(todo.created_at),
            todo.seq,
            is_pending_card(&item),
            item,
        )
    }));
    cards.extend(peer_out_messages.iter().map(|message| {
        TimedCard::new(
            CardKind::PeerOut,
            Some(message.sent_at),
            message.id,
            false,
            ChatItem::Peer {
                direction: PeerDirection::To,
                session_id: message.to_session_id.clone(),
                session_title: None,
                content: vec![UserContentPart::Text {
                    text: message.content.clone(),
                }],
                timestamp: Some(message.sent_at.to_rfc3339()),
                failed: message.failed,
            },
        )
    }));
    cards.extend_from_slice(additional_cards);
    cards
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use chrono::{DateTime, Utc};
    use indoc::indoc;
    use serde_json::json;

    use super::*;
    use crate::commands::agent::proposal::{ProposalAnswer, ProposalOption};
    use crate::commands::agent::store::{
        PermissionRequestData, ProposalResolution, TodoResolution, WithdrawalReason,
    };
    use crate::commands::agent::watch_web::messages::ToolOperation;
    use crate::commands::agent::watch_web::messages::parser::claude::{
        ParserAdditions, parse_with_queued_prompts_and_peer_out_messages_and_proposals,
    };
    use crate::commands::agent::watch_web::messages::parser::codex::CodexParserState;

    fn timestamp(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value)
            .expect("test timestamp should parse")
            .with_timezone(&Utc)
    }

    #[rstest::rstest]
    #[case::session_ended(
        Some(WithdrawalReason::SessionEnded),
        Some(TodoResolution::Withdrawn),
        Some("2026-06-01T12:06:00+00:00")
    )]
    #[case::worktree_cleanup(
        Some(WithdrawalReason::WorktreeCleanup),
        Some(TodoResolution::Withdrawn),
        None
    )]
    #[case::manual(Some(WithdrawalReason::Manual), Some(TodoResolution::Withdrawn), None)]
    #[case::legacy_null(None, Some(TodoResolution::Withdrawn), None)]
    #[case::completed(None, Some(TodoResolution::Completed), None)]
    fn todo_chat_item_shows_session_end_time_only_for_session_end_withdrawals(
        #[case] withdrawal_reason: Option<WithdrawalReason>,
        #[case] resolution: Option<TodoResolution>,
        #[case] expected_session_ended_at: Option<&str>,
    ) {
        let now = timestamp("2026-06-01T12:06:00Z");
        let todo = AgentTodo {
            session_id: "fixture-session".to_string(),
            seq: 1,
            title: "Task".to_string(),
            detail: None,
            folded: false,
            added_folded: false,
            created_at: timestamp("2026-06-01T12:01:00Z"),
            completed_at: Some(now),
            resolution,
            withdrawal_reason,
            comment: None,
        };

        let actual = cards_from_sources(&[], &[todo], &[], &[]).remove(0).item;

        assert_eq!(
            actual,
            ChatItem::Todo {
                seq: 1,
                title: "Task".to_string(),
                detail: None,
                folded: false,
                added_folded: false,
                completed: true,
                resolution,
                session_ended_at: expected_session_ended_at.map(str::to_string),
                comment: None,
            },
        );
    }

    #[test]
    fn tail_window_keeps_pending_cards_and_recent_resolved_cards() {
        let cutoff = timestamp("2026-06-01T12:00:00Z");
        let filtered = filter_additional_cards_after_tail_window(
            &[
                TimedCard::new(
                    CardKind::PermissionDenied,
                    Some(cutoff - chrono::Duration::seconds(1)),
                    1,
                    false,
                    ChatItem::PermissionDenied {
                        seq: 1,
                        tool_use_id: None,
                        tool: "Bash".to_string(),
                        input_summary: "old request".to_string(),
                        command: None,
                        reason: None,
                        retryable: true,
                        resolved: true,
                        resolution: None,
                    },
                ),
                TimedCard::new(
                    CardKind::PermissionDenied,
                    Some(cutoff - chrono::Duration::seconds(1)),
                    5,
                    false,
                    ChatItem::PermissionDenied {
                        seq: 5,
                        tool_use_id: None,
                        tool: "Bash".to_string(),
                        input_summary: "unclassified request".to_string(),
                        command: None,
                        reason: Some("Classifier unavailable".to_string()),
                        retryable: false,
                        resolved: false,
                        resolution: None,
                    },
                ),
                TimedCard::new(
                    CardKind::PermissionDenied,
                    Some(cutoff - chrono::Duration::seconds(1)),
                    2,
                    true,
                    ChatItem::PermissionDenied {
                        seq: 2,
                        tool_use_id: None,
                        tool: "Bash".to_string(),
                        input_summary: "pending request".to_string(),
                        command: None,
                        reason: None,
                        retryable: true,
                        resolved: false,
                        resolution: None,
                    },
                ),
                TimedCard::new(
                    CardKind::PermissionDenied,
                    Some(cutoff + chrono::Duration::seconds(1)),
                    3,
                    false,
                    ChatItem::PermissionDenied {
                        seq: 3,
                        tool_use_id: None,
                        tool: "Bash".to_string(),
                        input_summary: "recent request".to_string(),
                        command: None,
                        reason: None,
                        retryable: true,
                        resolved: true,
                        resolution: None,
                    },
                ),
                TimedCard::new(
                    CardKind::Permission,
                    None,
                    4,
                    true,
                    ChatItem::Permission {
                        request_id: Some("fixture-request".to_string()),
                        tool: "Bash".to_string(),
                        description: "Waiting for permission".to_string(),
                        command: None,
                    },
                ),
            ],
            cutoff,
        );

        assert_eq!(
            filtered
                .iter()
                .map(|card| {
                    (
                        card.kind,
                        card.created_at,
                        card.seq,
                        card.awaiting_user,
                        card.item.clone(),
                    )
                })
                .collect::<Vec<_>>(),
            vec![
                (
                    CardKind::PermissionDenied,
                    Some(cutoff - chrono::Duration::seconds(1)),
                    2,
                    true,
                    ChatItem::PermissionDenied {
                        seq: 2,
                        tool_use_id: None,
                        tool: "Bash".to_string(),
                        input_summary: "pending request".to_string(),
                        command: None,
                        reason: None,
                        retryable: true,
                        resolved: false,
                        resolution: None,
                    },
                ),
                (
                    CardKind::PermissionDenied,
                    Some(cutoff + chrono::Duration::seconds(1)),
                    3,
                    false,
                    ChatItem::PermissionDenied {
                        seq: 3,
                        tool_use_id: None,
                        tool: "Bash".to_string(),
                        input_summary: "recent request".to_string(),
                        command: None,
                        reason: None,
                        retryable: true,
                        resolved: true,
                        resolution: None,
                    },
                ),
                (
                    CardKind::Permission,
                    None,
                    4,
                    true,
                    ChatItem::Permission {
                        request_id: Some("fixture-request".to_string()),
                        tool: "Bash".to_string(),
                        description: "Waiting for permission".to_string(),
                        command: None,
                    },
                ),
            ],
        );
    }

    #[test]
    fn claude_and_codex_place_every_card_kind_with_the_same_timeline() {
        let proposals = [
            ProposalItem {
                seq: 1,
                created_at: timestamp("2026-06-01T12:01:00Z"),
                item: ChatItem::Proposal {
                    seq: 1,
                    title: "A resolved proposal".to_string(),
                    summary: None,
                    options: vec![ProposalOption {
                        label: "Option A".to_string(),
                        description: None,
                        pros: Vec::new(),
                        cons: Vec::new(),
                        recommended: false,
                    }],
                    answer: Some(ProposalAnswer {
                        choice: Some(0),
                        comment: None,
                    }),
                    resolved: true,
                    resolution: None,
                    session_ended_at: None,
                    comment: None,
                },
            },
            ProposalItem {
                seq: 4,
                created_at: timestamp("2026-06-01T12:00:30Z"),
                item: ChatItem::Proposal {
                    seq: 4,
                    title: "A withdrawn proposal".to_string(),
                    summary: None,
                    options: Vec::new(),
                    answer: None,
                    resolved: true,
                    resolution: Some(ProposalResolution::Withdrawn),
                    session_ended_at: None,
                    comment: None,
                },
            },
            ProposalItem {
                seq: 2,
                created_at: timestamp("2026-06-01T12:00:10Z"),
                item: ChatItem::Proposal {
                    seq: 2,
                    title: "A pending proposal".to_string(),
                    summary: None,
                    options: vec![ProposalOption {
                        label: "Option B".to_string(),
                        description: None,
                        pros: Vec::new(),
                        cons: Vec::new(),
                        recommended: false,
                    }],
                    answer: None,
                    resolved: false,
                    resolution: None,
                    session_ended_at: None,
                    comment: None,
                },
            },
            ProposalItem {
                seq: 3,
                created_at: timestamp("2026-06-01T12:00:30Z"),
                item: ChatItem::Proposal {
                    seq: 3,
                    title: "A later pending proposal".to_string(),
                    summary: None,
                    options: vec![ProposalOption {
                        label: "Option C".to_string(),
                        description: None,
                        pros: Vec::new(),
                        cons: Vec::new(),
                        recommended: false,
                    }],
                    answer: None,
                    resolved: false,
                    resolution: None,
                    session_ended_at: None,
                    comment: None,
                },
            },
        ];
        let todos = [
            AgentTodo {
                session_id: "fixture-session".to_string(),
                seq: 1,
                title: "A completed todo".to_string(),
                detail: None,
                folded: false,
                added_folded: false,
                created_at: timestamp("2026-06-01T12:02:00Z"),
                completed_at: Some(timestamp("2026-06-01T12:07:00Z")),
                resolution: Some(TodoResolution::Completed),
                withdrawal_reason: None,
                comment: None,
            },
            AgentTodo {
                session_id: "fixture-session".to_string(),
                seq: 2,
                title: "A pending todo".to_string(),
                detail: None,
                folded: true,
                added_folded: true,
                created_at: timestamp("2026-06-01T12:00:20Z"),
                completed_at: None,
                resolution: None,
                withdrawal_reason: None,
                comment: None,
            },
            AgentTodo {
                session_id: "fixture-session".to_string(),
                seq: 3,
                title: "A withdrawn todo".to_string(),
                detail: None,
                folded: false,
                added_folded: false,
                created_at: timestamp("2026-06-01T12:04:30Z"),
                completed_at: Some(timestamp("2026-06-01T12:08:00Z")),
                resolution: Some(TodoResolution::Withdrawn),
                withdrawal_reason: Some(WithdrawalReason::Manual),
                comment: None,
            },
        ];
        let peer_out_messages = [WatchWebPeerOutMessage {
            id: 1,
            from_session_id: "fixture-session".to_string(),
            to_session_id: "fixture-peer".to_string(),
            content: "A peer message".to_string(),
            sent_at: timestamp("2026-06-01T12:03:00Z"),
            failed: false,
        }];
        let additional_cards = [
            TimedCard::new(
                CardKind::PermissionDenied,
                Some(timestamp("2026-06-01T12:04:00Z")),
                1,
                false,
                ChatItem::PermissionDenied {
                    seq: 1,
                    tool_use_id: None,
                    tool: "Read".to_string(),
                    input_summary: "A sample file".to_string(),
                    command: None,
                    reason: Some("A resolved denial".to_string()),
                    retryable: true,
                    resolved: true,
                    resolution: None,
                },
            ),
            TimedCard::new(
                CardKind::PermissionDenied,
                Some(timestamp("2026-06-01T12:02:30Z")),
                2,
                true,
                ChatItem::PermissionDenied {
                    seq: 2,
                    tool_use_id: None,
                    tool: "Write".to_string(),
                    input_summary: "Another sample file".to_string(),
                    command: None,
                    reason: Some("A pending denial".to_string()),
                    retryable: true,
                    resolved: false,
                    resolution: None,
                },
            ),
            TimedCard::new(
                CardKind::Permission,
                None,
                0,
                true,
                ChatItem::Permission {
                    request_id: Some("fixture-permission-request".to_string()),
                    tool: "Permission fallback".to_string(),
                    description: "Waiting for permission".to_string(),
                    command: None,
                },
            ),
        ];
        let cards = cards_from_sources(&proposals, &todos, &peer_out_messages, &additional_cards);
        let permission = PermissionRequestData {
            tool_name: Some("Bash".to_string()),
            tool_input: serde_json::json!({"command": "a sample command"}),
            pending: true,
            requested_at: None,
        };
        let claude_transcript = indoc! {r#"
            {"uuid":"fixture-before","parentUuid":null,"timestamp":"2026-06-01T12:00:00Z","type":"assistant","message":{"content":[{"type":"text","text":"before"}]}}
            {"uuid":"fixture-after","parentUuid":"fixture-before","timestamp":"2026-06-01T12:05:00Z","type":"assistant","message":{"content":[{"type":"text","text":"after"}]}}
            {"uuid":"fixture-permission","parentUuid":"fixture-after","timestamp":"2026-06-01T12:06:00Z","type":"assistant","message":{"content":[{"type":"tool_use","id":"fixture-permission-call","name":"Bash","input":{"command":"a sample command"}}]}}
        "#};
        let codex_transcript = indoc! {r#"
            {"type":"response_item","timestamp":"2026-06-01T12:00:00Z","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"before"}]}}
            {"type":"response_item","timestamp":"2026-06-01T12:05:00Z","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"after"}]}}
            {"type":"response_item","timestamp":"2026-06-01T12:06:00Z","payload":{"type":"custom_tool_call","call_id":"fixture-permission-call","name":"Bash","input":{"command":"a sample command"}}}
        "#};
        let (claude_messages, _, _) =
            parse_with_queued_prompts_and_peer_out_messages_and_proposals(
                Cursor::new(claude_transcript),
                timestamp("2026-06-01T12:07:00Z"),
                ParserAdditions {
                    session_id: "fixture-session",
                    parent: None,
                    pending_tool: Some(&permission),
                    user_marker: None,
                    queued_prompts: &[],
                    peer_out_messages: &peer_out_messages,
                    proposals: &proposals,
                    todos: &todos,
                    additional_cards: &additional_cards,
                },
            )
            .expect("Claude transcript should render");
        let mut codex_parser = CodexParserState::new();
        codex_parser
            .append(Cursor::new(codex_transcript))
            .expect("Codex transcript should parse");
        let (codex_messages, _) = codex_parser
            .render_with_placement_cards(None, &cards, Some(&permission))
            .expect("Codex transcript should render");
        let expected_claude = vec![
            ChatItem::Assistant {
                id: Some("fixture-before".to_string()),
                text: "before".to_string(),
                timestamp: Some("2026-06-01T12:00:00+00:00".to_string()),
            },
            proposals[1].item.clone(),
            proposals[0].item.clone(),
            ChatItem::Todo {
                seq: 1,
                title: "A completed todo".to_string(),
                detail: None,
                folded: false,
                added_folded: false,
                completed: true,
                resolution: Some(TodoResolution::Completed),
                session_ended_at: None,
                comment: None,
            },
            ChatItem::Peer {
                direction: PeerDirection::To,
                session_id: "fixture-peer".to_string(),
                session_title: None,
                content: vec![UserContentPart::Text {
                    text: "A peer message".to_string(),
                }],
                timestamp: Some("2026-06-01T12:03:00+00:00".to_string()),
                failed: false,
            },
            additional_cards[0].item.clone(),
            ChatItem::Todo {
                seq: 3,
                title: "A withdrawn todo".to_string(),
                detail: None,
                folded: false,
                added_folded: false,
                completed: true,
                resolution: Some(TodoResolution::Withdrawn),
                session_ended_at: None,
                comment: None,
            },
            ChatItem::Assistant {
                id: Some("fixture-after".to_string()),
                text: "after".to_string(),
                timestamp: Some("2026-06-01T12:05:00+00:00".to_string()),
            },
            proposals[2].item.clone(),
            ChatItem::Todo {
                seq: 2,
                title: "A pending todo".to_string(),
                detail: None,
                folded: true,
                added_folded: true,
                completed: false,
                resolution: None,
                session_ended_at: None,
                comment: None,
            },
            proposals[3].item.clone(),
            additional_cards[1].item.clone(),
            ChatItem::Permission {
                request_id: None,
                tool: "Bash".to_string(),
                description: String::new(),
                command: Some("a sample command".to_string()),
            },
        ];
        let expected_codex = expected_claude
            .iter()
            .cloned()
            .map(|item| match item {
                ChatItem::Assistant {
                    text, timestamp, ..
                } => ChatItem::Assistant {
                    id: None,
                    text,
                    timestamp,
                },
                item => item,
            })
            .collect::<Vec<_>>();

        assert_eq!(
            (claude_messages, codex_messages),
            (expected_claude, expected_codex)
        );
    }

    #[test]
    fn pending_proposal_and_todo_split_tool_summaries_at_creation_for_both_engines() {
        let calls = [
            ("2026-06-01T12:00:00Z", "fixture command one"),
            ("2026-06-01T12:02:00Z", "fixture command two"),
            ("2026-06-01T12:02:30Z", "fixture command three"),
            ("2026-06-01T12:04:00Z", "fixture command four"),
            ("2026-06-01T12:04:30Z", "fixture command five"),
            ("2026-06-01T12:05:00Z", "fixture command six"),
        ];
        let mut claude_records = Vec::new();
        let mut parent_uuid = serde_json::Value::Null;
        let mut codex_records = Vec::new();
        for (index, (call_timestamp, command)) in calls.iter().enumerate() {
            let call_id = format!("fixture-call-{index}");
            let assistant_uuid = format!("fixture-assistant-{index}");
            let result_uuid = format!("fixture-result-{index}");
            claude_records.push(
                json!({
                    "uuid": assistant_uuid.clone(),
                    "parentUuid": parent_uuid.clone(),
                    "timestamp": call_timestamp,
                    "type": "assistant",
                    "message": {
                        "content": [{
                            "type": "tool_use",
                            "id": call_id.clone(),
                            "name": "Bash",
                            "input": {"command": command},
                        }],
                    },
                })
                .to_string(),
            );
            claude_records.push(
                json!({
                    "uuid": result_uuid.clone(),
                    "parentUuid": assistant_uuid.clone(),
                    "timestamp": call_timestamp,
                    "type": "user",
                    "message": {
                        "content": [{
                            "type": "tool_result",
                            "tool_use_id": call_id.clone(),
                            "content": "Fixture output",
                        }],
                    },
                })
                .to_string(),
            );
            parent_uuid = json!(result_uuid);
            codex_records.push(
                json!({
                    "type": "response_item",
                    "timestamp": call_timestamp,
                    "payload": {
                        "type": "custom_tool_call",
                        "call_id": call_id.clone(),
                        "name": "exec",
                        "input": command,
                    },
                })
                .to_string(),
            );
            codex_records.push(
                json!({
                    "type": "response_item",
                    "timestamp": call_timestamp,
                    "payload": {
                        "type": "custom_tool_call_output",
                        "call_id": call_id.clone(),
                        "output": "Fixture output",
                    },
                })
                .to_string(),
            );
        }
        let claude_transcript = claude_records.join("\n");
        let codex_transcript = codex_records.join("\n");

        let proposal_item = |answer: Option<ProposalAnswer>| {
            let resolved = answer.is_some();
            ChatItem::Proposal {
                seq: 41,
                title: "Choose a fixture option".to_string(),
                summary: None,
                options: vec![ProposalOption {
                    label: "Fixture option".to_string(),
                    description: None,
                    pros: Vec::new(),
                    cons: Vec::new(),
                    recommended: false,
                }],
                answer,
                resolved,
                resolution: None,
                session_ended_at: None,
                comment: None,
            }
        };
        let pending_proposals = [ProposalItem {
            seq: 41,
            created_at: timestamp("2026-06-01T12:01:00Z"),
            item: proposal_item(None),
        }];
        let resolved_proposals = [ProposalItem {
            seq: 41,
            created_at: timestamp("2026-06-01T12:01:00Z"),
            item: proposal_item(Some(ProposalAnswer {
                choice: Some(0),
                comment: None,
            })),
        }];
        let pending_todos = [AgentTodo {
            session_id: "fixture-session".to_string(),
            seq: 52,
            title: "Complete a fixture task".to_string(),
            detail: None,
            folded: true,
            added_folded: true,
            created_at: timestamp("2026-06-01T12:03:00Z"),
            completed_at: None,
            resolution: None,
            withdrawal_reason: None,
            comment: None,
        }];
        let resolved_todos = [AgentTodo {
            completed_at: Some(timestamp("2026-06-01T12:03:30Z")),
            resolution: Some(TodoResolution::Completed),
            ..pending_todos[0].clone()
        }];
        let pending_permission = [TimedCard::new(
            CardKind::Permission,
            Some(timestamp("2026-06-01T12:02:15Z")),
            63,
            true,
            ChatItem::Permission {
                request_id: Some("fixture-permission".to_string()),
                tool: "Bash".to_string(),
                description: "Fixture permission".to_string(),
                command: Some("fixture command".to_string()),
            },
        )];
        let render_claude = |proposals: &[ProposalItem], todos: &[AgentTodo]| {
            parse_with_queued_prompts_and_peer_out_messages_and_proposals(
                Cursor::new(claude_transcript.as_str()),
                timestamp("2026-06-01T12:06:00Z"),
                ParserAdditions {
                    session_id: "fixture-session",
                    parent: None,
                    pending_tool: None,
                    user_marker: None,
                    queued_prompts: &[],
                    peer_out_messages: &[],
                    proposals,
                    todos,
                    additional_cards: &pending_permission,
                },
            )
            .expect("Claude transcript should render")
            .0
        };
        let mut codex_parser = CodexParserState::new();
        codex_parser
            .append(Cursor::new(codex_transcript.as_str()))
            .expect("Codex transcript should parse");
        let render_codex = |proposals: &[ProposalItem], todos: &[AgentTodo]| {
            let cards = cards_from_sources(proposals, todos, &[], &pending_permission);
            codex_parser
                .render_with_placement_cards(None, &cards, None)
                .expect("Codex transcript should render")
                .0
        };
        let claude_pending = render_claude(&pending_proposals, &pending_todos);
        let claude_resolved = render_claude(&resolved_proposals, &resolved_todos);
        let codex_pending = render_codex(&pending_proposals, &pending_todos);
        let codex_resolved = render_codex(&resolved_proposals, &resolved_todos);
        let summary = |tool: &str, at: &str, targets: &[&str]| ChatItem::ToolSummary {
            summary: format!("{tool} ×{}", targets.len()),
            operations: targets
                .iter()
                .map(|target| ToolOperation {
                    tool: tool.to_string(),
                    target: Some((*target).to_string()),
                    failed: false,
                    failure: None,
                })
                .collect(),
            timestamp: Some(timestamp(at).to_rfc3339()),
        };
        let permission_item = pending_permission[0].item.clone();
        let pending_proposal_item = pending_proposals[0].item.clone();
        let resolved_proposal_item = resolved_proposals[0].item.clone();
        let pending_todo_item = ChatItem::Todo {
            seq: 52,
            title: "Complete a fixture task".to_string(),
            detail: None,
            folded: true,
            added_folded: true,
            completed: false,
            resolution: None,
            session_ended_at: None,
            comment: None,
        };
        let resolved_todo_item = ChatItem::Todo {
            seq: 52,
            title: "Complete a fixture task".to_string(),
            detail: None,
            folded: true,
            added_folded: true,
            completed: true,
            resolution: Some(TodoResolution::Completed),
            session_ended_at: None,
            comment: None,
        };
        let claude_summaries = [
            summary("Bash", "2026-06-01T12:00:00Z", &["fixture command one"]),
            summary(
                "Bash",
                "2026-06-01T12:02:00Z",
                &["fixture command two", "fixture command three"],
            ),
            summary(
                "Bash",
                "2026-06-01T12:04:00Z",
                &[
                    "fixture command four",
                    "fixture command five",
                    "fixture command six",
                ],
            ),
        ];
        let codex_summaries = [
            summary("exec", "2026-06-01T12:00:00Z", &["fixture command one"]),
            summary(
                "exec",
                "2026-06-01T12:02:00Z",
                &["fixture command two", "fixture command three"],
            ),
            summary(
                "exec",
                "2026-06-01T12:04:00Z",
                &[
                    "fixture command four",
                    "fixture command five",
                    "fixture command six",
                ],
            ),
        ];

        assert_eq!(
            (
                claude_pending,
                claude_resolved,
                codex_pending,
                codex_resolved
            ),
            (
                vec![
                    claude_summaries[0].clone(),
                    claude_summaries[1].clone(),
                    claude_summaries[2].clone(),
                    pending_proposal_item.clone(),
                    permission_item.clone(),
                    pending_todo_item.clone(),
                ],
                vec![
                    claude_summaries[0].clone(),
                    resolved_proposal_item,
                    claude_summaries[1].clone(),
                    resolved_todo_item.clone(),
                    claude_summaries[2].clone(),
                    permission_item.clone(),
                ],
                vec![
                    codex_summaries[0].clone(),
                    codex_summaries[1].clone(),
                    codex_summaries[2].clone(),
                    pending_proposal_item,
                    permission_item.clone(),
                    pending_todo_item,
                ],
                vec![
                    codex_summaries[0].clone(),
                    resolved_proposals[0].item.clone(),
                    codex_summaries[1].clone(),
                    resolved_todo_item,
                    codex_summaries[2].clone(),
                    permission_item,
                ],
            ),
        );
    }
}
