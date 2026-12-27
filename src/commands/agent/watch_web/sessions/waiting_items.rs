//! `waitingItems` of the session list: one entry per thing a session waits for the user on.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::super::messages::{RouteLoaders, permission_question_preview};
use super::super::review_document::OpenReviewDocument;
use super::category::{SessionCategory, SessionKind};
use crate::commands::agent::proposal::ProposalBody;
use crate::commands::agent::store::{
    IncompleteAgentTodo, PermissionRequestData, UnansweredProposalRow,
};
use crate::commands::agent::types::{DisplayStatus, MAIN_THREAD_AGENT_KEY, Session};
use crate::commands::agent::user_turn::UserTurnKind;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WaitingItem {
    kind: SessionKind,
    /// When the wait started; the session's last conversation activity where that is not recorded.
    pub(super) since: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    requested_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seq: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    document: Option<OpenReviewDocument>,
}

impl WaitingItem {
    fn new(kind: SessionKind, since: DateTime<Utc>) -> Self {
        Self {
            kind,
            since,
            requested_at: None,
            title: None,
            seq: None,
            request_id: None,
            tool: None,
            document: None,
        }
    }

    fn proposal(seq: i64, title: String, since: DateTime<Utc>) -> Self {
        Self {
            seq: Some(seq),
            title: Some(title),
            ..Self::new(SessionKind::Proposal, since)
        }
    }

    fn todo(seq: i64, title: String, since: DateTime<Utc>) -> Self {
        Self {
            seq: Some(seq),
            title: Some(title),
            ..Self::new(SessionKind::Todo, since)
        }
    }
}

/// Items of the unanswered proposals (session ID, seq, body, creation time) and the open to-dos,
/// by session ID.
pub(super) fn stored_waiting_items(
    proposals: &[UnansweredProposalRow],
    todos: &[IncompleteAgentTodo],
) -> serde_json::Result<HashMap<String, Vec<WaitingItem>>> {
    let mut items = HashMap::<String, Vec<WaitingItem>>::new();
    for (session_id, seq, body, created_at) in proposals {
        let proposal: ProposalBody = serde_json::from_str(body)?;
        items
            .entry(session_id.clone())
            .or_default()
            .push(WaitingItem::proposal(*seq, proposal.title, *created_at));
    }
    push_todos(&mut items, todos.iter().filter(|todo| !todo.folded));
    Ok(items)
}

/// Items of the folded to-dos, by session ID.
pub(super) fn folded_todo_waiting_items(
    todos: &[IncompleteAgentTodo],
) -> HashMap<String, Vec<WaitingItem>> {
    let mut items = HashMap::new();
    push_todos(&mut items, todos.iter().filter(|todo| todo.folded));
    items
}

fn push_todos<'a>(
    items: &mut HashMap<String, Vec<WaitingItem>>,
    todos: impl Iterator<Item = &'a IncompleteAgentTodo>,
) {
    for todo in todos {
        items
            .entry(todo.session_id.clone())
            .or_default()
            .push(WaitingItem::todo(
                todo.seq,
                todo.title.clone(),
                todo.created_at,
            ));
    }
}

/// Inputs of the pending permission requests, by request ID. One that cannot be read is left out.
pub(super) fn load_permission_requests(
    sessions: &[Session],
    loaders: &RouteLoaders,
) -> HashMap<String, PermissionRequestData> {
    let mut requests = HashMap::new();
    for session in sessions {
        for agent_key in &session.pending_permission_agent_ids {
            let Some(request_id) = session.pending_permission_request_ids.get(agent_key) else {
                continue;
            };
            match loaders.permission_request(&session.session_id, request_id) {
                Ok(Some(data)) => {
                    requests.insert(request_id.clone(), data);
                }
                Ok(None) => {}
                Err(error) => tracing::warn!(
                    session = %session.session_id,
                    %error,
                    "failed to load session permission request",
                ),
            }
        }
    }
    requests
}

pub(super) struct WaitingContext<'a> {
    pub(super) session: &'a Session,
    pub(super) display_status: DisplayStatus,
    pub(super) turn: Option<UserTurnKind>,
    pub(super) category_when_not_later: SessionCategory,
    pub(super) last_activity_at: DateTime<Utc>,
    /// Unanswered proposals and open to-dos.
    pub(super) stored: &'a [WaitingItem],
    pub(super) documents: &'a [OpenReviewDocument],
    pub(super) permission_requests: &'a HashMap<String, PermissionRequestData>,
    pub(super) question_preview: Option<&'a String>,
}

