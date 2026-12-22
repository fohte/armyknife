use std::collections::{BTreeMap, HashSet};

use anyhow::Result;
use axum::body::Body;
use axum::extract::Path as AxumPath;
use axum::extract::Query;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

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
        let session_title = super::super::sessions::cached_session_display_name(&session);
        let pending_cards = pending_cards(&session_id, &session_title, &loaders);
        for result in (loaders.until_done_results)(&session_id)? {
            insert_until_done_result_event(&mut conversation.messages, &result);
        }
        conversation.update_metadata();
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
        Ok(Some((conversation, vibe_mode, pending_cards)))
    })
    .await
    {
        Ok(Ok(Some((mut conversation, vibe_mode, pending_cards)))) => {
            if let Some(message_id) = around.as_deref() {
                if !super::around::apply(&mut conversation, message_id) {
                    return super::around::not_found_response();
                }
            } else {
                conversation.apply_range(range);
            }
            match serde_json::to_vec(&ConversationApiResponse {
                conversation: &conversation,
                vibe_mode,
                pending_descendant_cards: pending_cards,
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
pub(super) struct PendingDescendantCard {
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
    #[serde(skip_serializing_if = "Option::is_none")]
    created_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl PendingCardItem {
    fn new(item: ChatItem, created_at: Option<chrono::DateTime<chrono::Utc>>) -> Self {
        Self { item, created_at }
    }
}

impl PendingDescendantCard {
    pub(super) fn new(session_id: String, session_title: String, item: ChatItem) -> Self {
        Self {
            session_id,
            session_title,
            own: false,
            item: PendingCardItem::new(item, None),
            image_sources: BTreeMap::new(),
        }
    }

    fn own(
        session_id: String,
        session_title: String,
        item: ChatItem,
        created_at: chrono::DateTime<chrono::Utc>,
    ) -> Self {
        Self {
            session_id,
            session_title,
            own: true,
            item: PendingCardItem::new(item, Some(created_at)),
            image_sources: BTreeMap::new(),
        }
    }

    fn descendant(
        session_id: String,
        session_title: String,
        item: ChatItem,
        created_at: chrono::DateTime<chrono::Utc>,
    ) -> Self {
        Self {
            session_id,
            session_title,
            own: false,
            item: PendingCardItem::new(item, Some(created_at)),
            image_sources: BTreeMap::new(),
        }
    }
}

fn pending_cards(
    session_id: &str,
    session_title: &str,
    loaders: &super::RouteLoaders,
) -> Vec<PendingDescendantCard> {
    let mut cards = own_pending_cards(session_id, session_title, loaders);
    cards.extend(pending_descendant_cards(session_id, loaders));
    super::answer_images::attach_descendant_cards(&mut cards);
    cards
}

fn own_pending_cards(
    session_id: &str,
    session_title: &str,
    loaders: &super::RouteLoaders,
) -> Vec<PendingDescendantCard> {
    use super::items::is_pending_card;

    let mut cards = Vec::new();
    match (loaders.proposals)(session_id) {
        Ok(proposals) => {
            for proposal in proposals {
                match super::proposals::proposal_chat_item(&proposal) {
                    Ok(proposal_item) if is_pending_card(&proposal_item.item) => {
                        cards.push(PendingDescendantCard::own(
                            session_id.to_owned(),
                            session_title.to_owned(),
                            proposal_item.item,
                            proposal_item.created_at,
                        ));
                    }
                    Ok(_) => {}
                    Err(error) => tracing::warn!(
                        %error,
                        session_id,
                        seq = proposal.seq,
                        "failed to parse pending proposal card"
                    ),
                }
            }
        }
        Err(error) => tracing::warn!(%error, session_id, "failed to load pending proposals"),
    }
    match (loaders.todos)(session_id) {
        Ok(todos) => cards.extend(todos.into_iter().filter_map(|todo| {
            let item = ChatItem::Todo {
                seq: todo.seq,
                title: todo.title,
                detail: todo.detail,
                folded: todo.folded,
                added_folded: todo.added_folded,
                completed: todo.completed_at.is_some(),
                resolution: todo.resolution,
                session_ended_at: super::super::session_ended_at(
                    todo.withdrawal_reason,
                    todo.completed_at.as_ref(),
                ),
                comment: todo.comment,
            };
            is_pending_card(&item).then(|| {
                PendingDescendantCard::own(
                    session_id.to_owned(),
                    session_title.to_owned(),
                    item,
                    todo.created_at,
                )
            })
        })),
        Err(error) => tracing::warn!(%error, session_id, "failed to load pending to-dos"),
    }
    cards
}

fn pending_descendant_cards(
    session_id: &str,
    loaders: &super::RouteLoaders,
) -> Vec<PendingDescendantCard> {
    use super::items::is_pending_card;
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
            match proposal_chat_item(&proposal) {
                Ok(proposal_card) if is_pending_card(&proposal_card.item) => {
                    cards.push(PendingDescendantCard::descendant(
                        session.session_id.clone(),
                        session_title.clone(),
                        proposal_card.item,
                        proposal.created_at,
                    ))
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
            let item = ChatItem::Todo {
                seq: todo.seq,
                title: todo.title,
                detail: todo.detail,
                folded: todo.folded,
                added_folded: todo.added_folded,
                completed: todo.completed_at.is_some(),
                resolution: todo.resolution,
                session_ended_at: super::session_ended_at(
                    todo.withdrawal_reason,
                    todo.completed_at.as_ref(),
                ),
                comment: todo.comment,
            };
            if is_pending_card(&item) {
                cards.push(PendingDescendantCard::descendant(
                    session.session_id.clone(),
                    session_title.clone(),
                    item,
                    todo.created_at,
                ));
            }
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

fn until_done_result_text(
    result: &crate::commands::agent::store::WatchWebUntilDoneResult,
) -> String {
    let targets = result
        .targets
        .iter()
        .filter(|target| matches!(target.state.as_str(), "resolved" | "failed"))
        .map(|target| {
            let action = match (target.kind.as_str(), target.state.as_str()) {
                ("github_pull_request", "resolved") => "was merged",
                ("github_pull_request", "failed") => "was closed without merging",
                ("github_issue", "resolved") => "was closed",
                ("github_issue", "failed") => "could not be completed",
                ("tq_task", "resolved") => "was completed",
                ("tq_task", "failed") => "was not completed",
                (_, "failed") => "failed",
                _ => "changed",
            };
            format!("{} {action}", target.title)
        })
        .collect::<Vec<_>>()
        .join(", ");
    let outcome = match result.outcome {
        crate::commands::agent::store::WatchWebUntilDoneOutcome::Resumed => "resumed",
        crate::commands::agent::store::WatchWebUntilDoneOutcome::Failed => "needs action",
    };
    format!("{targets} · {outcome}")
}

fn until_done_result_event(
    result: &crate::commands::agent::store::WatchWebUntilDoneResult,
) -> super::ChatItem {
    super::ChatItem::UntilDoneResultEvent {
        kind: super::EventKind::Armyknife,
        text: until_done_result_text(result),
        failed: result.outcome == crate::commands::agent::store::WatchWebUntilDoneOutcome::Failed,
        timestamp: Some(result.occurred_at.to_rfc3339()),
        result: result.clone(),
    }
}

fn insert_until_done_result_event(
    messages: &mut Vec<super::ChatItem>,
    result: &crate::commands::agent::store::WatchWebUntilDoneResult,
) {
    let continuation_event_position = messages.iter().rposition(|item| {
        matches!(
            item,
            super::ChatItem::Event {
                kind: super::EventKind::Armyknife,
                text,
                timestamp: Some(_),
                ..
            } if text.is_empty()
        ) && chat_item_timestamp(item).is_some_and(|timestamp| timestamp <= result.occurred_at)
    });
    let position = continuation_event_position
        .map(|position| position + 1)
        .or_else(|| {
            messages.iter().position(|item| {
                chat_item_timestamp(item).is_some_and(|timestamp| timestamp > result.occurred_at)
            })
        })
        .or_else(|| {
            messages
                .iter()
                .rposition(|item| {
                    chat_item_timestamp(item)
                        .is_some_and(|timestamp| timestamp <= result.occurred_at)
                })
                .map(|position| position + 1)
        })
        .unwrap_or(messages.len());
    messages.insert(position, until_done_result_event(result));
}

fn chat_item_timestamp(item: &super::ChatItem) -> Option<chrono::DateTime<chrono::Utc>> {
    let timestamp = match item {
        super::ChatItem::User { timestamp, .. }
        | super::ChatItem::QueuedUser { timestamp, .. }
        | super::ChatItem::UserWithContent { timestamp, .. }
        | super::ChatItem::Peer { timestamp, .. }
        | super::ChatItem::Event { timestamp, .. }
        | super::ChatItem::UntilDoneResultEvent { timestamp, .. }
        | super::ChatItem::FileAttachment { timestamp, .. } => timestamp.as_deref(),
        _ => None,
    }?;
    chrono::DateTime::parse_from_rfc3339(timestamp)
        .ok()
        .map(|timestamp| timestamp.with_timezone(&chrono::Utc))
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use rstest::rstest;
    use serde_json::json;

    use super::*;
    use crate::commands::agent::store::{
        WatchWebUntilDoneOutcome, WatchWebUntilDoneResult, WatchWebUntilDoneTarget,
    };

    #[test]
    fn pending_cards_include_the_registration_time_in_the_item() {
        let created_at = Utc
            .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
            .single()
            .expect("fixture timestamp should be valid");
        let card = PendingDescendantCard::own(
            "sample-session".to_owned(),
            "Review sample work".to_owned(),
            ChatItem::Todo {
                seq: 1,
                title: "Review a sample result".to_owned(),
                detail: None,
                folded: false,
                added_folded: false,
                completed: false,
                resolution: None,
                session_ended_at: None,
                comment: None,
            },
            created_at,
        );

        assert_eq!(
            serde_json::to_value(card).expect("pending card should serialize"),
            json!({
                "sessionId": "sample-session",
                "sessionTitle": "Review sample work",
                "own": true,
                "item": {
                    "type": "todo",
                    "seq": 1,
                    "title": "Review a sample result",
                    "detail": null,
                    "folded": false,
                    "addedFolded": false,
                    "completed": false,
                    "resolution": null,
                    "comment": null,
                    "createdAt": created_at.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true),
                },
            }),
        );
    }

    #[rstest]
    #[case::resumed(
        WatchWebUntilDoneOutcome::Resumed,
        "resolved",
        "was merged · resumed",
        false
    )]
    #[case::failed(
        WatchWebUntilDoneOutcome::Failed,
        "failed",
        "was closed without merging · needs action",
        true
    )]
    fn until_done_results_become_timed_conversation_dividers(
        #[case] outcome: WatchWebUntilDoneOutcome,
        #[case] target_state: &str,
        #[case] text_suffix: &str,
        #[case] failed: bool,
    ) {
        let occurred_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let result = WatchWebUntilDoneResult {
            outcome,
            task_id: "task-fixture".to_owned(),
            targets: vec![WatchWebUntilDoneTarget {
                id: "https://github.com/sample-org/demo-repo/pull/18".to_owned(),
                kind: "github_pull_request".to_owned(),
                reference: "https://github.com/sample-org/demo-repo/pull/18".to_owned(),
                title: "Sample change".to_owned(),
                url: Some("https://github.com/sample-org/demo-repo/pull/18".to_owned()),
                state: target_state.to_owned(),
            }],
            occurred_at,
            reason: failed.then(|| "Sample change was closed without merging".to_owned()),
        };
        let expected_text = format!("Sample change {text_suffix}");
        let mut expected_result = json!({
            "outcome": match outcome {
                WatchWebUntilDoneOutcome::Resumed => "resumed",
                WatchWebUntilDoneOutcome::Failed => "failed",
            },
            "taskId": "task-fixture",
            "targets": [{
                "id": "https://github.com/sample-org/demo-repo/pull/18",
                "kind": "github_pull_request",
                "reference": "https://github.com/sample-org/demo-repo/pull/18",
                "title": "Sample change",
                "url": "https://github.com/sample-org/demo-repo/pull/18",
                "state": target_state,
            }],
            "occurredAt": occurred_at,
        });
        if let Some(reason) = result.reason.as_ref() {
            expected_result["reason"] = json!(reason);
        }

        assert_eq!(
            serde_json::to_value(until_done_result_event(&result))
                .expect("divider should serialize"),
            json!({
                "type": "event",
                "kind": "armyknife",
                "text": expected_text,
                "failed": failed,
                "timestamp": occurred_at.to_rfc3339(),
                "untilDoneResult": expected_result,
            }),
        );
    }

    #[test]
    fn until_done_dividers_follow_the_continue_prompt_before_untimed_agent_replies() {
        let occurred_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let result = WatchWebUntilDoneResult {
            outcome: WatchWebUntilDoneOutcome::Resumed,
            task_id: "task-fixture".to_owned(),
            targets: vec![WatchWebUntilDoneTarget {
                id: "https://github.com/sample-org/demo-repo/pull/18".to_owned(),
                kind: "github_pull_request".to_owned(),
                reference: "https://github.com/sample-org/demo-repo/pull/18".to_owned(),
                title: "Sample change".to_owned(),
                url: Some("https://github.com/sample-org/demo-repo/pull/18".to_owned()),
                state: "resolved".to_owned(),
            }],
            occurred_at,
            reason: None,
        };
        let mut messages = vec![
            super::super::ChatItem::Event {
                kind: super::super::EventKind::Armyknife,
                text: String::new(),
                failed: false,
                timestamp: Some("2023-11-14T22:13:19Z".to_owned()),
            },
            super::super::ChatItem::Assistant {
                id: None,
                text: "Continue the sample task.".to_owned(),
                timestamp: None,
            },
        ];

        insert_until_done_result_event(&mut messages, &result);

        assert_eq!(
            messages,
            vec![
                super::super::ChatItem::Event {
                    kind: super::super::EventKind::Armyknife,
                    text: String::new(),
                    failed: false,
                    timestamp: Some("2023-11-14T22:13:19Z".to_owned()),
                },
                super::super::ChatItem::UntilDoneResultEvent {
                    kind: super::super::EventKind::Armyknife,
                    text: "Sample change was merged · resumed".to_owned(),
                    failed: false,
                    timestamp: Some(occurred_at.to_rfc3339()),
                    result,
                },
                super::super::ChatItem::Assistant {
                    id: None,
                    text: "Continue the sample task.".to_owned(),
                    timestamp: None,
                },
            ],
        );
    }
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

fn bool_is_false(value: &bool) -> bool {
    !value
}
