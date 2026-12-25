use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{ChatItem, FileAttachmentOrigin, UserContentPart};

const RECENT_TAIL_MESSAGE_COUNT: usize = 20;
const EPOCH_CURSOR_VERSION: u8 = 6;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MessageEpochCursor {
    version: u8,
    anchor_count: usize,
    anchor_digests: Vec<String>,
    #[serde(default)]
    anchor_offset: usize,
    #[serde(default)]
    leading_stored_digest: Option<String>,
    #[serde(default)]
    anchor_card_ids: Vec<(u8, i64)>,
}

impl MessageEpochCursor {
    pub(super) fn from_messages(messages: &[ChatItem]) -> Option<Self> {
        let anchor_messages = epoch_identity_digests(messages, true)?;
        let stable_prefix_count = anchor_messages
            .len()
            .saturating_sub(RECENT_TAIL_MESSAGE_COUNT);
        let anchor_count = stable_prefix_count.min(RECENT_TAIL_MESSAGE_COUNT);
        let first_anchor_index = anchor_messages.first()?.0;
        if anchor_count == 0 {
            return None;
        }
        let leading_stored_attachments =
            stored_attachment_identities(&messages[..first_anchor_index]);
        let leading_stored_digest = (!leading_stored_attachments.is_empty())
            .then(|| message_digest(&leading_stored_attachments))
            .flatten();
        Some(Self {
            version: EPOCH_CURSOR_VERSION,
            anchor_count,
            anchor_digests: anchor_messages[..anchor_count]
                .iter()
                .map(|(_, digest)| digest.clone())
                .collect(),
            anchor_offset: leading_stored_attachments.len(),
            leading_stored_digest,
            anchor_card_ids: messages.iter().filter_map(card_epoch_identity).collect(),
        })
    }

    pub(super) fn encode(&self) -> Option<String> {
        Some(URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).ok()?))
    }

    pub(super) fn decode(value: &str) -> Option<Self> {
        let decoded = URL_SAFE_NO_PAD.decode(value).ok()?;
        let cursor = serde_json::from_slice::<Self>(&decoded).ok()?;
        let has_valid_leading_attachments = if matches!(cursor.version, 5 | EPOCH_CURSOR_VERSION) {
            match (
                cursor.anchor_offset,
                cursor.leading_stored_digest.as_deref(),
            ) {
                (0, None) => true,
                (offset, Some(digest)) if offset > 0 => is_digest(digest),
                _ => false,
            }
        } else {
            cursor.leading_stored_digest.is_none()
        };
        (matches!(cursor.version, 2 | 3 | 4 | 5 | EPOCH_CURSOR_VERSION)
            && cursor.anchor_count > 0
            && cursor.anchor_count <= RECENT_TAIL_MESSAGE_COUNT
            && cursor.anchor_count == cursor.anchor_digests.len()
            && cursor.anchor_digests.iter().all(|digest| is_digest(digest))
            && has_valid_leading_attachments
            && cursor
                .anchor_card_ids
                .iter()
                .all(|(kind, _)| matches!(*kind, 0 | 1)))
        .then_some(cursor)
    }

    pub(super) fn find_start(&self, messages: &[ChatItem]) -> Option<usize> {
        if self.version == 4 && self.anchor_offset > 0 {
            return None;
        }

        let message_digests = if self.version == 2 {
            message_digests(messages)?
                .into_iter()
                .enumerate()
                .collect::<Vec<_>>()
        } else if self.version == EPOCH_CURSOR_VERSION {
            epoch_identity_digests(messages, true)?
        } else {
            epoch_identity_digests(messages, false)?
        };
        let last_start = message_digests.len().checked_sub(self.anchor_count)?;
        let mut matched_start = None;
        for start in 0..=last_start {
            if message_digests[start].1 != self.anchor_digests[0] {
                continue;
            }
            let end = start + self.anchor_count;
            if !message_digests[start..end]
                .iter()
                .map(|(_, digest)| digest)
                .eq(self.anchor_digests.iter())
            {
                continue;
            }
            let anchor_index = message_digests[start].0;
            let resolved_start = if self.version == EPOCH_CURSOR_VERSION {
                let mut ignored_prefix = Vec::new();
                let mut stored_attachment_count = 0;
                for message in messages[..anchor_index].iter().rev() {
                    if is_stored_attachment(message) {
                        if stored_attachment_count >= self.anchor_offset {
                            break;
                        }
                        stored_attachment_count += 1;
                        ignored_prefix.push(message);
                    } else if card_epoch_identity(message)
                        .is_some_and(|identity| self.anchor_card_ids.contains(&identity))
                    {
                        ignored_prefix.push(message);
                    } else {
                        break;
                    }
                }
                let card_offset = ignored_prefix
                    .iter()
                    .filter_map(|message| card_epoch_identity(message))
                    .count();
                if stored_attachment_count != self.anchor_offset {
                    continue;
                }
                let Some(prefix_start) =
                    anchor_index.checked_sub(self.anchor_offset.saturating_add(card_offset))
                else {
                    continue;
                };
                if !leading_stored_attachments_match_v6(
                    &messages[prefix_start..anchor_index],
                    self.anchor_offset,
                    self.leading_stored_digest.as_deref(),
                ) {
                    continue;
                }
                prefix_start
            } else {
                let Some(prefix_start) = anchor_index.checked_sub(self.anchor_offset) else {
                    continue;
                };
                if self.version == 5
                    && !leading_stored_attachments_match(
                        messages,
                        anchor_index,
                        self.anchor_offset,
                        self.leading_stored_digest.as_deref(),
                    )
                {
                    continue;
                }
                prefix_start
            };
            if matched_start.replace(resolved_start).is_some() {
                return None;
            }
        }
        matched_start
    }
}

