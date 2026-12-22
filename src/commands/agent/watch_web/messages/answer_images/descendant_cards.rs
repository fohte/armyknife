use std::path::Path;

use super::super::pending_cards::PendingCard;
use super::{attach_unavailable_images, attach_with_storage_root};

pub(super) fn attach_pending_cards_with_storage_root(
    cards: &mut [PendingCard],
    storage_root: Option<&Path>,
) {
    for card in cards {
        let mut conversation = super::super::ConversationResponse {
            messages: vec![card.item.item.clone()],
            ..Default::default()
        };
        if let Some(storage_root) = storage_root {
            attach_with_storage_root(&card.session_id, &mut conversation, storage_root);
        } else {
            attach_unavailable_images(&mut conversation);
        }
        card.image_sources = conversation
            .message_image_sources
            .remove(&0)
            .unwrap_or_default();
    }
}
