use std::collections::HashSet;

use anyhow::Result;
use axum::body::Body;
use axum::extract::Path as AxumPath;
use axum::extract::Query;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::commands::agent::types::SessionStatus;

use super::ChatItem;
use super::conversation::{
    load_conversation_with_initial_tail_window, load_conversation_with_queued_prompts,
    load_conversation_with_queued_prompts_for_range,
};
use super::proposals::proposal_chat_item;
use super::range::MessageRange;
use super::routes::MessagesRouteState;

type LoadedConversationData = (
    super::ConversationResponse,
    Option<crate::commands::agent::vibe::VibeState>,
    Vec<PendingDescendantCard>,
);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MessagesQuery {
    around: Option<String>,
    limit: Option<usize>,
    before: Option<usize>,
    from: Option<usize>,
    stable_start: Option<usize>,
    stable_end: Option<usize>,
    stable_digest: Option<String>,
    epoch: Option<String>,
    older_cursor: Option<String>,
    pending_prompt_ids: Option<String>,
}

pub(super) async fn get_messages(
    State((load_session, load_user_marker, loaders)): State<MessagesRouteState>,
    AxumPath(session_id): AxumPath<String>,
    Query(query): Query<MessagesQuery>,
) -> Response {
    let around = query.around;
    let around_conflicts_with_range = around.is_some()
        && (query.limit.is_some()
            || query.before.is_some()
            || query.from.is_some()
            || query.stable_start.is_some()
            || query.stable_end.is_some()
            || query.stable_digest.is_some()
            || query.epoch.is_some()
            || query.older_cursor.is_some());
    let range = MessageRange {
        limit: query.limit,
        before: query.before,
        from: query.from,
        stable_start: query.stable_start,
        stable_end: query.stable_end,
        stable_digest: query.stable_digest,
        epoch: query.epoch,
        older_cursor: query.older_cursor,
    };
    if !range.is_valid()
        || around_conflicts_with_range
        || around.as_deref().is_some_and(str::is_empty)
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let mut pending_prompt_ids = Vec::new();
    let mut seen_prompt_ids = HashSet::new();
    for message_id in query
        .pending_prompt_ids
        .as_deref()
        .into_iter()
        .flat_map(|ids| ids.split(','))
        .filter(|id| !id.is_empty())
    {
        let message_id = message_id.to_owned();
        if seen_prompt_ids.insert(message_id.clone()) {
            pending_prompt_ids.push(message_id);
        }
    }
    let tail_window_limit = range.initial_tail_window_limit();
    let requested_epoch = range.requested_epoch().map(str::to_owned);
    let older_page_limit = range.older_page_limit();
    let require_full_history = range.requires_full_history() || around.is_some();

    match tokio::task::spawn_blocking(move || -> Result<Option<LoadedConversationData>> {
        let Some(session) = load_session(&session_id)? else {
            return Ok(None);
        };
        let vibe_mode = match (&loaders.vibe_config, &loaders.repo_identity) {
            (Some(config_loader), Some(repo_identity)) => {
                let config = config_loader();
                let repo = repo_identity(&session.cwd);
                let identity = repo
                    .as_ref()
                    .map(|(owner, repo)| (owner.as_str(), repo.as_str()));
                let initial_state =
                    crate::commands::agent::vibe::state_for(&session, identity, &config, &[]);
                if session.vibe_enabled
                    || !session.launched_with_vibe
                    || matches!(
                        initial_state,
                        crate::commands::agent::vibe::VibeState::RepoDisabled
                    )
                {
                    Some(initial_state)
                } else {
                    crate::commands::agent::vibe::state_for_with_ancestor_loader(
                        &session,
                        identity,
                        &config,
                        |ancestor_id| load_session(ancestor_id),
                    )
                    .ok()
                }
            }
            _ => None,
        };
        let conversation = match tail_window_limit {
            Some(limit) => load_conversation_with_initial_tail_window(
                &session_id,
                |id| load_session(id),
                |id| load_user_marker(id),
                &loaders,
                limit,
            ),
            None if requested_epoch.is_none() && !require_full_history => {
                load_conversation_with_queued_prompts(
                    &session_id,
                    |id| load_session(id),
                    |id| load_user_marker(id),
                    &loaders,
                )
            }
            None => load_conversation_with_queued_prompts_for_range(
                &session_id,
                |id| load_session(id),
                |id| load_user_marker(id),
                &loaders,
                requested_epoch.as_deref(),
                older_page_limit,
                require_full_history,
            ),
        }?;
        let Some(mut conversation) = conversation else {
            return Ok(None);
        };
        let pending_descendant_cards = pending_descendant_cards(&session_id, &loaders);
        if pending_prompt_ids.is_empty() {
            conversation.confirmed_queued_prompt_ids.clear();
        } else {
            let parser_confirmed_ids = conversation
                .confirmed_queued_prompt_ids
                .iter()
                .map(String::as_str)
                .collect::<HashSet<_>>();
            let queued_prompts = (loaders.queued_prompts)(&session_id)?;
            conversation.confirmed_queued_prompt_ids = pending_prompt_ids
                .into_iter()
                .filter(|message_id| {
                    parser_confirmed_ids.contains(message_id.as_str())
                        || queued_prompts.iter().any(|prompt| {
                            prompt.resolved
                                && prompt.message_id.as_deref() == Some(message_id.as_str())
                        })
                })
                .collect();
        }
        Ok(Some((conversation, vibe_mode, pending_descendant_cards)))
    })
    .await
    {
        Ok(Ok(Some((mut conversation, vibe_mode, pending_descendant_cards)))) => {
            if let Some(message_id) = around.as_deref() {
                if !super::around::apply(&mut conversation, message_id) {
                    return super::around::not_found_response();
                }
            } else {
                conversation.apply_range(range);
            }
            conversation.has_unanswered_proposal |= pending_descendant_cards
                .iter()
                .any(|card| matches!(&card.item, ChatItem::Proposal { .. }));
            match serde_json::to_vec(&ConversationApiResponse {
                conversation: &conversation,
                vibe_mode,
                pending_descendant_cards,
            }) {
                Ok(body) => (
                    StatusCode::OK,
                    [(CONTENT_TYPE, "application/json")],
                    Body::from(body),
                )
                    .into_response(),
                Err(error) => {
                    tracing::warn!(%error, "failed to serialize agent session messages");
                    StatusCode::INTERNAL_SERVER_ERROR.into_response()
                }
            }
        }
        Ok(Ok(None)) => StatusCode::NOT_FOUND.into_response(),
        Ok(Err(error)) => {
            tracing::warn!(%error, "failed to read agent session messages");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
        Err(error) => {
            tracing::error!(%error, "agent session message worker failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct PendingDescendantCard {
    session_id: String,
    session_title: String,
    item: ChatItem,
}

fn pending_descendant_cards(
    session_id: &str,
    loaders: &super::RouteLoaders,
) -> Vec<PendingDescendantCard> {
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
            && session.status != SessionStatus::Ended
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

    let mut cards = Vec::new();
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
            if proposal.resolved_at.is_some() {
                continue;
            }
            match proposal_chat_item(&proposal) {
                Ok(proposal_card) => cards.push(PendingDescendantCard {
                    session_id: session.session_id.clone(),
                    session_title: session_title.clone(),
                    item: proposal_card.item,
                }),
                Err(error) => tracing::warn!(
                    %error,
                    session_id = %session.session_id,
                    seq = proposal.seq,
                    "failed to parse descendant proposal card"
                ),
            }
        }
        for todo in session_cards.todos {
            if todo.completed_at.is_some() {
                continue;
            }
            cards.push(PendingDescendantCard {
                session_id: session.session_id.clone(),
                session_title: session_title.clone(),
                item: ChatItem::Todo {
                    seq: todo.seq,
                    title: todo.title,
                    detail: todo.detail,
                    folded: todo.folded,
                    added_folded: todo.added_folded,
                    completed: false,
                    resolution: None,
                    session_ended_at: None,
                    comment: todo.comment,
                },
            });
        }
    }
    cards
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConversationApiResponse<'a> {
    #[serde(flatten)]
    conversation: &'a super::ConversationResponse,
    #[serde(skip_serializing_if = "Option::is_none")]
    vibe_mode: Option<crate::commands::agent::vibe::VibeState>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pending_descendant_cards: Vec<PendingDescendantCard>,
}
