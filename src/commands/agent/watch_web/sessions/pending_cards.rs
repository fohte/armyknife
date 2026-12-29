use std::collections::{HashMap, HashSet};

use sha2::{Digest, Sha256};

use crate::commands::agent::proposal::ProposalBody;
use crate::commands::agent::store;

pub(super) type VisiblePendingCards = (
    Vec<store::UnansweredProposalRow>,
    Vec<store::IncompleteAgentTodo>,
    HashMap<String, String>,
);

pub(super) fn visible_pending_cards(
    proposals: Vec<store::UnansweredProposalRow>,
    todos: Vec<store::IncompleteAgentTodo>,
    visible_session_ids: &HashSet<&str>,
) -> anyhow::Result<VisiblePendingCards> {
    let proposals = proposals
        .into_iter()
        .filter(|(session_id, _, _, _)| visible_session_ids.contains(session_id.as_str()))
        .collect::<Vec<_>>();
    let mut proposal_titles = HashMap::new();
    for (session_id, _seq, body, _created_at) in &proposals {
        let proposal: ProposalBody = serde_json::from_str(body)?;
        proposal_titles
            .entry(session_id.clone())
            .or_insert(proposal.title);
    }
    let todos = todos
        .into_iter()
        .filter(|todo| visible_session_ids.contains(todo.session_id.as_str()))
        .collect();
    Ok((proposals, todos, proposal_titles))
}

pub(super) fn build_pending_card_revisions(
    proposals: &[store::UnansweredProposalRow],
    todos: &[store::IncompleteAgentTodo],
) -> HashMap<String, String> {
    let mut revisions = HashMap::<String, Sha256>::new();
    for (session_id, seq, body, _created_at) in proposals {
        let revision = revisions.entry(session_id.clone()).or_default();
        revision.update(b"proposal\0");
        revision.update((*seq).to_be_bytes());
        revision.update((body.len() as u64).to_be_bytes());
        revision.update(body.as_bytes());
    }
    for todo in todos {
        let revision = revisions.entry(todo.session_id.clone()).or_default();
        revision.update(b"todo\0");
        revision.update(todo.seq.to_be_bytes());
        revision.update((todo.title.len() as u64).to_be_bytes());
        revision.update(todo.title.as_bytes());
        match &todo.detail {
            Some(detail) => {
                revision.update([1]);
                revision.update((detail.len() as u64).to_be_bytes());
                revision.update(detail.as_bytes());
            }
            None => revision.update([0]),
        }
        revision.update([u8::from(todo.folded)]);
        revision.update([u8::from(todo.added_folded)]);
    }
    revisions
        .into_iter()
        .map(|(session_id, revision)| {
            let digest = revision.finalize();
            (session_id, crate::shared::hex::encode(&digest))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use chrono::{TimeZone, Utc};
    use rstest::rstest;

    use super::visible_pending_cards;
    use crate::commands::agent::store;

    #[rstest]
    fn ignores_cards_for_sessions_absent_from_snapshot_before_decoding_proposals() {
        let created_at = Utc.timestamp_opt(1_000, 0).unwrap();
        let visible_proposal = (
            "fixture-visible-session".to_string(),
            1,
            r#"{"title":"Visible choice","summary":null,"options":[]}"#.to_string(),
            created_at,
        );
        let visible_todo = store::IncompleteAgentTodo {
            session_id: "fixture-visible-session".to_string(),
            seq: 1,
            title: "Visible follow-up".to_string(),
            detail: None,
            folded: false,
            added_folded: false,
            created_at,
        };
        let visible_session_ids = HashSet::from(["fixture-visible-session"]);

        let actual = visible_pending_cards(
            vec![
                visible_proposal.clone(),
                (
                    "fixture-archived-session".to_string(),
                    1,
                    "invalid proposal body".to_string(),
                    created_at,
                ),
            ],
            vec![
                visible_todo.clone(),
                store::IncompleteAgentTodo {
                    session_id: "fixture-archived-session".to_string(),
                    seq: 1,
                    title: "Archived follow-up".to_string(),
                    detail: None,
                    folded: false,
                    added_folded: false,
                    created_at,
                },
            ],
            &visible_session_ids,
        )
        .expect("visible pending cards should load");

        assert_eq!(
            actual,
            (
                vec![visible_proposal],
                vec![visible_todo],
                HashMap::from([(
                    "fixture-visible-session".to_string(),
                    "Visible choice".to_string(),
                )]),
            ),
        );
    }
}
