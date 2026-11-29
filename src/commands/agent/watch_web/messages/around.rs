use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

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
    let start = index.saturating_sub(AROUND_MESSAGE_RADIUS);
    let end = index
        .saturating_add(AROUND_MESSAGE_RADIUS + 1)
        .min(conversation.messages.len());
    let messages = conversation.messages[start..end].to_vec();
    let active_question_index = conversation.messages[start..]
        .iter()
        .rposition(|message| matches!(message, ChatItem::Question { .. }));
    conversation.rebase_image_sources(start, end);

    let epoch = MessageEpochCursor::from_messages(&messages).and_then(|cursor| cursor.encode());
    conversation.messages = messages;
    conversation.start = 0;
    conversation.total = source_total.saturating_sub(start);
    conversation.newer_count = Some(source_total.saturating_sub(end));
    conversation.epoch = epoch.clone();
    conversation.older_cursor = (start > 0).then_some(epoch).flatten();
    conversation.active_question_index = active_question_index;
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

    fn conversation_with_attachment_at_window_start() -> ConversationResponse {
        let mut conversation = conversation();
        conversation.messages.insert(
            21,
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

    #[rstest]
    #[case::middle(Some(40), (20, 61, 0, 80, Some(39), true, true, true))]
    #[case::start(Some(0), (0, 21, 0, 100, Some(79), true, false, true))]
    #[case::end(Some(99), (79, 100, 0, 21, Some(0), true, true, true))]
    #[case::unknown(None, (0, 100, 0, 100, None, false, false, false))]
    fn applies_window_around_message_id(
        #[case] target_index: Option<usize>,
        #[case] expected: (usize, usize, usize, usize, Option<usize>, bool, bool, bool),
    ) {
        let (
            expected_start,
            expected_end,
            expected_response_start,
            expected_total,
            expected_newer_count,
            expected_epoch,
            expected_older_cursor,
            expected_found,
        ) = expected;
        let mut conversation = conversation();
        let message_id = target_index
            .map(|index| format!("message-{index}"))
            .unwrap_or_else(|| "missing-message".to_owned());
        let found = apply(&mut conversation, &message_id);
        let actual_messages = conversation.messages.clone();
        let expected_messages = (expected_start..expected_end)
            .map(message)
            .collect::<Vec<_>>();

        assert_eq!(
            (
                found,
                actual_messages,
                conversation.start,
                conversation.total,
                conversation.newer_count,
                conversation.epoch.is_some(),
                conversation.older_cursor.is_some(),
            ),
            (
                expected_found,
                expected_messages,
                expected_response_start,
                expected_total,
                expected_newer_count,
                expected_epoch,
                expected_older_cursor,
            ),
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
    fn stored_attachment_at_window_start_preserves_newer_pagination() {
        let mut around = conversation_with_attachment_at_window_start();
        let found = apply(&mut around, "message-40");
        let epoch = around.epoch.clone().unwrap();

        let mut newer = conversation_with_attachment_at_window_start();
        newer.apply_range(MessageRange {
            from: Some(41),
            epoch: Some(epoch),
            ..MessageRange::default()
        });

        assert_eq!(
            (
                found,
                around.messages.first().cloned(),
                around.total,
                around.newer_count,
                newer.start,
                newer.messages,
            ),
            (
                true,
                Some(ChatItem::FileAttachment {
                    files: Vec::new(),
                    caption: None,
                    origin: FileAttachmentOrigin::Stored,
                    timestamp: None,
                }),
                80,
                Some(39),
                41,
                (61..100).map(message).collect::<Vec<_>>(),
            ),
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