pub(super) fn epoch_token_is_decodable(epoch: &str) -> bool {
    MessageEpochCursor::decode(epoch).is_some()
}

pub(super) fn message_digest(messages: &[ChatItem]) -> Option<String> {
    let encoded = serde_json::to_vec(messages).ok()?;
    Some(crate::shared::hex::encode(&Sha256::digest(encoded)))
}

fn message_digests(messages: &[ChatItem]) -> Option<Vec<String>> {
    messages
        .iter()
        .map(|message| message_digest(std::slice::from_ref(message)))
        .collect()
}

fn epoch_identity_digests(
    messages: &[ChatItem],
    ignore_cards: bool,
) -> Option<Vec<(usize, String)>> {
    let mut digests = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        let Some(identity) = epoch_identity_message(message, ignore_cards) else {
            continue;
        };
        digests.push((index, message_digest(std::slice::from_ref(&identity))?));
    }
    Some(digests)
}

fn epoch_identity_message(message: &ChatItem, ignore_cards: bool) -> Option<ChatItem> {
    if matches!(
        message,
        ChatItem::FileAttachment {
            origin: FileAttachmentOrigin::Stored,
            ..
        }
    ) || (ignore_cards && card_epoch_identity(message).is_some())
    {
        return None;
    }
    Some(stable_identity_message(message))
}

fn card_epoch_identity(message: &ChatItem) -> Option<(u8, i64)> {
    match message {
        ChatItem::Proposal { seq, .. } => Some((0, *seq)),
        ChatItem::Todo { seq, .. } => Some((1, *seq)),
        _ => None,
    }
}

fn stored_attachment_identities(messages: &[ChatItem]) -> Vec<ChatItem> {
    messages
        .iter()
        .filter_map(stored_attachment_identity)
        .collect()
}

fn is_stored_attachment(message: &ChatItem) -> bool {
    matches!(
        message,
        ChatItem::FileAttachment {
            origin: FileAttachmentOrigin::Stored,
            ..
        }
    )
}

fn leading_attachments_digest(messages: &[ChatItem]) -> Option<String> {
    let identities = messages
        .iter()
        .map(stored_attachment_identity)
        .collect::<Option<Vec<_>>>()?;
    message_digest(&identities)
}

fn stored_attachment_identity(message: &ChatItem) -> Option<ChatItem> {
    matches!(
        message,
        ChatItem::FileAttachment {
            origin: FileAttachmentOrigin::Stored,
            ..
        }
    )
    .then(|| stable_identity_message(message))
}

