pub(super) use super::epoch_cursor::{
    MessageEpochCursor, epoch_token_is_decodable, message_digest,
};
use super::{ChatItem, ConversationResponse};

const RECENT_TAIL_MESSAGE_COUNT: usize = 20;
const MAX_EPOCH_TOKEN_BYTES: usize = 4096;
pub(super) const INITIAL_EPOCH_MESSAGE_COUNT: usize = 100;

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
            // With a limit, the epoch may be older than the tail window.
            && !(self.epoch.is_some()
                && self.from.is_some()
                && self.limit.is_none()
                && self.before.is_none())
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
        self.stable_start = None;
        self.stable_end = None;
        self.stable_digest = None;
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
        self.stable_start = None;
        self.stable_end = None;
        self.stable_digest = None;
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
        let digest_matches = range.limit.is_none()
            && range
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
        let stable_digest =
            (range.before.is_none() && range.limit.is_none() && stable_start < stable_end)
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

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::{
        INITIAL_EPOCH_MESSAGE_COUNT, MessageEpochCursor, MessageRange, RECENT_TAIL_MESSAGE_COUNT,
        active_question_index,
    };
    use crate::commands::agent::watch_web::messages::items::FileAttachmentOrigin;
    use crate::commands::agent::watch_web::messages::{ChatItem, ConversationResponse};

    fn message(index: usize) -> ChatItem {
        ChatItem::Assistant {
            id: None,
            text: format!("Fixture message {index}."),
            timestamp: None,
        }
    }

    fn stored_attachment() -> ChatItem {
        ChatItem::FileAttachment {
            files: Vec::new(),
            caption: None,
            origin: FileAttachmentOrigin::Stored,
            timestamp: None,
        }
    }

    fn response_snapshot(response: &ConversationResponse) -> serde_json::Value {
        let mut value = serde_json::to_value(response).unwrap();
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

    #[rstest]
    #[case::initial_cursor(120, 21, None)]
    #[case::older_cursor(161, 40, Some(22))]
    fn removing_a_leading_stored_attachment_resets_the_epoch_page(
        #[case] source_message_count: usize,
        #[case] stored_index: usize,
        #[case] older_page_limit: Option<usize>,
    ) {
        let mut original_messages = (0..source_message_count).map(message).collect::<Vec<_>>();
        original_messages.insert(stored_index, stored_attachment());
        let mut initial = ConversationResponse {
            messages: original_messages.clone(),
            initial_epoch: true,
            ..ConversationResponse::default()
        };
        initial.update_metadata();
        initial.apply_range(MessageRange {
            limit: Some(INITIAL_EPOCH_MESSAGE_COUNT),
            ..MessageRange::default()
        });
        let initial_epoch = initial.epoch.clone().unwrap();
        let (cursor, limit) = if let Some(limit) = older_page_limit {
            let mut older = ConversationResponse {
                messages: original_messages.clone(),
                ..ConversationResponse::default()
            };
            older.update_metadata();
            older.apply_range(MessageRange {
                limit: Some(limit),
                epoch: Some(initial_epoch.clone()),
                older_cursor: Some(initial_epoch.clone()),
                ..MessageRange::default()
            });
            (older.epoch.unwrap(), limit)
        } else {
            (initial_epoch, INITIAL_EPOCH_MESSAGE_COUNT)
        };
        let mut reparsed_messages = original_messages;
        reparsed_messages.remove(stored_index);
        let mut actual = ConversationResponse {
            messages: reparsed_messages.clone(),
            ..ConversationResponse::default()
        };
        actual.update_metadata();
        actual.apply_range(MessageRange {
            limit: Some(limit),
            epoch: Some(cursor.clone()),
            older_cursor: Some(cursor),
            ..MessageRange::default()
        });

        let latest_start = reparsed_messages.len() - INITIAL_EPOCH_MESSAGE_COUNT;
        let expected = ConversationResponse {
            messages: reparsed_messages[latest_start..].to_vec(),
            start: 0,
            total: INITIAL_EPOCH_MESSAGE_COUNT,
            has_unanswered_proposal: false,
            active_question_index: None,
            stable_start: Some(0),
            stable_end: Some(INITIAL_EPOCH_MESSAGE_COUNT - RECENT_TAIL_MESSAGE_COUNT),
            stable_digest: Some("digest".to_owned()),
            epoch: Some("epoch".to_owned()),
            older_cursor: Some("epoch".to_owned()),
            epoch_reset: true,
            ..ConversationResponse::default()
        };

        assert_eq!(response_snapshot(&actual), response_snapshot(&expected));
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
    #[case::bounded_epoch_page(
        MessageRange {
            from: Some(0),
            limit: Some(20),
            epoch: Some("fixture-epoch".to_owned()),
            ..MessageRange::default()
        },
        true,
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
    fn bounded_epoch_refresh_ignores_stable_range_and_returns_no_stable_range() {
        let messages = (0..300).map(message).collect::<Vec<_>>();
        let page = messages[100..].to_vec();
        let epoch = MessageEpochCursor::from_messages(&page)
            .and_then(|cursor| cursor.encode())
            .unwrap();
        let stable_digest = super::message_digest(&messages[141..280]);
        let mut actual = ConversationResponse {
            messages,
            ..ConversationResponse::default()
        };
        actual.update_metadata();

        actual.apply_range(MessageRange {
            from: Some(41),
            limit: Some(10),
            stable_start: Some(41),
            stable_end: Some(180),
            stable_digest,
            epoch: Some(epoch.clone()),
            ..MessageRange::default()
        });

        assert_eq!(
            response_snapshot(&actual),
            serde_json::json!({
                "messages": (141..151).map(message).collect::<Vec<_>>(),
                "backgroundTasks": [],
                "start": 41,
                "total": 200,
                "hasUnansweredProposal": false,
                "activeQuestionIndex": null,
                "epoch": "epoch",
                "olderCursor": "epoch",
            }),
        );
    }

    #[test]
    fn unbounded_from_range_keeps_the_existing_tail_poll_behavior() {
        let mut actual = ConversationResponse {
            messages: (0..120)
                .map(|index| ChatItem::Assistant {
                    id: None,
                    text: format!("Fixture message {index}."),
                    timestamp: None,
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
                        timestamp: None,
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
                    timestamp: None,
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
                        timestamp: None,
                    },
                    ChatItem::Assistant {
                        id: None,
                        text: "Fixture message 3.".to_owned(),
                        timestamp: None,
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
                    timestamp: None,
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
                timestamp: None,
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
                        timestamp: None,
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
                timestamp: None,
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
    fn epoch_refresh_keeps_anchor_when_tail_changes_and_messages_append() {
        let mut messages = (0..220)
            .map(|index| ChatItem::Assistant {
                id: None,
                text: format!("Fixture message {index}."),
                timestamp: None,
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
            timestamp: None,
        };
        messages.push(ChatItem::Assistant {
            id: None,
            text: "Appended fixture message.".to_owned(),
            timestamp: None,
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
                    epoch: older_cursor.clone(),
                    older_cursor,
                    ..ConversationResponse::default()
                },
            ),
        );
    }
}