/// Oldest first.
pub(super) fn waiting_items(context: WaitingContext<'_>) -> Vec<WaitingItem> {
    let session = context.session;
    let since = context.last_activity_at;
    let mut items = context.stored.to_vec();
    items.extend(context.documents.iter().map(|document| WaitingItem {
        document: Some(document.clone()),
        ..WaitingItem::new(SessionKind::Review, document.since.unwrap_or(since))
    }));
    if context.display_status == DisplayStatus::WaitingInput && session.is_waiting_for_crit_review()
    {
        items.push(WaitingItem::new(SessionKind::Review, since));
    }
    if context.turn == Some(UserTurnKind::Failed) {
        items.push(WaitingItem {
            title: session.last_message.as_deref().and_then(first_line),
            ..WaitingItem::new(SessionKind::Error, since)
        });
    } else {
        push_prompts(&mut items, &context);
    }
    if items.is_empty() && context.category_when_not_later == SessionCategory::NeedsAction {
        items.push(WaitingItem::new(SessionKind::Stopped, since));
    }
    // Stable, so items that started together keep the order they were added in.
    items.sort_by_key(|item| item.since);
    items
}

/// What the session still waits for although `waiting_items` leaves it out, so that an item already
/// open on screen is not taken as settled.
pub(super) fn unlisted_waiting_items(
    session: &Session,
    display_status: DisplayStatus,
    last_activity_at: DateTime<Utc>,
    folded_todos: &[WaitingItem],
) -> Vec<WaitingItem> {
    let mut items = folded_todos.to_vec();
    if display_status != DisplayStatus::WaitingInput && session.is_waiting_for_crit_review() {
        items.push(WaitingItem::new(SessionKind::Review, last_activity_at));
    }
    items
}

/// Adds what the agent asks through a tool: permissions, questions, and plans.
fn push_prompts(items: &mut Vec<WaitingItem>, context: &WaitingContext<'_>) {
    let session = context.session;
    let since = context.last_activity_at;
    let mut asked = false;
    let mut plan_request = None;
    // While a subagent waits, a wait without a request is not inferred from `current_tool_name`: it
    // may be the subagent's, and a main thread request is already classified in the loop.
    let only_main_waits = session
        .pending_permission_agent_ids
        .iter()
        .all(|agent_key| agent_key == MAIN_THREAD_AGENT_KEY);
    let is_current_tool = |name| only_main_waits && session.is_current_tool_named(name);
    for agent_key in &session.pending_permission_agent_ids {
        let request_id = session.pending_permission_request_ids.get(agent_key);
        let data = request_id.and_then(|id| context.permission_requests.get(id));
        let is_main = agent_key == MAIN_THREAD_AGENT_KEY;
        // Subagent hooks leave `current_tool_name` alone while a main thread request is pending.
        let tool = data
            .and_then(|data| data.tool_name.as_deref())
            .or_else(|| session.current_tool_name.as_deref().filter(|_| is_main));
        match tool {
            Some("AskUserQuestion") => {
                asked = true;
                let title = request_id
                    .zip(data)
                    .and_then(|(id, data)| permission_question_preview(id, data))
                    .or_else(|| context.question_preview.filter(|_| is_main).cloned());
                items.push(WaitingItem {
                    request_id: request_id.cloned(),
                    title,
                    requested_at: data.and_then(|data| data.requested_at),
                    ..WaitingItem::new(SessionKind::Question, since)
                });
            }
            Some("ExitPlanMode") => {
                plan_request.get_or_insert((request_id, data));
            }
            tool => items.push(WaitingItem {
                request_id: request_id.cloned(),
                tool: tool.map(str::to_owned),
                requested_at: data.and_then(|data| data.requested_at),
                ..WaitingItem::new(SessionKind::Approve, since)
            }),
        }
    }
    // A question or a plan can wait without a permission request.
    if !asked && is_current_tool("AskUserQuestion") {
        items.push(WaitingItem {
            title: context.question_preview.cloned(),
            ..WaitingItem::new(SessionKind::Question, since)
        });
    }
    if plan_request.is_some() || is_current_tool("ExitPlanMode") {
        let (request_id, data) = plan_request.unwrap_or_default();
        items.push(WaitingItem {
            request_id: request_id.cloned(),
            title: data
                .and_then(|data| data.tool_input.get("plan")?.as_str())
                .and_then(first_heading),
            requested_at: data.and_then(|data| data.requested_at),
            ..WaitingItem::new(SessionKind::Plan, since)
        });
    }
}

pub(super) fn first_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

fn first_heading(markdown: &str) -> Option<String> {
    let mut in_code_block = false;
    markdown.lines().find_map(|line| {
        let line = line.trim();
        if line.starts_with("```") {
            in_code_block = !in_code_block;
        }
        if in_code_block {
            return None;
        }
        let heading = line.strip_prefix('#')?.trim_start_matches('#');
        let heading = heading.strip_prefix(' ')?.trim();
        (!heading.is_empty()).then(|| heading.to_owned())
    })
}

#[cfg(test)]
mod tests;
