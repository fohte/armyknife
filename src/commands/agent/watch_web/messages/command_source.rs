use super::{ChatItem, UserContentPart};

pub(super) fn contains_markdown_source(messages: &[ChatItem], expected: &str) -> bool {
    messages
        .iter()
        .any(|message| message_contains_markdown_source(message, expected))
}

fn message_contains_markdown_source(message: &ChatItem, expected: &str) -> bool {
    match message {
        ChatItem::User { text, .. }
        | ChatItem::Assistant { text, .. }
        | ChatItem::Narration { text, .. } => text == expected,
        ChatItem::QueuedUser { content, .. }
        | ChatItem::UserWithContent { content, .. }
        | ChatItem::Peer { content, .. } => content_contains_markdown_source(content, expected),
        ChatItem::SubagentReport { text, .. } => text == expected,
        ChatItem::Question { questions, .. } => questions.iter().any(|question| {
            question.question == expected
                || question.choices.iter().any(|choice| {
                    choice.label == expected
                        || choice
                            .description
                            .as_deref()
                            .is_some_and(|description| description == expected)
                })
        }),
        ChatItem::Proposal {
            summary,
            options,
            answer,
            comment,
            ..
        } => {
            summary.as_deref() == Some(expected)
                || comment.as_deref() == Some(expected)
                || answer.as_ref().and_then(|answer| answer.comment.as_deref()) == Some(expected)
                || options
                    .iter()
                    .any(|option| option.description.as_deref() == Some(expected))
        }
        ChatItem::Todo {
            detail, comment, ..
        } => detail.as_deref() == Some(expected) || comment.as_deref() == Some(expected),
        ChatItem::Event { .. }
        | ChatItem::UntilDoneResultEvent { .. }
        | ChatItem::LaterUntilDoneEvent { .. }
        | ChatItem::TodoResolutionEvent { .. }
        | ChatItem::FileAttachment { .. }
        | ChatItem::Thinking { .. }
        | ChatItem::ToolSummary { .. }
        | ChatItem::ToolSummaryWithThinking { .. }
        | ChatItem::ToolInProgress { .. }
        | ChatItem::ToolInProgressWithThinking { .. }
        | ChatItem::ToolInProgressResting { .. }
        | ChatItem::Permission { .. }
        | ChatItem::PermissionWithThinking { .. }
        | ChatItem::PermissionDenied { .. } => false,
    }
}

fn content_contains_markdown_source(content: &[UserContentPart], expected: &str) -> bool {
    content.iter().any(|part| match part {
        UserContentPart::Text { text } => text == expected,
        UserContentPart::Image { .. } | UserContentPart::File { .. } => false,
    })
}

#[cfg(test)]
mod tests {
    use crate::commands::agent::proposal::{ProposalAnswer, ProposalOption};
    use crate::commands::agent::store::ProposalResolution;

    use super::super::{ChatItem, PeerDirection, QuestionChoice, QuestionPrompt, UserContentPart};
    use super::contains_markdown_source;

    #[test]
    fn finds_markdown_source_in_rendered_message_and_card_fields() {
        let messages = vec![
            ChatItem::Assistant {
                id: None,
                text: "assistant text".to_string(),
                timestamp: None,
            },
            ChatItem::Narration {
                text: "narration text".to_string(),
                thinking_duration_ms: Some(42),
                timestamp: None,
            },
            ChatItem::Thinking {
                text: "thinking text".to_string(),
                thinking_duration_ms: Some(58),
            },
            ChatItem::User {
                id: None,
                text: "user text".to_string(),
                rewind_id: None,
                queued_prompt_id: None,
                timestamp: None,
                from: None,
            },
            ChatItem::Peer {
                direction: PeerDirection::From,
                session_id: "peer-session".to_string(),
                session_title: None,
                content: vec![UserContentPart::Text {
                    text: "peer text".to_string(),
                }],
                timestamp: None,
                failed: false,
            },
            ChatItem::SubagentReport {
                agent_id: "agent-id".to_string(),
                agent_name: "Agent".to_string(),
                description: None,
                text: "subagent text".to_string(),
                timestamp: None,
            },
            ChatItem::Question {
                request_id: None,
                cancelled: false,
                questions: vec![QuestionPrompt {
                    header: None,
                    question: "question text".to_string(),
                    choices: vec![QuestionChoice {
                        label: "choice label".to_string(),
                        description: Some("choice description".to_string()),
                    }],
                    multi_select: false,
                    answer: None,
                }],
                timestamp: None,
            },
            ChatItem::Proposal {
                seq: 1,
                title: "proposal title".to_string(),
                summary: Some("proposal summary".to_string()),
                options: vec![ProposalOption {
                    label: "proposal option label".to_string(),
                    description: Some("proposal option description".to_string()),
                    pros: Vec::new(),
                    cons: Vec::new(),
                    recommended: false,
                }],
                answer: Some(ProposalAnswer {
                    choice: Some(0),
                    comment: Some("proposal answer".to_string()),
                }),
                resolved: true,
                resolution: Some(ProposalResolution::Withdrawn),
                session_ended_at: None,
                comment: Some("proposal withdrawal".to_string()),
            },
            ChatItem::Todo {
                seq: 2,
                title: "todo title".to_string(),
                detail: Some("todo detail".to_string()),
                folded: false,
                added_folded: false,
                completed: false,
                resolution: None,
                session_ended_at: None,
                comment: Some("todo comment".to_string()),
            },
        ];
        let sources = [
            "assistant text",
            "narration text",
            "thinking text",
            "user text",
            "peer text",
            "subagent text",
            "question text",
            "choice label",
            "choice description",
            "proposal summary",
            "proposal option description",
            "proposal answer",
            "proposal withdrawal",
            "todo detail",
            "todo comment",
            "proposal option label",
        ];

        assert_eq!(
            sources
                .iter()
                .map(|source| contains_markdown_source(&messages, source))
                .collect::<Vec<_>>(),
            [
                true, true, false, true, true, true, true, true, true, true, true, true, true,
                true, true, false,
            ],
        );
    }
}
