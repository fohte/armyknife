use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use super::FileAttachmentOrigin;
use super::range::MessageEpochCursor;
use super::{ChatItem, ConversationResponse};

const AROUND_MESSAGE_RADIUS: usize = 20;

pub(super) fn apply(conversation: &mut ConversationResponse, message_id: &str) -> bool {
    let Some(index) = conversation
        .messages
        .iter()
        .position(|message| item_id(message) == Some(message_id))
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
    conversation.rebase_image_sources(start, end);

    let epoch = MessageEpochCursor::from_messages(&messages).and_then(|cursor| cursor.encode());
    let uses_epoch = epoch.is_some();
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
    conversation.stable_start = stable_start;
    conversation.stable_end = stable_end;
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

fn item_id(item: &ChatItem) -> Option<&str> {
    match item {
        ChatItem::User { id, .. }
        | ChatItem::UserWithContent { id, .. }
        | ChatItem::Assistant { id, .. } => id.as_deref(),
        _ => None,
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
            (
                found,
                around.start,
                around.total,
                around.newer_count,
                newer.start,
                newer.total,
                newer.messages,
            ),
            (
                true,
                0,
                80,
                Some(39),
                41,
                80,
                (61..100).map(message).collect::<Vec<_>>(),
            ),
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
            (
                found,
                around.start,
                around.older_cursor.is_some(),
                older.messages
            ),
            (true, 0, true, (0..20).map(message).collect::<Vec<_>>()),
        );
    }

    #[test]
    fn stored_attachment_count_changes_before_an_epoch_anchor_without_shifting_pages() {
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
            (
                found,
                around.messages,
                newer.start,
                newer.total,
                newer.messages
            ),
            (
                true,
                (21..61).map(message).collect::<Vec<_>>(),
                40,
                79,
                (61..100).map(message).collect::<Vec<_>>(),
            ),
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

        assert_eq!(
            (
                found,
                source.start,
                source.total,
                source.messages,
                source.epoch,
                source.older_cursor,
                older.messages,
                tail.start,
                tail.messages,
            ),
            (
                true,
                81,
                101,
                (80..100).map(message).collect::<Vec<_>>(),
                None,
                None,
                (0..80)
                    .map(message)
                    .chain(std::iter::once(ChatItem::FileAttachment {
                        files: Vec::new(),
                        caption: None,
                        origin: FileAttachmentOrigin::Stored,
                        timestamp: None,
                    }))
                    .collect::<Vec<_>>(),
                81,
                (80..100).map(message).collect::<Vec<_>>(),
            ),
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
            (
                found,
                source.messages.first().cloned(),
                source.messages.len(),
                source.start,
                source.total,
            ),
            (true, Some(attachment), 41, 0, 80),
        );
    }

    #[test]
    fn no_epoch_active_question_index_uses_absolute_coordinates() {
        let mut source = conversation_with_stored_attachment_at(80);
        source.messages[85] = ChatItem::Question {
            request_id: None,
            cancelled: false,
            questions: Vec::new(),
        };
        let found = apply(&mut source, "message-99");

        assert_eq!(
            (
                found,
                source.start,
                source.total,
                source.active_question_index,
            ),
            (true, 81, 101, Some(85)),
        );
    }

    #[tokio::test]
    async fn missing_message_response_has_a_distinct_error_code() {
        let response = not_found_response();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();

        assert_eq!(
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&body).unwrap()
            ),
            (
                StatusCode::NOT_FOUND,
                serde_json::json!({"error": "message_not_found"}),
            ),
        );
    }
}
