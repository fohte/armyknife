use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use super::FileAttachmentOrigin;
use super::epoch_cursor::MessageEpochCursor;
use super::{ChatItem, ConversationResponse};

const AROUND_MESSAGE_RADIUS: usize = 20;

pub(super) fn apply(conversation: &mut ConversationResponse, message_id: &str) -> bool {
    let Some(index) = conversation
        .messages
        .iter()
        .position(|message| has_id(message, message_id))
    else {
        return false;
    };

    let source_total = conversation.total;
    let mut start = index.saturating_sub(AROUND_MESSAGE_RADIUS);
    let end = index
        .saturating_add(AROUND_MESSAGE_RADIUS + 1)
        .min(conversation.messages.len());
    while start < end && is_stored_attachment(&conversation.messages[start]) {
        start += 1;
    }
    let messages = conversation.messages[start..end].to_vec();
    let relative_active_question_index = conversation.messages[start..]
        .iter()
        .rposition(|message| matches!(message, ChatItem::Question { .. }));
    let epoch = MessageEpochCursor::from_messages(&messages).and_then(|cursor| cursor.encode());
    let uses_epoch = epoch.is_some();
    if uses_epoch {
        conversation.rebase_image_sources(start, end);
    } else {
        conversation
            .message_image_sources
            .retain(|index, _| start <= *index && *index < end);
    }
    conversation.messages = messages;
    conversation.start = if uses_epoch { 0 } else { start };
    conversation.total = if uses_epoch {
        source_total.saturating_sub(start)
    } else {
        source_total
    };
    conversation.newer_count = Some(source_total.saturating_sub(end));
    conversation.epoch = epoch.clone();
    conversation.older_cursor = (start > 0).then_some(epoch).flatten();
    conversation.active_question_index =
        relative_active_question_index.map(|index| if uses_epoch { index } else { start + index });
    let (stable_start, stable_end, stable_digest) =
        ConversationResponse::stable_range(0, &conversation.messages);
    conversation.stable_start =
        stable_start.map(|index| if uses_epoch { index } else { start + index });
    conversation.stable_end =
        stable_end.map(|index| if uses_epoch { index } else { start + index });
    conversation.stable_digest = stable_digest;
    true
}

pub(super) fn not_found_response() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(MessageNotFound {
            error: "message_not_found",
        }),
    )
        .into_response()
}

#[derive(Serialize)]
struct MessageNotFound {
    error: &'static str,
}

fn has_id(item: &ChatItem, target: &str) -> bool {
    match item {
        ChatItem::User { id, .. }
        | ChatItem::UserWithContent { id, .. }
        | ChatItem::Assistant { id, .. } => id.as_deref() == Some(target),
        ChatItem::Proposal { seq, .. } => target == format!("proposal-{seq}"),
        ChatItem::Todo { seq, .. } => target == format!("todo-{seq}"),
        _ => false,
    }
}

