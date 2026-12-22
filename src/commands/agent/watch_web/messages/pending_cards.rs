use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::items::{ChatItem, is_pending_card};
use super::proposals::{ProposalItem, proposal_chat_item};
use crate::commands::agent::store::AgentTodo;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PendingCard {
    pub(super) session_id: String,
    session_title: String,
    #[serde(skip_serializing_if = "bool_is_false")]
    own: bool,
    pub(super) item: PendingCardItem,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) image_sources: BTreeMap<String, Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PendingCardItem {
    #[serde(flatten)]
    pub(super) item: ChatItem,
    created_at: DateTime<Utc>,
}

impl PendingCard {
    pub(super) fn new(
        session_id: String,
        session_title: String,
        own: bool,
        item: ChatItem,
        created_at: DateTime<Utc>,
    ) -> Self {
        Self {
            session_id,
            session_title,
            own,
            item: PendingCardItem { item, created_at },
            image_sources: BTreeMap::new(),
        }
    }
}

pub(super) fn own_pending_cards(
    session_id: &str,
    session_title: &str,
    messages: &[ChatItem],
    proposals: &[ProposalItem],
    todos: &[AgentTodo],
) -> Vec<PendingCard> {
    let proposal_created_at = proposals
        .iter()
        .map(|proposal| (proposal.seq, proposal.created_at))
        .collect::<HashMap<_, _>>();
    let todo_created_at = todos
        .iter()
        .map(|todo| (todo.seq, todo.created_at))
        .collect::<HashMap<_, _>>();
    messages
        .iter()
        .filter(|item| is_pending_card(item))
        .filter_map(|item| {
            let created_at = match item {
                ChatItem::Proposal { seq, .. } => proposal_created_at.get(seq).copied(),
                ChatItem::Todo { seq, .. } => todo_created_at.get(seq).copied(),
                _ => None,
            }?;
            Some(PendingCard::new(
                session_id.to_owned(),
                session_title.to_owned(),
                true,
                item.clone(),
                created_at,
            ))
        })
        .collect()
}

pub(super) fn todo_chat_item(todo: AgentTodo) -> ChatItem {
    ChatItem::Todo {
        seq: todo.seq,
        title: todo.title,
        detail: todo.detail,
        folded: todo.folded,
        added_folded: todo.added_folded,
        completed: todo.completed_at.is_some(),
        resolution: todo.resolution,
        session_ended_at: super::withdrawal::session_ended_at(
            todo.withdrawal_reason,
            todo.completed_at.as_ref(),
        ),
        comment: todo.comment,
    }
}

pub(super) fn descendant_pending_cards(
    session_id: &str,
    loaders: &super::RouteLoaders,
) -> Vec<PendingCard> {
    let mut descendants = match loaders.sessions() {
        Ok(sessions) => sessions,
        Err(error) => {
            tracing::warn!(%error, session_id, "failed to list descendant sessions for messages");
            return Vec::new();
        }
    }
    .into_iter()
    .filter(|session| {
        session.session_id != session_id
            && session
                .ancestor_session_ids
                .iter()
                .any(|ancestor_id| ancestor_id == session_id)
    })
    .collect::<Vec<_>>();
    descendants.sort_by_key(|session| (session.created_at, session.session_id.clone()));

    let descendant_ids = descendants
        .iter()
        .map(|session| session.session_id.clone())
        .collect::<Vec<_>>();
    let mut batch_cards = match loaders.load_pending_descendant_cards(&descendant_ids) {
        Ok(cards) => cards,
        Err(error) => {
            tracing::warn!(%error, session_id, "failed to batch-load descendant cards");
            None
        }
    };

    let mut pending_cards = Vec::new();
    for session in descendants {
        let session_title = super::super::sessions::cached_session_display_name(&session);
        let session_cards = batch_cards
            .as_mut()
            .map(|cards_by_session| {
                cards_by_session
                    .remove(&session.session_id)
                    .unwrap_or_default()
            })
            .unwrap_or_else(|| load_descendant_session_cards(&session.session_id, loaders));
        for proposal in session_cards.proposals {
            match proposal_chat_item(&proposal) {
                Ok(proposal_card) if is_pending_card(&proposal_card.item) => {
                    pending_cards.push(PendingCard::new(
                        session.session_id.clone(),
                        session_title.clone(),
                        false,
                        proposal_card.item,
                        proposal.created_at,
                    ));
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(
                    %error,
                    session_id = %session.session_id,
                    seq = proposal.seq,
                    "failed to parse descendant proposal card"
                ),
            }
        }
        for todo in session_cards.todos {
            let created_at = todo.created_at;
            let item = todo_chat_item(todo);
            if is_pending_card(&item) {
                pending_cards.push(PendingCard::new(
                    session.session_id.clone(),
                    session_title.clone(),
                    false,
                    item,
                    created_at,
                ));
            }
        }
    }
    pending_cards
}

fn load_descendant_session_cards(
    session_id: &str,
    loaders: &super::RouteLoaders,
) -> super::routes::PendingSessionCards {
    let proposals = match (loaders.proposals)(session_id) {
        Ok(proposals) => proposals,
        Err(error) => {
            tracing::warn!(%error, session_id, "failed to load descendant proposals");
            Vec::new()
        }
    };
    let todos = match (loaders.todos)(session_id) {
        Ok(todos) => todos,
        Err(error) => {
            tracing::warn!(%error, session_id, "failed to load descendant todos");
            Vec::new()
        }
    };
    super::routes::PendingSessionCards { proposals, todos }
}

fn bool_is_false(value: &bool) -> bool {
    !value
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};

    use super::{own_pending_cards, todo_chat_item};
    use crate::commands::agent::store::AgentTodo;
    use crate::commands::agent::watch_web::messages::items::ChatItem;
    use crate::commands::agent::watch_web::messages::proposals::ProposalItem;

    #[test]
    fn own_pending_cards_use_registered_times_from_loaded_items() {
        let proposal_created_at = Utc
            .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
            .single()
            .expect("fixture timestamp should be valid");
        let todo_created_at = Utc
            .with_ymd_and_hms(2026, 1, 1, 0, 1, 0)
            .single()
            .expect("fixture timestamp should be valid");
        let proposal = ProposalItem {
            seq: 1,
            created_at: proposal_created_at,
            resolved_at: None,
            item: ChatItem::Proposal {
                seq: 1,
                title: "Choose the sample approach".to_owned(),
                summary: None,
                options: Vec::new(),
                answer: None,
                resolved: false,
                resolution: None,
                session_ended_at: None,
                comment: None,
            },
        };
        let todo = AgentTodo {
            session_id: "sample-session".to_owned(),
            seq: 2,
            title: "Review the sample result".to_owned(),
            detail: None,
            folded: false,
            added_folded: false,
            created_at: todo_created_at,
            completed_at: None,
            resolution: None,
            withdrawal_reason: None,
            comment: None,
        };
        let todo_item = todo_chat_item(todo.clone());
        let messages = vec![proposal.item.clone(), todo_item.clone()];
        let cards = own_pending_cards(
            "sample-session",
            "Review the sample flow",
            &messages,
            std::slice::from_ref(&proposal),
            &[todo],
        );

        assert_eq!(
            cards
                .into_iter()
                .map(|card| (card.item.item, card.item.created_at))
                .collect::<Vec<_>>(),
            vec![
                (proposal.item, proposal_created_at),
                (todo_item, todo_created_at),
            ],
        );
    }
}