fn stable_identity_message(message: &ChatItem) -> ChatItem {
    let mut identity = message.clone();
    match &mut identity {
        ChatItem::FileAttachment { files, .. } => {
            for file in files {
                file.size = 0;
                file.is_image = false;
                file.preview_type =
                    crate::commands::agent::file_attachment_support::FilePreviewType::Download;
                file.available = false;
            }
        }
        ChatItem::Peer {
            session_title,
            content,
            ..
        } => {
            *session_title = None;
            normalize_image_availability(content);
        }
        ChatItem::QueuedUser { content, .. } | ChatItem::UserWithContent { content, .. } => {
            normalize_image_availability(content);
        }
        // Cursors held by open clients were issued without these timestamps.
        ChatItem::Question { timestamp, .. } | ChatItem::SubagentReport { timestamp, .. } => {
            *timestamp = None;
        }
        _ => {}
    }
    identity
}

fn normalize_image_availability(content: &mut [UserContentPart]) {
    for part in content {
        if let UserContentPart::Image { available, .. } = part {
            *available = false;
        }
    }
}

fn leading_stored_attachments_match(
    messages: &[ChatItem],
    anchor_index: usize,
    anchor_offset: usize,
    expected_digest: Option<&str>,
) -> bool {
    if anchor_offset == 0 {
        return expected_digest.is_none();
    }
    let Some(start) = anchor_index.checked_sub(anchor_offset) else {
        return false;
    };
    leading_attachments_digest(&messages[start..anchor_index]).as_deref() == expected_digest
}

fn leading_stored_attachments_match_v6(
    prefix: &[ChatItem],
    expected_count: usize,
    expected_digest: Option<&str>,
) -> bool {
    let attachments = stored_attachment_identities(prefix);
    attachments.len() == expected_count
        && if expected_count == 0 {
            expected_digest.is_none()
        } else {
            message_digest(&attachments).as_deref() == expected_digest
        }
}

