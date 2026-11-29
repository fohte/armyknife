use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{ChatItem, ConversationResponse, UserContentPart};

const RECENT_TAIL_MESSAGE_COUNT: usize = 20;
pub(super) const INITIAL_EPOCH_MESSAGE_COUNT: usize = 100;
const MAX_EPOCH_TOKEN_BYTES: usize = 4096;
const EPOCH_CURSOR_VERSION: u8 = 4;

#[derive(Debug, Clone, Default)]
pub(super) struct MessageRange {
    pub(super) limit: Option<usize>,
    pub(super) before: Option<usize>,
    pub(super) from: Option<usize>,
    pub(super) stable_start: Option<usize>,
    pub(super) stable_end: Option<usize>,
    pub(super) stable_digest: Option<String>,
    pub(super) epoch: Option<String>,
    pub(super) older_cursor: Option<String>,
}

impl MessageRange {
    pub(super) fn requested_epoch(&self) -> Option<&str> {
        self.epoch.as_deref()
    }

    pub(super) fn requires_full_history(&self) -> bool {
        self.initial_tail_window_limit().is_none()
            && !(self.epoch.is_some() && self.from.is_some() && self.before.is_none())
            && !(self.epoch.is_some()
                && self.older_cursor.is_some()
                && self.limit.is_some()
                && self.before.is_none()
                && self.from.is_none())
    }

    pub(super) fn older_page_limit(&self) -> Option<usize> {
        if self.epoch.is_some()
            && self.older_cursor.is_some()
            && self.before.is_none()
            && self.from.is_none()
        {
            self.limit
        } else {
            None
        }
    }

    pub(super) fn initial_tail_window_limit(&self) -> Option<usize> {
        (self.limit == Some(INITIAL_EPOCH_MESSAGE_COUNT)
            && self.before.is_none()
            && self.from.is_none()
            && self.epoch.is_none()
            && self.older_cursor.is_none())
        .then_some(INITIAL_EPOCH_MESSAGE_COUNT)
    }

    pub(super) fn is_valid(&self) -> bool {
        let stable_range_is_valid = match (
            self.stable_start,
            self.stable_end,
            self.stable_digest.as_deref(),
        ) {
            (None, None, None) => true,
            (Some(start), Some(end), Some(_)) => self.from == Some(start) && start <= end,
            _ => false,
        };
        let cursor_is_valid = self
            .epoch
            .as_ref()
            .is_none_or(|epoch| !epoch.is_empty() && epoch.len() <= MAX_EPOCH_TOKEN_BYTES)
            && self
                .older_cursor
                .as_ref()
                .is_none_or(|cursor| Some(cursor) == self.epoch.as_ref());
        let range_is_valid = if self.epoch.is_some() {
            match (
                self.limit,
                self.before,
                self.from,
                self.older_cursor.is_some(),
            ) {
                (None, None, Some(_), _) => stable_range_is_valid,
                (Some(_), None, Some(_), _) => stable_range_is_valid,
                (Some(_), Some(_), None, _) => {
                    self.stable_start.is_none()
                        && self.stable_end.is_none()
                        && self.stable_digest.is_none()
                }
                (Some(_), None, None, true) => {
                    self.stable_start.is_none()
                        && self.stable_end.is_none()
                        && self.stable_digest.is_none()
                }
                _ => false,
            }
        } else {
            self.older_cursor.is_none()
                && matches!(
                    (
                        self.limit,
                        self.before,
                        self.from,
                        self.stable_start,
                        self.stable_end,
                        self.stable_digest.as_deref(),
                    ),
                    (None, None, None, None, None, None)
                        | (Some(_), None, None, None, None, None)
                        | (Some(_), Some(_), None, None, None, None)
                        | (None, None, Some(_), None, None, None)
                        | (None, None, Some(_), Some(_), Some(_), Some(_))
                )
                && stable_range_is_valid
        };

        cursor_is_valid && range_is_valid
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MessageEpochCursor {
    version: u8,
    anchor_count: usize,
    anchor_digests: Vec<String>,
    #[serde(default)]
    anchor_offset: usize,
}

impl MessageEpochCursor {
    pub(super) fn from_messages(messages: &[ChatItem]) -> Option<Self> {
        let anchor_messages = epoch_identity_digests(messages)?;
        let stable_prefix_count = anchor_messages
            .len()
            .saturating_sub(RECENT_TAIL_MESSAGE_COUNT);
        let anchor_count = stable_prefix_count.min(RECENT_TAIL_MESSAGE_COUNT);
        if anchor_count == 0 {
            return None;
        }
        Some(Self {
            version: EPOCH_CURSOR_VERSION,
            anchor_count,
            anchor_digests: anchor_messages[..anchor_count]
                .iter()
                .map(|(_, digest)| digest.clone())
                .collect(),
            anchor_offset: anchor_messages.first()?.0,
        })
    }

    pub(super) fn encode(&self) -> Option<String> {
        Some(URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).ok()?))
    }