fn is_stored_attachment(item: &ChatItem) -> bool {
    matches!(
        item,
        ChatItem::FileAttachment {
            origin: FileAttachmentOrigin::Stored,
            ..
        }
    )
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use axum::http::StatusCode;
    use rstest::rstest;

    use super::{apply, not_found_response};
    use crate::commands::agent::watch_web::messages::items::FileAttachmentOrigin;
    use crate::commands::agent::watch_web::messages::range::MessageRange;
    use crate::commands::agent::watch_web::messages::{ChatItem, ConversationResponse};

    fn message(index: usize) -> ChatItem {
        if index.is_multiple_of(2) {
            ChatItem::User {
                id: Some(format!("message-{index}")),
                text: format!("message text {index}"),
                rewind_id: None,
                queued_prompt_id: None,
                timestamp: None,
                from: None,
            }
        } else {
            ChatItem::Assistant {
                id: Some(format!("message-{index}")),
                text: format!("message text {index}"),
                timestamp: None,
            }
        }
    }

    fn conversation() -> ConversationResponse {
        let messages = (0..100).map(message).collect();
        ConversationResponse {
            total: 100,
            messages,
            ..ConversationResponse::default()
        }
    }

    fn conversation_with_stored_attachment_at(index: usize) -> ConversationResponse {
        let mut conversation = conversation();
        conversation.messages.insert(
            index,
            ChatItem::FileAttachment {
                files: Vec::new(),
                caption: None,
                origin: FileAttachmentOrigin::Stored,
                timestamp: None,
            },
        );
        conversation.total = conversation.messages.len();
        conversation
    }

    fn response_snapshot(conversation: &ConversationResponse) -> serde_json::Value {
        let mut value = serde_json::to_value(conversation).unwrap();
        for (field, placeholder) in [
            ("epoch", "epoch"),
            ("olderCursor", "epoch"),
            ("stableDigest", "digest"),
        ] {
            if value.get(field).is_some() {
                value[field] = serde_json::json!(placeholder);
            }
        }
        value
    }

    fn messages_json(messages: impl IntoIterator<Item = ChatItem>) -> serde_json::Value {
        serde_json::Value::Array(
            messages
                .into_iter()
                .map(|message| serde_json::to_value(message).unwrap())
                .collect(),
        )
    }

    fn expected_middle_around_response() -> serde_json::Value {
        serde_json::json!({
            "messages": messages_json((20..61).map(message)),
            "backgroundTasks": [],
            "start": 0,
            "total": 80,
            "hasUnansweredProposal": false,
            "activeQuestionIndex": null,
            "stableStart": 0,
            "stableEnd": 21,
            "stableDigest": "digest",
            "epoch": "epoch",
            "olderCursor": "epoch",
            "newerCount": 39,
        })
    }

    struct WindowExpectation {
        message_start: usize,
        message_end: usize,
        response_start: usize,
        total: usize,
        newer_count: Option<usize>,
        has_epoch: bool,
        has_older_cursor: bool,
        found: bool,
    }

    #[rstest]
    #[case::middle(Some(40), WindowExpectation {
        message_start: 20,
        message_end: 61,
        response_start: 0,
        total: 80,
        newer_count: Some(39),
        has_epoch: true,
        has_older_cursor: true,
        found: true,
    })]
    #[case::start(Some(0), WindowExpectation {
        message_start: 0,
        message_end: 21,
        response_start: 0,
        total: 100,
        newer_count: Some(79),
        has_epoch: true,
        has_older_cursor: false,
        found: true,
    })]
    #[case::end(Some(99), WindowExpectation {
        message_start: 79,
        message_end: 100,
        response_start: 0,
        total: 21,
        newer_count: Some(0),
        has_epoch: true,
        has_older_cursor: true,
        found: true,
    })]
    #[case::unknown(None, WindowExpectation {
        message_start: 0,
        message_end: 100,
        response_start: 0,
        total: 100,
        newer_count: None,
        has_epoch: false,
        has_older_cursor: false,
        found: false,
    })]
    fn applies_window_around_message_id(
        #[case] target_index: Option<usize>,
        #[case] expected: WindowExpectation,
    ) {
        let mut conversation = conversation();
        let message_id = target_index
            .map(|index| format!("message-{index}"))
            .unwrap_or_else(|| "missing-message".to_owned());
        let found = apply(&mut conversation, &message_id);
        let messages = (expected.message_start..expected.message_end)
            .map(|index| serde_json::to_value(message(index)).unwrap())
            .collect::<Vec<_>>();
        let mut expected_response = serde_json::json!({
            "messages": messages,
            "backgroundTasks": [],
            "start": expected.response_start,
            "total": expected.total,
            "hasUnansweredProposal": false,
            "activeQuestionIndex": null,
        });
        if expected.has_epoch {
            expected_response["epoch"] = serde_json::json!("epoch");
            expected_response["stableStart"] = serde_json::json!(0);
            expected_response["stableEnd"] =
                serde_json::json!(expected.message_end - expected.message_start - 20);
            expected_response["stableDigest"] = serde_json::json!("digest");
        }
        if expected.has_older_cursor {
            expected_response["olderCursor"] = serde_json::json!("epoch");
        }
        if let Some(newer_count) = expected.newer_count {
            expected_response["newerCount"] = serde_json::json!(newer_count);
        }

        assert_eq!(
            serde_json::json!({
                "found": found,
                "response": response_snapshot(&conversation),
            }),
            serde_json::json!({
                "found": expected.found,
                "response": expected_response,
            }),
        );
    }

    fn proposal_card(seq: i64) -> ChatItem {
        ChatItem::Proposal {
            seq,
            title: "Choose a sample option".to_owned(),
            summary: None,
            options: Vec::new(),
            answer: None,
            resolved: false,
            resolution: None,
            session_ended_at: None,
            comment: None,
        }
    }

    fn todo_card(seq: i64) -> ChatItem {
        ChatItem::Todo {
            seq,
            title: "Review a sample result".to_owned(),
            detail: None,
            folded: false,
            added_folded: false,
            completed: false,
            resolution: None,
            session_ended_at: None,
            comment: None,
        }
    }

    #[rstest]
    #[case::proposal("proposal-3", proposal_card(3))]
    #[case::todo("todo-3", todo_card(3))]
    fn applies_window_around_card_id(#[case] card_id: &str, #[case] card: ChatItem) {
        let mut conversation = conversation();
        conversation.messages[40] = card;
        let mut expected_response = expected_middle_around_response();
        expected_response["messages"] = messages_json(conversation.messages[20..61].to_vec());

        let found = apply(&mut conversation, card_id);

        assert_eq!(
            serde_json::json!({
                "found": found,
                "response": response_snapshot(&conversation),
            }),
            serde_json::json!({
                "found": true,
                "response": expected_response,
            }),
        );
    }

    #[rstest]
    #[case::other_kind("todo-3")]
    #[case::other_seq("proposal-4")]
    #[case::without_a_kind("3")]
    fn finds_nothing_for_an_id_that_names_no_card(#[case] card_id: &str) {
        let mut conversation = conversation();
        conversation.messages[40] = proposal_card(3);
        let expected_response = response_snapshot(&conversation);

        let found = apply(&mut conversation, card_id);

        assert_eq!(
            (found, response_snapshot(&conversation)),
            (false, expected_response),
        );
    }

    #[test]
    fn around_window_supports_fetching_newer_messages() {
        let mut around = conversation();
        let found = apply(&mut around, "message-40");
        let epoch = around.epoch.clone().unwrap();

        let mut newer = conversation();
        newer.apply_range(MessageRange {
            from: Some(41),
            epoch: Some(epoch.clone()),
            ..MessageRange::default()
        });
        assert_eq!(
            serde_json::json!({
                "found": found,
                "around": response_snapshot(&around),
                "newer": response_snapshot(&newer),
            }),
            serde_json::json!({
                "found": true,
                "around": expected_middle_around_response(),
                "newer": {
                    "messages": messages_json((61..100).map(message)),
                    "backgroundTasks": [],
                    "start": 41,
                    "total": 80,
                    "hasUnansweredProposal": false,
                    "activeQuestionIndex": null,
                    "stableStart": 41,
                    "stableEnd": 60,
                    "stableDigest": "digest",
                    "epoch": "epoch",
                    "olderCursor": "epoch",
                },
            }),
        );
    }

    #[test]
    fn around_window_supports_fetching_older_messages() {
        let mut around = conversation();
        let found = apply(&mut around, "message-40");
        let epoch = around.epoch.clone().unwrap();
        let older_cursor = around.older_cursor.clone().unwrap();

        let mut older = conversation();
        older.apply_range(MessageRange {
            limit: Some(20),
            epoch: Some(epoch),
            older_cursor: Some(older_cursor),
            ..MessageRange::default()
        });

        assert_eq!(
            serde_json::json!({
                "found": found,
                "around": response_snapshot(&around),
                "older": response_snapshot(&older),
            }),
            serde_json::json!({
                "found": true,
                "around": expected_middle_around_response(),
                "older": {
                    "messages": messages_json((0..20).map(message)),
                    "backgroundTasks": [],
                    "start": 0,
                    "total": 100,
                    "hasUnansweredProposal": false,
                    "activeQuestionIndex": null,
                },
            }),
        );
    }

    #[test]
    fn stored_attachment_outside_the_around_window_keeps_epoch_pages_aligned() {
        let mut around = conversation_with_stored_attachment_at(21);
        let found = apply(&mut around, "message-40");
        let epoch = around.epoch.clone().unwrap();

        let mut newer = conversation();
        newer.apply_range(MessageRange {
            from: Some(around.messages.len()),
            epoch: Some(epoch),
            ..MessageRange::default()
        });

        assert_eq!(
            serde_json::json!({
                "found": found,
                "around": response_snapshot(&around),
                "newer": response_snapshot(&newer),
            }),
            serde_json::json!({
                "found": true,
                "around": {
                    "messages": messages_json((21..61).map(message)),
                    "backgroundTasks": [],
                    "start": 0,
                    "total": 79,
                    "hasUnansweredProposal": false,
                    "activeQuestionIndex": null,
                    "stableStart": 0,
                    "stableEnd": 20,
                    "stableDigest": "digest",
                    "epoch": "epoch",
                    "olderCursor": "epoch",
                    "newerCount": 39,
                },
                "newer": {
                    "messages": messages_json((61..100).map(message)),
                    "backgroundTasks": [],
                    "start": 40,
                    "total": 79,
                    "hasUnansweredProposal": false,
                    "activeQuestionIndex": null,
                    "stableStart": 40,
                    "stableEnd": 59,
                    "stableDigest": "digest",
                    "epoch": "epoch",
                    "olderCursor": "epoch",
                },
            }),
        );
    }

    #[test]
    fn stored_attachment_without_an_epoch_uses_absolute_range_coordinates() {
        let mut source = conversation_with_stored_attachment_at(80);
        let found = apply(&mut source, "message-99");
        let mut older = conversation_with_stored_attachment_at(80);
        older.apply_range(MessageRange {
            before: Some(source.start),
            limit: Some(100),
            ..MessageRange::default()
        });
        let mut tail = conversation_with_stored_attachment_at(80);
        tail.apply_range(MessageRange {
            from: Some(source.start),
            ..MessageRange::default()
        });

        let older_messages =
            (0..80)
                .map(message)
                .chain(std::iter::once(ChatItem::FileAttachment {
                    files: Vec::new(),
                    caption: None,
                    origin: FileAttachmentOrigin::Stored,
                    timestamp: None,
                }));
        assert_eq!(
            serde_json::json!({
                "found": found,
                "around": response_snapshot(&source),
                "older": response_snapshot(&older),
                "tail": response_snapshot(&tail),
            }),
            serde_json::json!({
                "found": true,
                "around": {
                    "messages": messages_json((80..100).map(message)),
                    "backgroundTasks": [],
                    "start": 81,
                    "total": 101,
                    "hasUnansweredProposal": false,
                    "activeQuestionIndex": null,
                    "newerCount": 0,
                },
                "older": {
                    "messages": messages_json(older_messages),
                    "backgroundTasks": [],
                    "start": 0,
                    "total": 101,
                    "hasUnansweredProposal": false,
                    "activeQuestionIndex": null,
                },
                "tail": {
                    "messages": messages_json((80..100).map(message)),
                    "backgroundTasks": [],
                    "start": 81,
                    "total": 101,
                    "hasUnansweredProposal": false,
                    "activeQuestionIndex": null,
                },
            }),
        );
    }

    #[test]
    fn epoch_around_rebases_image_sources_to_window_indices() {
        let image_sources = |key: &str| {
            std::collections::BTreeMap::from([(
                "/fixtures/image.png".to_owned(),
                Some(format!("/api/answer-images/{key}")),
            )])
        };
        let mut source = conversation();
        source.message_image_sources = std::collections::BTreeMap::from([
            (10, image_sources("before")),
            (21, image_sources("inside")),
            (70, image_sources("after")),
        ]);
        let found = apply(&mut source, "message-40");

        assert_eq!(
            serde_json::json!({
                "found": found,
                "response": response_snapshot(&source),
            }),
            serde_json::json!({
                "found": true,
                "response": {
                    "messages": messages_json((20..61).map(message)),
                    "messageImageSources": {
                        "1": {"/fixtures/image.png": "/api/answer-images/inside"},
                    },
                    "backgroundTasks": [],
                    "start": 0,
                    "total": 80,
                    "hasUnansweredProposal": false,
                    "activeQuestionIndex": null,
                    "stableStart": 0,
                    "stableEnd": 21,
                    "stableDigest": "digest",
                    "epoch": "epoch",
                    "olderCursor": "epoch",
                    "newerCount": 39,
                },
            }),
        );
    }

    #[test]
    fn no_epoch_around_preserves_absolute_image_and_stable_indices() {
        let image_sources = std::collections::BTreeMap::from([(
            "/fixtures/image.png".to_owned(),
            Some("/api/answer-images/fixture-image".to_owned()),
        )]);
        let mut source = conversation_with_stored_attachment_at(90);
        source.message_image_sources = std::collections::BTreeMap::from([
            (83, image_sources.clone()),
            (100, image_sources.clone()),
        ]);
        let found = apply(&mut source, "message-99");
        let mut tail = conversation_with_stored_attachment_at(90);
        tail.message_image_sources =
            std::collections::BTreeMap::from([(83, image_sources.clone()), (100, image_sources)]);
        tail.apply_range(MessageRange {
            from: Some(source.start),
            ..MessageRange::default()
        });

        let attachment = ChatItem::FileAttachment {
            files: Vec::new(),
            caption: None,
            origin: FileAttachmentOrigin::Stored,
            timestamp: None,
        };
        assert_eq!(
            serde_json::json!({
                "found": found,
                "around": response_snapshot(&source),
                "tail": response_snapshot(&tail),
            }),
            serde_json::json!({
                "found": true,
                "around": {
                    "messages": messages_json(
                        (80..90)
                            .map(message)
                            .chain(std::iter::once(attachment.clone()))
                            .chain((90..100).map(message)),
                    ),
                    "messageImageSources": {
                        "83": {"/fixtures/image.png": "/api/answer-images/fixture-image"},
                        "100": {"/fixtures/image.png": "/api/answer-images/fixture-image"},
                    },
                    "backgroundTasks": [],
                    "start": 80,
                    "total": 101,
                    "hasUnansweredProposal": false,
                    "activeQuestionIndex": null,
                    "stableStart": 80,
                    "stableEnd": 81,
                    "stableDigest": "digest",
                    "newerCount": 0,
                },
                "tail": {
                    "messages": messages_json(
                        (80..90)
                            .map(message)
                            .chain(std::iter::once(attachment))
                            .chain((90..100).map(message)),
                    ),
                    "messageImageSources": {
                        "83": {"/fixtures/image.png": "/api/answer-images/fixture-image"},
                        "100": {"/fixtures/image.png": "/api/answer-images/fixture-image"},
                    },
                    "backgroundTasks": [],
                    "start": 80,
                    "total": 101,
                    "hasUnansweredProposal": false,
                    "activeQuestionIndex": null,
                    "stableStart": 80,
                    "stableEnd": 81,
                    "stableDigest": "digest",
                },
            }),
        );
    }

    #[test]
    fn transcript_attachment_at_window_start_remains_in_the_around_window() {
        let attachment = ChatItem::FileAttachment {
            files: Vec::new(),
            caption: Some("Fixture transcript attachment".to_owned()),
            origin: FileAttachmentOrigin::Transcript,
            timestamp: None,
        };
        let mut source = conversation();
        source.messages.insert(21, attachment.clone());
        source.total = source.messages.len();
        let found = apply(&mut source, "message-40");

        assert_eq!(
            serde_json::json!({
                "found": found,
                "response": response_snapshot(&source),
            }),
            serde_json::json!({
                "found": true,
                "response": {
                    "messages": messages_json(
                        std::iter::once(attachment).chain((21..61).map(message)),
                    ),
                    "backgroundTasks": [],
                    "start": 0,
                    "total": 80,
                    "hasUnansweredProposal": false,
                    "activeQuestionIndex": null,
                    "stableStart": 0,
                    "stableEnd": 21,
                    "stableDigest": "digest",
                    "epoch": "epoch",
                    "olderCursor": "epoch",
                    "newerCount": 39,
                },
            }),
        );
    }

    #[test]
    fn no_epoch_active_question_index_uses_absolute_coordinates() {
        let mut source = conversation_with_stored_attachment_at(80);
        source.messages[85] = ChatItem::Question {
            request_id: None,
            cancelled: false,
            questions: Vec::new(),
            timestamp: None,
        };
        let found = apply(&mut source, "message-99");

        let expected_messages = (80..100).map(|index| {
            if index == 84 {
                ChatItem::Question {
                    request_id: None,
                    cancelled: false,
                    questions: Vec::new(),
                    timestamp: None,
                }
            } else {
                message(index)
            }
        });
        assert_eq!(
            serde_json::json!({
                "found": found,
                "response": response_snapshot(&source),
            }),
            serde_json::json!({
                "found": true,
                "response": {
                    "messages": messages_json(expected_messages),
                    "backgroundTasks": [],
                    "start": 81,
                    "total": 101,
                    "hasUnansweredProposal": false,
                    "activeQuestionIndex": 85,
                    "newerCount": 0,
                },
            }),
        );
    }

    #[tokio::test]
    async fn missing_message_response_has_a_distinct_error_code() {
        let response = not_found_response();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();

        assert_eq!(
            serde_json::json!({
                "status": status.as_u16(),
                "body": serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            }),
            serde_json::json!({
                "status": StatusCode::NOT_FOUND.as_u16(),
                "body": {"error": "message_not_found"},
            }),
        );
    }
}