fn is_digest(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::{MessageEpochCursor, epoch_token_is_decodable, message_digests};
    use crate::commands::agent::proposal::{ProposalAnswer, ProposalOption};
    use crate::commands::agent::store::TodoResolution;
    use crate::commands::agent::watch_web::messages::items::FileAttachmentOrigin;
    use crate::commands::agent::watch_web::messages::{ChatItem, PeerDirection, UserContentPart};

    fn stored_attachment() -> ChatItem {
        ChatItem::FileAttachment {
            files: Vec::new(),
            caption: None,
            origin: FileAttachmentOrigin::Stored,
            timestamp: None,
        }
    }

    #[test]
    fn epoch_token_decoding_rejects_malformed_values() {
        let valid = MessageEpochCursor {
            version: 3,
            anchor_count: 1,
            anchor_digests: vec!["a".repeat(64)],
            anchor_offset: 0,
            leading_stored_digest: None,
            anchor_card_ids: Vec::new(),
        }
        .encode()
        .unwrap();

        assert_eq!(
            (
                epoch_token_is_decodable(&valid),
                epoch_token_is_decodable("x"),
            ),
            (true, false),
        );
    }

    #[test]
    fn epoch_anchor_keeps_transcript_attachments_after_stored_files_are_merged() {
        let transcript_attachment = ChatItem::FileAttachment {
            files: Vec::new(),
            caption: Some("Fixture transcript attachment".to_owned()),
            origin: FileAttachmentOrigin::Transcript,
            timestamp: Some("2026-01-01T00:00:00+00:00".to_owned()),
        };
        let mut transcript_messages = vec![transcript_attachment];
        transcript_messages.push(ChatItem::Peer {
            direction: PeerDirection::From,
            session_id: "fixture-peer-session".to_owned(),
            session_title: None,
            content: vec![UserContentPart::Text {
                text: "Fixture peer message.".to_owned(),
            }],
            timestamp: Some("2026-01-01T00:00:00+00:00".to_owned()),
            failed: false,
        });
        transcript_messages.extend((0..30).map(|index| ChatItem::Assistant {
            id: None,
            text: format!("Fixture message {index}."),
            timestamp: None,
        }));
        let mut enriched_messages = transcript_messages.clone();
        enriched_messages.insert(2, stored_attachment());
        let cursor = MessageEpochCursor::from_messages(&enriched_messages).unwrap();

        assert_eq!(cursor.find_start(&transcript_messages), Some(0));
    }

    #[test]
    fn epoch_anchor_survives_cards_moving_from_the_tail_to_their_creation_time() {
        let assistants = (0..60)
            .map(|index| ChatItem::Assistant {
                id: Some(format!("fixture-message-{index}")),
                text: format!("Fixture message {index}."),
                timestamp: None,
            })
            .collect::<Vec<_>>();
        let pending_proposal = ChatItem::Proposal {
            seq: 1,
            title: "Choose a fixture option".to_owned(),
            summary: None,
            options: vec![ProposalOption {
                label: "Fixture option".to_owned(),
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
        };
        let resolved_proposal = ChatItem::Proposal {
            seq: 1,
            title: "Choose a fixture option".to_owned(),
            summary: None,
            options: vec![ProposalOption {
                label: "Fixture option".to_owned(),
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
        };
        let pending_todo = ChatItem::Todo {
            seq: 1,
            title: "Complete a fixture task".to_owned(),
            detail: None,
            folded: false,
            added_folded: false,
            completed: false,
            resolution: None,
            session_ended_at: None,
            comment: None,
        };
        let resolved_todo = ChatItem::Todo {
            seq: 1,
            title: "Complete a fixture task".to_owned(),
            detail: None,
            folded: false,
            added_folded: false,
            completed: true,
            resolution: Some(TodoResolution::Completed),
            session_ended_at: None,
            comment: None,
        };
        let mut previous_messages = vec![stored_attachment()];
        previous_messages.extend(assistants[20..].iter().cloned());
        previous_messages.extend([pending_proposal, pending_todo]);
        let mut current_messages = assistants[..20].to_vec();
        current_messages.push(stored_attachment());
        current_messages.extend([resolved_proposal, resolved_todo]);
        current_messages.extend(assistants[20..].iter().cloned());
        let cursor = MessageEpochCursor::from_messages(&previous_messages).unwrap();

        assert_eq!(cursor.find_start(&current_messages), Some(20));
    }

    #[test]
    fn epoch_anchor_ignores_cards_before_an_out_of_range_stored_attachment() {
        let known_card = ChatItem::Proposal {
            seq: 64,
            title: "Choose a fixture option".to_owned(),
            summary: None,
            options: Vec::new(),
            answer: None,
            resolved: false,
            resolution: None,
            session_ended_at: None,
            comment: None,
        };
        let assistants = (0..40)
            .map(|index| ChatItem::Assistant {
                id: Some(format!("fixture-anchor-message-{index}")),
                text: format!("Fixture anchor message {index}."),
                timestamp: None,
            })
            .collect::<Vec<_>>();
        let mut cursor_messages = vec![known_card.clone()];
        cursor_messages.extend(assistants.iter().cloned());
        let cursor = MessageEpochCursor::from_messages(&cursor_messages).unwrap();
        let mut current_messages = vec![known_card, stored_attachment()];
        current_messages.extend(assistants);

        assert_eq!(cursor.find_start(&current_messages), Some(2));
    }

    #[test]
    fn version_four_cursor_with_a_leading_stored_attachment_is_rejected() {
        let mut messages = vec![stored_attachment()];
        messages.extend((0..40).map(|index| ChatItem::Assistant {
            id: None,
            text: format!("Fixture message {index}."),
            timestamp: None,
        }));
        let anchor_digests = super::epoch_identity_digests(&messages[1..], false)
            .unwrap()
            .into_iter()
            .take(20)
            .map(|(_, digest)| digest)
            .collect::<Vec<_>>();
        let cursor = MessageEpochCursor {
            version: 4,
            anchor_count: anchor_digests.len(),
            anchor_digests,
            anchor_offset: 1,
            leading_stored_digest: None,
            anchor_card_ids: Vec::new(),
        };

        assert_eq!(cursor.find_start(&messages), None);
    }

    #[test]
    fn version_four_cursor_with_zero_offset_still_matches() {
        let messages = (0..40)
            .map(|index| ChatItem::Assistant {
                id: None,
                text: format!("Fixture message {index}."),
                timestamp: None,
            })
            .collect::<Vec<_>>();
        let mut cursor = MessageEpochCursor::from_messages(&messages).unwrap();
        cursor.version = 4;
        let decoded = cursor
            .encode()
            .and_then(|encoded| MessageEpochCursor::decode(&encoded))
            .unwrap();

        assert_eq!(decoded.find_start(&messages), Some(0));
    }

    #[test]
    fn version_five_cursor_rejects_a_removed_leading_stored_attachment() {
        let mut messages = vec![stored_attachment()];
        messages.extend((0..40).map(|index| ChatItem::Assistant {
            id: None,
            text: format!("Fixture message {index}."),
            timestamp: None,
        }));
        let mut cursor = MessageEpochCursor::from_messages(&messages).unwrap();
        cursor.version = 5;
        let cursor = cursor
            .encode()
            .and_then(|encoded| MessageEpochCursor::decode(&encoded))
            .unwrap();
        let mut reparsed_messages = messages.clone();
        reparsed_messages.remove(0);

        assert_eq!(
            (
                cursor.find_start(&messages),
                cursor.find_start(&reparsed_messages),
            ),
            (Some(0), None),
        );
    }

    #[test]
    fn epoch_anchor_matches_images_after_availability_changes() {
        let mut messages = vec![ChatItem::UserWithContent {
            id: None,
            content: vec![UserContentPart::Image {
                source: "/api/images/fixture-image".to_owned(),
                available: true,
            }],
            rewind_id: None,
            queued_prompt_id: None,
            timestamp: Some("2026-01-01T00:00:00+00:00".to_owned()),
            from: None,
        }];
        messages.extend((0..30).map(|index| ChatItem::Assistant {
            id: None,
            text: format!("Fixture message {index}."),
            timestamp: None,
        }));
        let cursor = MessageEpochCursor::from_messages(&messages).unwrap();

        if let ChatItem::UserWithContent { content, .. } = &mut messages[0]
            && let UserContentPart::Image { available, .. } = &mut content[0]
        {
            *available = false;
        }

        assert_eq!(cursor.find_start(&messages), Some(0));
    }

    #[test]
    fn epoch_anchor_matches_questions_and_reports_after_they_gain_timestamps() {
        let messages = |timestamp: Option<String>| {
            let mut messages = vec![
                ChatItem::Question {
                    request_id: None,
                    cancelled: true,
                    questions: Vec::new(),
                    timestamp: timestamp.clone(),
                },
                ChatItem::SubagentReport {
                    agent_id: "fixture-agent".to_owned(),
                    agent_name: "Explore".to_owned(),
                    description: None,
                    text: "Fixture report.".to_owned(),
                    timestamp,
                },
            ];
            // A cursor anchors only on rows before the recent tail.
            messages.extend((0..20).map(|index| ChatItem::Assistant {
                id: None,
                text: format!("Fixture message {index}."),
                timestamp: None,
            }));
            messages
        };
        let cursor = MessageEpochCursor::from_messages(&messages(None)).unwrap();

        assert_eq!(
            cursor.find_start(&messages(Some("2026-01-01T00:00:00+00:00".to_owned()))),
            Some(0),
        );
    }

    #[test]
    fn version_two_epoch_cursors_keep_exact_matching() {
        let messages = (0..30)
            .map(|index| ChatItem::Assistant {
                id: None,
                text: format!("Fixture message {index}."),
                timestamp: None,
            })
            .collect::<Vec<_>>();
        let cursor = MessageEpochCursor {
            version: 2,
            anchor_count: 10,
            anchor_digests: message_digests(&messages[..10]).unwrap(),
            anchor_offset: 0,
            leading_stored_digest: None,
            anchor_card_ids: Vec::new(),
        };
        let decoded = cursor
            .encode()
            .and_then(|encoded| MessageEpochCursor::decode(&encoded))
            .unwrap();

        assert_eq!(decoded.find_start(&messages), Some(0));
    }
}