    fn decode(value: &str) -> Option<Self> {
        let decoded = URL_SAFE_NO_PAD.decode(value).ok()?;
        let cursor = serde_json::from_slice::<Self>(&decoded).ok()?;
        (matches!(cursor.version, 2 | 3 | EPOCH_CURSOR_VERSION)
            && cursor.anchor_count > 0
            && cursor.anchor_count <= RECENT_TAIL_MESSAGE_COUNT
            && cursor.anchor_count == cursor.anchor_digests.len()
            && cursor.anchor_digests.iter().all(|digest| {
                digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            }))
        .then_some(cursor)
    }

    fn find_start(&self, messages: &[ChatItem]) -> Option<usize> {
        let message_digests = if self.version == 2 {
            message_digests(messages)?
                .into_iter()
                .enumerate()
                .collect::<Vec<_>>()
        } else {
            epoch_identity_digests(messages)?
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
            let Some(resolved_start) = message_digests[start].0.checked_sub(self.anchor_offset)
            else {
                continue;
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

impl ConversationResponse {
    pub(super) fn update_metadata(&mut self) {
        self.total = self.messages.len();
        self.has_unanswered_proposal = self.messages.iter().any(|message| {
            matches!(
                message,
                ChatItem::Proposal {
                    answer: None,
                    resolved: false,
                    ..
                }
            )
        });
        self.active_question_index = self
            .messages
            .iter()
            .rposition(|message| matches!(message, ChatItem::Question { .. }));
    }

    pub(super) fn apply_range(&mut self, range: MessageRange) {
        if range.initial_tail_window_limit().is_some() && self.initial_epoch {
            self.apply_initial_epoch_range();
            return;
        }

        if let Some(epoch) = range.epoch.clone() {
            if let Some(cursor) = MessageEpochCursor::decode(&epoch)
                && let Some(epoch_start) = cursor.find_start(&self.messages)
            {
                if range.older_cursor.is_some() && range.before.is_none() && range.from.is_none() {
                    self.apply_older_epoch_page(
                        epoch_start,
                        range.limit.unwrap_or_default(),
                        &epoch,
                    );
                } else {
                    self.apply_epoch_range(epoch_start, range);
                }
                return;
            }

            self.apply_latest_epoch_reset();
            return;
        }

        self.apply_numeric_range(range);
    }

    pub(super) fn epoch_anchor_is_present(&self, epoch: &str) -> bool {
        MessageEpochCursor::decode(epoch)
            .and_then(|cursor| cursor.find_start(&self.messages))
            .is_some()
    }

    pub(super) fn has_older_epoch_page(&self, epoch: &str, limit: usize) -> bool {
        MessageEpochCursor::decode(epoch)
            .and_then(|cursor| cursor.find_start(&self.messages))
            .is_some_and(|epoch_start| epoch_start >= limit)
    }

    fn apply_initial_epoch_range(&mut self) {
        let page_start = self
            .messages
            .len()
            .saturating_sub(INITIAL_EPOCH_MESSAGE_COUNT);
        let page = self.messages[page_start..].to_vec();
        self.set_initial_epoch_page(page, page_start > 0 || self.tail_window_start.is_some());
    }

    fn set_initial_epoch_page(&mut self, page: Vec<ChatItem>, has_older: bool) {
        let page_start = self.messages.len().saturating_sub(page.len());
        self.rebase_image_sources(page_start, self.messages.len());
        let cursor = MessageEpochCursor::from_messages(&page).and_then(|cursor| cursor.encode());
        self.messages = page;
        self.start = 0;
        self.total = self.messages.len();
        self.active_question_index = active_question_index(&self.messages);
        let (stable_start, stable_end, stable_digest) = Self::stable_range(0, &self.messages);
        self.stable_start = stable_start;
        self.stable_end = stable_end;
        self.stable_digest = stable_digest;
        self.epoch = cursor.clone();
        self.older_cursor = has_older.then_some(cursor).flatten();
    }

    fn apply_epoch_range(&mut self, epoch_start: usize, range: MessageRange) {
        self.rebase_image_sources(epoch_start, self.messages.len());
        let has_unanswered_proposal = self.has_unanswered_proposal;
        self.messages.drain(..epoch_start);
        self.total = self.messages.len();
        self.active_question_index = active_question_index(&self.messages);
        self.has_unanswered_proposal = has_unanswered_proposal;
        self.epoch = range.epoch.clone();
        self.older_cursor = (epoch_start > 0 || self.tail_window_start.is_some())
            .then(|| range.epoch.clone())
            .flatten();
        self.apply_numeric_range(range);
    }

    fn apply_older_epoch_page(&mut self, epoch_start: usize, limit: usize, epoch: &str) {
        let page_start = epoch_start.saturating_sub(limit);
        let page = self.messages[page_start..epoch_start].to_vec();
        if page.is_empty() {
            self.apply_empty_older_epoch_page_from_start(epoch_start, epoch);
            return;
        }

        let epoch_messages = self.messages[page_start..].to_vec();
        self.rebase_image_sources(page_start, epoch_start);
        let new_cursor =
            MessageEpochCursor::from_messages(&page).and_then(|cursor| cursor.encode());
        self.start = 0;
        self.total = epoch_messages.len();
        self.active_question_index = active_question_index(&epoch_messages);
        let (stable_start, stable_end, stable_digest) = Self::stable_range(0, &epoch_messages);
        self.stable_start = stable_start;
        self.stable_end = stable_end;
        self.stable_digest = stable_digest;
        self.messages = page;
        self.epoch = new_cursor.clone();
        self.older_cursor = (page_start > 0 || self.tail_window_start.is_some())
            .then_some(new_cursor)
            .flatten();
    }

    fn apply_empty_older_epoch_page_from_start(&mut self, epoch_start: usize, epoch: &str) {
        let epoch_messages = self.messages[epoch_start..].to_vec();
        self.message_image_sources.clear();
        let has_unanswered_proposal = self.has_unanswered_proposal;
        self.messages.clear();
        self.start = 0;
        self.total = epoch_messages.len();
        self.active_question_index = active_question_index(&epoch_messages);
        let (stable_start, stable_end, stable_digest) = Self::stable_range(0, &epoch_messages);
        self.stable_start = stable_start;
        self.stable_end = stable_end;
        self.stable_digest = stable_digest;
        self.has_unanswered_proposal = has_unanswered_proposal;
        self.epoch = Some(epoch.to_owned());
        self.older_cursor = None;
    }

    pub(super) fn rebase_image_sources(&mut self, start: usize, end: usize) {
        self.message_image_sources = std::mem::take(&mut self.message_image_sources)
            .into_iter()
            .filter_map(|(index, sources)| {
                (start <= index && index < end).then(|| (index - start, sources))
            })
            .collect();
    }

    fn apply_latest_epoch_reset(&mut self) {
        let page_start = self
            .messages
            .len()
            .saturating_sub(INITIAL_EPOCH_MESSAGE_COUNT);
        self.set_initial_epoch_page(self.messages[page_start..].to_vec(), page_start > 0);
        self.epoch_reset = true;
    }

    pub(super) fn stable_range(
        stable_start: usize,
        messages: &[ChatItem],
    ) -> (Option<usize>, Option<usize>, Option<String>) {
        let stable_end = messages.len().saturating_sub(RECENT_TAIL_MESSAGE_COUNT);
        let stable_digest = (stable_start < stable_end)
            .then(|| message_digest(&messages[stable_start..stable_end]))
            .flatten();
        (
            stable_digest.as_ref().map(|_| stable_start),
            stable_digest.as_ref().map(|_| stable_end),
            stable_digest,
        )
    }

    fn apply_numeric_range(&mut self, range: MessageRange) {
        let digest_matches = range
            .stable_start
            .zip(range.stable_end)
            .zip(range.stable_digest.as_deref())
            .is_some_and(|((start, end), digest)| {
                start <= end
                    && end <= self.messages.len()
                    && message_digest(&self.messages[start..end]).as_deref() == Some(digest)
            });
        let (start, end) = if let Some(before) = range.before {
            let end = before.min(self.total);
            (end.saturating_sub(range.limit.unwrap_or_default()), end)
        } else if let Some(from) = range.from {
            let start = if digest_matches {
                range.stable_end.unwrap_or(from).min(self.total)
            } else {
                from.min(self.total)
            };
            let end = range.limit.map_or(self.total, |limit| {
                start.saturating_add(limit).min(self.total)
            });
            (start, end)
        } else if let Some(limit) = range.limit {
            (self.total.saturating_sub(limit), self.total)
        } else {
            (0, self.total)
        };

        let stable_start = range.from.unwrap_or(start).min(self.total);
        let stable_end = self.total.saturating_sub(RECENT_TAIL_MESSAGE_COUNT);
        let stable_digest = (range.before.is_none() && stable_start < stable_end)
            .then(|| message_digest(&self.messages[stable_start..stable_end]))
            .flatten();

        self.message_image_sources
            .retain(|index, _| start <= *index && *index < end);
        self.messages = self.messages[start..end].to_vec();
        self.start = start;
        self.stable_start = stable_digest.as_ref().map(|_| stable_start);
        self.stable_end = stable_digest.as_ref().map(|_| stable_end);
        self.stable_digest = stable_digest;
    }
}

fn active_question_index(messages: &[ChatItem]) -> Option<usize> {
    messages
        .iter()
        .rposition(|message| matches!(message, ChatItem::Question { .. }))
}

fn message_digest(messages: &[ChatItem]) -> Option<String> {
    let encoded = serde_json::to_vec(messages).ok()?;
    Some(crate::shared::hex::encode(&Sha256::digest(encoded)))
}

fn message_digests(messages: &[ChatItem]) -> Option<Vec<String>> {
    messages
        .iter()
        .map(|message| message_digest(std::slice::from_ref(message)))
        .collect()
}

fn epoch_identity_digests(messages: &[ChatItem]) -> Option<Vec<(usize, String)>> {
    let mut digests = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        let Some(identity) = epoch_identity_message(message) else {
            continue;
        };
        digests.push((index, message_digest(std::slice::from_ref(&identity))?));
    }
    Some(digests)
}

fn epoch_identity_message(message: &ChatItem) -> Option<ChatItem> {
    let mut identity = match message {
        // Stored files are merged after parsing and cannot anchor transcript epochs.
        ChatItem::FileAttachment {
            origin: super::FileAttachmentOrigin::Stored,
            ..
        } => return None,
        message => message.clone(),
    };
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
            // Peer titles are resolved after parsing and can change independently.
            *session_title = None;
            normalize_image_availability(content);
        }
        ChatItem::QueuedUser { content, .. } | ChatItem::UserWithContent { content, .. } => {
            normalize_image_availability(content);
        }
        _ => {}
    }
    Some(identity)
}

fn normalize_image_availability(content: &mut [UserContentPart]) {
    for part in content {
        if let UserContentPart::Image { available, .. } = part {
            *available = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::{
        MessageEpochCursor, MessageRange, active_question_index, epoch_token_is_decodable,
        message_digests,
    };
    use crate::commands::agent::watch_web::messages::items::FileAttachmentOrigin;
    use crate::commands::agent::watch_web::messages::{ChatItem, ConversationResponse};

    #[test]
    fn epoch_token_decoding_rejects_malformed_values() {
        let valid = MessageEpochCursor {
            version: 3,
            anchor_count: 1,
            anchor_digests: vec!["a".repeat(64)],
            anchor_offset: 0,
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

    #[rstest]
    #[case::initial_page(MessageRange { limit: Some(100), ..MessageRange::default() }, Some(100))]
    #[case::older_page(MessageRange { limit: Some(100), before: Some(200), ..MessageRange::default() }, None)]
    #[case::stable_refresh(MessageRange { from: Some(0), ..MessageRange::default() }, None)]
    #[case::other_limit(MessageRange { limit: Some(50), ..MessageRange::default() }, None)]
    fn only_the_initial_hundred_message_page_uses_a_tail_window(
        #[case] range: MessageRange,
        #[case] expected: Option<usize>,
    ) {
        assert_eq!(range.initial_tail_window_limit(), expected);
    }

    #[rstest]
    #[case::initial_tail_page(
        MessageRange { limit: Some(100), ..MessageRange::default() },
        false,
    )]
    #[case::epoch_refresh(
        MessageRange { from: Some(0), epoch: Some("fixture-epoch".to_owned()), ..MessageRange::default() },
        false,
    )]
    #[case::bounded_epoch_refresh(
        MessageRange {
            from: Some(0),
            limit: Some(20),
            epoch: Some("fixture-epoch".to_owned()),
            ..MessageRange::default()
        },
        false,
    )]
    #[case::older_epoch_page(
        MessageRange {
            limit: Some(100),
            epoch: Some("fixture-epoch".to_owned()),
            older_cursor: Some("fixture-epoch".to_owned()),
            ..MessageRange::default()
        },
        false,
    )]
    #[case::unbounded_history(MessageRange::default(), true)]
    #[case::numeric_page(
        MessageRange { limit: Some(100), before: Some(100), ..MessageRange::default() },
        true,
    )]
    fn full_history_is_required_for_requests_other_than_tail_pages_and_epoch_refreshes(
        #[case] range: MessageRange,
        #[case] expected: bool,
    ) {
        assert_eq!(range.requires_full_history(), expected);
    }

    #[rstest]
    #[case::bounded_epoch_refresh(MessageRange {
        from: Some(20),
        limit: Some(10),
        epoch: Some("fixture-epoch".to_owned()),
        ..MessageRange::default()
    }, true)]
    #[case::unbounded_epoch_refresh(MessageRange {
        from: Some(20),
        epoch: Some("fixture-epoch".to_owned()),
        ..MessageRange::default()
    }, true)]
    #[case::numeric_from_limit(MessageRange {
        from: Some(20),
        limit: Some(10),
        ..MessageRange::default()
    }, false)]
    fn validates_epoch_refresh_page_parameters(
        #[case] range: MessageRange,
        #[case] expected: bool,
    ) {
        assert_eq!(range.is_valid(), expected);
    }

    #[test]
    fn bounded_epoch_refresh_returns_only_the_requested_newer_page() {
        let messages = (0..120)
            .map(|index| ChatItem::Assistant {
                id: None,
                text: format!("Fixture message {index}."),
            })
            .collect::<Vec<_>>();
        let page = messages[80..].to_vec();
        let epoch = MessageEpochCursor::from_messages(&page)
            .and_then(|cursor| cursor.encode())
            .unwrap();
        let mut actual = ConversationResponse {
            messages,
            ..ConversationResponse::default()
        };
        actual.update_metadata();

        actual.apply_range(MessageRange {
            from: Some(20),
            limit: Some(10),
            epoch: Some(epoch.clone()),
            ..MessageRange::default()
        });

        assert_eq!(
            actual,
            ConversationResponse {
                start: 20,
                total: 40,
                messages: (100..110)
                    .map(|index| ChatItem::Assistant {
                        id: None,
                        text: format!("Fixture message {index}."),
                    })
                    .collect(),
                epoch: Some(epoch.clone()),
                older_cursor: Some(epoch),
                ..ConversationResponse::default()
            },
        );
    }

    #[test]
    fn unbounded_from_range_keeps_the_existing_tail_poll_behavior() {
        let mut actual = ConversationResponse {
            messages: (0..120)
                .map(|index| ChatItem::Assistant {
                    id: None,
                    text: format!("Fixture message {index}."),
                })
                .collect(),
            ..ConversationResponse::default()
        };
        actual.update_metadata();

        actual.apply_range(MessageRange {
            from: Some(100),
            ..MessageRange::default()
        });

        assert_eq!(
            actual,
            ConversationResponse {
                start: 100,
                total: 120,
                messages: (100..120)
                    .map(|index| ChatItem::Assistant {
                        id: None,
                        text: format!("Fixture message {index}."),
                    })
                    .collect(),
                ..ConversationResponse::default()
            },
        );
    }

    #[test]
    fn older_epoch_page_exposes_its_requested_limit() {
        let range = MessageRange {
            limit: Some(100),
            epoch: Some("fixture-epoch".to_owned()),
            older_cursor: Some("fixture-epoch".to_owned()),
            ..MessageRange::default()
        };

        assert_eq!(range.older_page_limit(), Some(100));
    }

    #[test]
    fn numeric_range_keeps_image_sources_at_their_absolute_message_indices() {
        let sources = |key: &str| {
            std::collections::BTreeMap::from([(
                "/tmp/fixture.png".to_owned(),
                Some(format!("/api/answer-images/{key}")),
            )])
        };
        let mut conversation = ConversationResponse {
            messages: (0..4)
                .map(|index| ChatItem::Assistant {
                    id: None,
                    text: format!("Fixture message {index}."),
                })
                .collect(),
            message_image_sources: std::collections::BTreeMap::from([
                (1, sources("first")),
                (3, sources("last")),
            ]),
            ..ConversationResponse::default()
        };
        conversation.update_metadata();

        conversation.apply_range(MessageRange {
            before: Some(4),
            limit: Some(2),
            ..MessageRange::default()
        });

        assert_eq!(
            (
                conversation.start,
                conversation.messages,
                conversation.message_image_sources,
            ),
            (
                2,
                vec![
                    ChatItem::Assistant {
                        id: None,
                        text: "Fixture message 2.".to_owned(),
                    },
                    ChatItem::Assistant {
                        id: None,
                        text: "Fixture message 3.".to_owned(),
                    },
                ],
                std::collections::BTreeMap::from([(3, sources("last"))]),
            ),
        );
    }

    #[test]
    fn initial_epoch_page_discards_image_sources_before_its_start() {
        let sources = |key: &str| {
            std::collections::BTreeMap::from([(
                "/tmp/fixture.png".to_owned(),
                Some(format!("/api/answer-images/{key}")),
            )])
        };
        let mut conversation = ConversationResponse {
            messages: (0..120)
                .map(|index| ChatItem::Assistant {
                    id: None,
                    text: format!("Fixture message {index}."),
                })
                .collect(),
            initial_epoch: true,
            message_image_sources: std::collections::BTreeMap::from([
                (0, sources("before-page")),
                (25, sources("first-visible")),
                (119, sources("last-visible")),
            ]),
            ..ConversationResponse::default()
        };
        conversation.update_metadata();

        conversation.apply_range(MessageRange {
            limit: Some(100),
            ..MessageRange::default()
        });

        assert_eq!(
            conversation.message_image_sources,
            std::collections::BTreeMap::from([
                (5, sources("first-visible")),
                (99, sources("last-visible")),
            ]),
        );
    }

    #[test]
    fn epoch_range_rebases_image_sources_after_earlier_messages_are_removed() {
        let messages = (0..120)
            .map(|index| ChatItem::Assistant {
                id: None,
                text: format!("Fixture message {index}."),
            })
            .collect::<Vec<_>>();
        let epoch_start = 80;
        let epoch = MessageEpochCursor::from_messages(&messages[epoch_start..])
            .and_then(|cursor| cursor.encode())
            .unwrap();
        let sources = std::collections::BTreeMap::from([(
            "/tmp/fixture.png".to_owned(),
            Some("/api/answer-images/fixture-key".to_owned()),
        )]);
        let mut conversation = ConversationResponse {
            messages,
            message_image_sources: std::collections::BTreeMap::from([(85, sources.clone())]),
            ..ConversationResponse::default()
        };
        conversation.update_metadata();

        conversation.apply_range(MessageRange {
            from: Some(0),
            epoch: Some(epoch),
            ..MessageRange::default()
        });

        assert_eq!(
            (
                conversation.start,
                conversation.messages,
                conversation.message_image_sources,
            ),
            (
                0,
                (80..120)
                    .map(|index| ChatItem::Assistant {
                        id: None,
                        text: format!("Fixture message {index}."),
                    })
                    .collect::<Vec<_>>(),
                std::collections::BTreeMap::from([(5, sources)]),
            ),
        );
    }

    #[test]
    fn full_initial_page_without_history_has_no_older_cursor() {
        let messages = (0..50)
            .map(|index| ChatItem::Assistant {
                id: None,
                text: format!("Fixture message {index}."),
            })
            .collect::<Vec<_>>();
        let epoch = MessageEpochCursor::from_messages(&messages).and_then(|cursor| cursor.encode());
        let (stable_start, stable_end, stable_digest) =
            ConversationResponse::stable_range(0, &messages);
        let mut actual = ConversationResponse {
            messages: messages.clone(),
            initial_epoch: true,
            ..ConversationResponse::default()
        };
        actual.update_metadata();
        actual.apply_range(MessageRange {
            limit: Some(100),
            ..MessageRange::default()
        });

        assert_eq!(
            actual,
            ConversationResponse {
                messages: messages.clone(),
                total: messages.len(),
                stable_start,
                stable_end,
                stable_digest,
                epoch,
                initial_epoch: true,
                ..ConversationResponse::default()
            },
        );
    }

    #[test]
    fn epoch_anchor_keeps_transcript_attachments_after_stored_files_are_merged() {
        let transcript_attachment = ChatItem::FileAttachment {
            files: vec![
                crate::commands::agent::watch_web::file_attachments::ChatFile {
                    name: "fixture-transcript.txt".to_owned(),
                    source: "/api/sessions/fixture-session/transcript-files/fixture-tool/0"
                        .to_owned(),
                    size: 16,
                    is_image: false,
                    preview_type:
                        crate::commands::agent::file_attachment_support::FilePreviewType::Text,
                    available: true,
                },
            ],
            caption: Some("Fixture transcript attachment".to_owned()),
            origin: super::super::FileAttachmentOrigin::Transcript,
            timestamp: Some("2026-01-01T00:00:00+00:00".to_owned()),
        };
        let mut transcript_messages = vec![ChatItem::Peer {
            direction: crate::commands::agent::watch_web::messages::PeerDirection::From,
            session_id: "fixture-peer-session".to_owned(),
            session_title: None,
            content: vec![
                crate::commands::agent::watch_web::messages::UserContentPart::Text {
                    text: "Fixture peer message.".to_owned(),
                },
            ],
            timestamp: Some("2026-01-01T00:00:00+00:00".to_owned()),
            failed: false,
        }];
        transcript_messages.insert(0, transcript_attachment);
        transcript_messages.extend((0..30).map(|index| ChatItem::Assistant {
            id: None,
            text: format!("Fixture message {index}."),
        }));
        let mut enriched_messages = transcript_messages.clone();
        if let ChatItem::Peer { session_title, .. } = &mut enriched_messages[0] {
            *session_title = Some("Fixture peer title".to_owned());
        }
        enriched_messages.insert(
            2,
            ChatItem::FileAttachment {
                files: vec![
                    crate::commands::agent::watch_web::file_attachments::ChatFile {
                        name: "fixture-stored.txt".to_owned(),
                        source: "/api/sessions/fixture-session/files/fixture-file".to_owned(),
                        size: 12,
                        is_image: false,
                        preview_type:
                            crate::commands::agent::file_attachment_support::FilePreviewType::Text,
                        available: true,
                    },
                ],
                caption: Some("Fixture stored file".to_owned()),
                origin: super::super::FileAttachmentOrigin::Stored,
                timestamp: Some("2026-01-01T00:00:01+00:00".to_owned()),
            },
        );
        let cursor = MessageEpochCursor::from_messages(&enriched_messages).unwrap();

        if let ChatItem::FileAttachment { files, .. } = &mut transcript_messages[0] {
            files[0].size = 0;
            files[0].is_image = true;
            files[0].preview_type =
                crate::commands::agent::file_attachment_support::FilePreviewType::Download;
            files[0].available = false;
        }

        assert_eq!(cursor.find_start(&transcript_messages), Some(0));
    }

    #[test]
    fn version_four_epoch_cursor_preserves_leading_stored_attachment_offset() {
        let mut messages = (0..200)
            .map(|index| ChatItem::Assistant {
                id: None,
                text: format!("Fixture message {index}."),
            })
            .collect::<Vec<_>>();
        messages.insert(
            100,
            ChatItem::FileAttachment {
                files: Vec::new(),
                caption: None,
                origin: FileAttachmentOrigin::Stored,
                timestamp: None,
            },
        );
        let page = messages[100..].to_vec();
        let decoded = MessageEpochCursor::from_messages(&page)
            .and_then(|cursor| cursor.encode())
            .and_then(|encoded| MessageEpochCursor::decode(&encoded))
            .unwrap();

        assert_eq!(
            (
                decoded.version,
                decoded.anchor_offset,
                decoded.find_start(&messages)
            ),
            (4, 1, Some(100)),
        );
    }

    #[test]
    fn epoch_anchor_matches_images_after_availability_changes() {
        let mut messages = vec![ChatItem::UserWithContent {
            id: None,
            content: vec![
                crate::commands::agent::watch_web::messages::UserContentPart::Image {
                    source: "/api/images/fixture-image".to_owned(),
                    available: true,
                },
            ],
            rewind_id: None,
            queued_prompt_id: None,
            timestamp: Some("2026-01-01T00:00:00+00:00".to_owned()),
            from: None,
        }];
        messages.extend((0..30).map(|index| ChatItem::Assistant {
            id: None,
            text: format!("Fixture message {index}."),
        }));
        let cursor = MessageEpochCursor::from_messages(&messages).unwrap();

        if let ChatItem::UserWithContent {
            id: None, content, ..
        } = &mut messages[0]
            && let crate::commands::agent::watch_web::messages::UserContentPart::Image {
                available,
                ..
            } = &mut content[0]
        {
            *available = false;
        }

        assert_eq!(cursor.find_start(&messages), Some(0));
    }

    #[test]
    fn version_two_epoch_cursors_keep_exact_matching() {
        let messages = (0..30)
            .map(|index| ChatItem::Assistant {
                id: None,
                text: format!("Fixture message {index}."),
            })
            .collect::<Vec<_>>();
        let cursor = MessageEpochCursor {
            version: 2,
            anchor_count: 10,
            anchor_digests: message_digests(&messages[..10]).unwrap(),
            anchor_offset: 0,
        };
        let decoded = cursor
            .encode()
            .and_then(|encoded| MessageEpochCursor::decode(&encoded))
            .unwrap();

        assert_eq!(decoded.find_start(&messages), Some(0));
    }

    #[test]
    fn epoch_refresh_keeps_anchor_when_tail_changes_and_messages_append() {
        let mut messages = (0..220)
            .map(|index| ChatItem::Assistant {
                id: None,
                text: format!("Fixture message {index}."),
            })
            .collect::<Vec<_>>();
        let epoch_start = 120;
        let initial_page = messages[epoch_start..].to_vec();
        let epoch = MessageEpochCursor::from_messages(&initial_page)
            .and_then(|cursor| cursor.encode())
            .unwrap();
        let (initial_stable_start, initial_stable_end, initial_stable_digest) =
            ConversationResponse::stable_range(0, &initial_page);
        messages[219] = ChatItem::Assistant {
            id: None,
            text: "Updated fixture tail message.".to_owned(),
        };
        messages.push(ChatItem::Assistant {
            id: None,
            text: "Appended fixture message.".to_owned(),
        });

        let mut actual_refresh = ConversationResponse {
            messages: messages.clone(),
            ..ConversationResponse::default()
        };
        actual_refresh.update_metadata();
        actual_refresh.apply_range(MessageRange {
            from: Some(0),
            stable_start: initial_stable_start,
            stable_end: initial_stable_end,
            stable_digest: initial_stable_digest,
            epoch: Some(epoch.clone()),
            older_cursor: Some(epoch.clone()),
            ..MessageRange::default()
        });

        let refreshed_epoch_messages = messages[epoch_start..].to_vec();
        let refreshed_tail = refreshed_epoch_messages[80..].to_vec();
        let (stable_start, stable_end, stable_digest) =
            ConversationResponse::stable_range(0, &refreshed_epoch_messages);

        let mut actual_older = ConversationResponse {
            messages: messages.clone(),
            ..ConversationResponse::default()
        };
        actual_older.update_metadata();
        actual_older.apply_range(MessageRange {
            limit: Some(100),
            epoch: Some(epoch.clone()),
            older_cursor: Some(epoch.clone()),
            ..MessageRange::default()
        });

        let older_page = messages[20..epoch_start].to_vec();
        let older_epoch_messages = messages[20..].to_vec();
        let older_cursor =
            MessageEpochCursor::from_messages(&older_page).and_then(|cursor| cursor.encode());
        let (older_stable_start, older_stable_end, older_stable_digest) =
            ConversationResponse::stable_range(0, &older_epoch_messages);
        assert_eq!(
            (actual_refresh, actual_older),
            (
                ConversationResponse {
                    start: 80,
                    total: refreshed_epoch_messages.len(),
                    messages: refreshed_tail,
                    active_question_index: active_question_index(&refreshed_epoch_messages),
                    stable_start,
                    stable_end,
                    stable_digest,
                    epoch: Some(epoch.clone()),
                    older_cursor: Some(epoch),
                    ..ConversationResponse::default()
                },
                ConversationResponse {
                    start: 0,
                    total: older_epoch_messages.len(),
                    messages: older_page.clone(),
                    active_question_index: active_question_index(&older_epoch_messages),
                    stable_start: older_stable_start,
                    stable_end: older_stable_end,
                    stable_digest: older_stable_digest,
                    epoch: older_cursor.clone(),
                    older_cursor,
                    ..ConversationResponse::default()
                },
            ),
        );
    }
}
