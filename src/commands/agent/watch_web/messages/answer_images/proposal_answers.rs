use std::path::Path;

use super::super::proposals::{ProposalItem, sent_proposal_answer};
use super::{attach_unavailable_images, attach_with_storage_root, markdown_image_paths};

/// Gives the images in the comment of a message that answers a proposal the sources that the
/// proposal's card has.
pub(super) fn attach_to_proposal_answers(
    session_id: &str,
    conversation: &mut super::super::ConversationResponse,
    proposals: &[ProposalItem],
    storage_root: Option<&Path>,
) {
    for (message_index, message) in conversation.messages.iter().enumerate() {
        let Some(answer) = sent_proposal_answer(message, proposals) else {
            continue;
        };
        let (Some(comment), Some(proposal)) = (
            answer.comment,
            proposals.iter().find(|proposal| proposal.seq == answer.seq),
        ) else {
            continue;
        };
        let mut card = super::super::ConversationResponse {
            messages: vec![proposal.item.clone()],
            ..Default::default()
        };
        match storage_root {
            Some(storage_root) => attach_with_storage_root(session_id, &mut card, storage_root),
            None => attach_unavailable_images(&mut card),
        }
        let Some(mut sources) = card.message_image_sources.remove(&0) else {
            continue;
        };
        // The card also has the images of the proposal itself, which the message does not show.
        let in_comment = markdown_image_paths(&comment);
        sources.retain(|path, _| in_comment.contains(path));
        if !sources.is_empty() {
            conversation
                .message_image_sources
                .insert(conversation.start + message_index, sources);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use rstest::rstest;

    use super::super::super::proposals::ProposalItem;
    use super::super::super::{ChatItem, ConversationResponse};
    use super::super::{attach_with_storage_root, image_key};
    use super::attach_to_proposal_answers;
    use crate::commands::agent::proposal::ProposalAnswer;

    const PNG_HEADER: &[u8] = &[137, 80, 78, 71, 13, 10, 26, 10];

    #[rstest]
    fn gives_an_answer_message_the_image_source_of_its_card() {
        let images = tempfile::tempdir().unwrap();
        let storage = tempfile::tempdir().unwrap();
        let in_summary = images.path().join("summary.png");
        let in_comment = images.path().join("comment.png");
        fs::write(&in_summary, PNG_HEADER).unwrap();
        fs::write(&in_comment, PNG_HEADER).unwrap();
        let card = ChatItem::Proposal {
            seq: 4,
            title: "A choice".to_owned(),
            summary: Some(format!("![](<{}>)", in_summary.display())),
            options: Vec::new(),
            answer: Some(ProposalAnswer {
                choice: None,
                comment: Some(format!("![](<{}>)", in_comment.display())),
            }),
            resolved: true,
            resolution: None,
            session_ended_at: None,
            comment: None,
        };
        let proposals = [ProposalItem {
            seq: 4,
            created_at: chrono::DateTime::UNIX_EPOCH,
            item: card.clone(),
        }];
        let mut conversation = ConversationResponse {
            messages: vec![
                card.clone(),
                ChatItem::User {
                    id: None,
                    text: "proposal-4 A choice: none of the options fit. Propose another option."
                        .to_owned(),
                    rewind_id: None,
                    queued_prompt_id: None,
                    timestamp: None,
                    from: None,
                },
            ],
            ..ConversationResponse::default()
        };

        attach_with_storage_root("fixture-session", &mut conversation, storage.path());
        attach_to_proposal_answers(
            "fixture-session",
            &mut conversation,
            &proposals,
            Some(storage.path()),
        );

        let source = |path: &std::path::Path| {
            let path = path.display().to_string();
            let key = image_key("fixture-session", &card, &path).unwrap();
            (
                path,
                Some(format!("/api/sessions/fixture-session/answer-images/{key}")),
            )
        };
        assert_eq!(
            conversation.message_image_sources,
            BTreeMap::from([
                (
                    0,
                    BTreeMap::from([source(&in_summary), source(&in_comment)])
                ),
                (1, BTreeMap::from([source(&in_comment)])),
            ]),
        );
    }
}
