use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, FixedOffset, Utc};

use crate::commands::agent::store::AgentFile;

use super::super::file_attachments;
use super::ChatItem;

pub(super) fn merge_stored_files(
    session_id: &str,
    files: &[AgentFile],
    storage_root: Option<&Path>,
    messages: &mut Vec<ChatItem>,
) {
    let mut groups: Vec<(Option<String>, DateTime<Utc>, Vec<AgentFile>)> = Vec::new();
    let mut group_indices = HashMap::new();
    for file in files {
        let key = (file.caption.clone(), file.created_at);
        let index = match group_indices.get(&key) {
            Some(index) => *index,
            None => {
                let index = groups.len();
                groups.push((file.caption.clone(), file.created_at, Vec::new()));
                group_indices.insert(key, index);
                index
            }
        };
        groups[index].2.push(file.clone());
    }
    let mut attachments = groups
        .into_iter()
        .map(|(caption, created_at, grouped_files)| {
            (
                created_at,
                ChatItem::FileAttachment {
                    files: file_attachments::stored_chat_files(
                        session_id,
                        &grouped_files,
                        storage_root,
                    ),
                    caption,
                    origin: super::FileAttachmentOrigin::Stored,
                    timestamp: Some(created_at.to_rfc3339()),
                },
            )
        })
        .collect::<Vec<_>>();
    attachments.sort_by_key(|(created_at, _)| *created_at);

    let original_messages = std::mem::take(messages);
    let mut merged = Vec::with_capacity(original_messages.len() + attachments.len());
    let mut attachments = attachments.into_iter().peekable();
    for message in original_messages {
        if let Some(timestamp) = chat_item_timestamp(&message) {
            while attachments
                .peek()
                .is_some_and(|(created_at, _)| timestamp > *created_at)
            {
                if let Some((_, attachment)) = attachments.next() {
                    merged.push(attachment);
                }
            }
        }
        merged.push(message);
    }
    merged.extend(attachments.map(|(_, attachment)| attachment));
    *messages = merged;
}

fn chat_item_timestamp(message: &ChatItem) -> Option<DateTime<FixedOffset>> {
    let timestamp = match message {
        ChatItem::User { timestamp, .. }
        | ChatItem::QueuedUser { timestamp, .. }
        | ChatItem::UserWithContent { timestamp, .. }
        | ChatItem::Peer { timestamp, .. }
        | ChatItem::Event { timestamp, .. }
        | ChatItem::LaterUntilDoneEvent { timestamp, .. }
        | ChatItem::TodoResolutionEvent { timestamp, .. }
        | ChatItem::FileAttachment { timestamp, .. } => timestamp.as_deref(),
        _ => None,
    }?;
    DateTime::parse_from_rfc3339(timestamp).ok()
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use rstest::rstest;

    use super::super::super::file_attachments::ChatFile;
    use super::super::FileAttachmentOrigin;
    use super::merge_stored_files;
    use crate::commands::agent::file_attachment_support::FilePreviewType;
    use crate::commands::agent::store::AgentFile;
    use crate::commands::agent::watch_web::messages::{ChatItem, UserContentPart};

    #[rstest]
    #[case::user(ChatItem::User {
        id: Some("fixture-user-record".to_owned()),
        text: "A fictional request.".to_owned(),
        rewind_id: Some("fixture-user-record".to_owned()),
        from: None,
        timestamp: Some("2026-06-01T12:05:00+00:00".to_owned()),
        queued_prompt_id: None,
    })]
    #[case::user_with_content(ChatItem::UserWithContent {
        content: vec![UserContentPart::Text {
            text: "A fictional request.".to_owned(),
        }],
        id: Some("fixture-user-record".to_owned()),
        rewind_id: Some("fixture-user-record".to_owned()),
        from: None,
        timestamp: Some("2026-06-01T12:05:00+00:00".to_owned()),
        queued_prompt_id: None,
    })]
    fn stored_files_precede_id_bearing_user_messages(#[case] message: ChatItem) {
        let file_created_at = Utc.with_ymd_and_hms(2026, 6, 1, 12, 4, 0).single().unwrap();
        let file = AgentFile {
            id: "fixture-file-id".to_owned(),
            position: 0,
            name: "fixture.txt".to_owned(),
            caption: None,
            mime_type: None,
            size: 14,
            created_at: file_created_at,
        };
        let mut messages = vec![message.clone()];

        merge_stored_files("fixture-session", &[file], None, &mut messages);

        assert_eq!(
            messages,
            vec![
                ChatItem::FileAttachment {
                    files: vec![ChatFile {
                        name: "fixture.txt".to_owned(),
                        source: "/api/sessions/fixture-session/files/fixture-file-id".to_owned(),
                        size: 14,
                        is_image: false,
                        preview_type: FilePreviewType::Download,
                        available: true,
                    }],
                    caption: None,
                    origin: FileAttachmentOrigin::Stored,
                    timestamp: Some(file_created_at.to_rfc3339()),
                },
                message,
            ],
        );
    }
}
