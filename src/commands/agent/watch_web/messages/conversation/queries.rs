//! Questions about what a conversation shows, asked without marking anything resolved.

use anyhow::Result;

use super::super::routes::RouteLoaders;
use super::super::{ChatItem, ConversationResponse, command_source};
use super::{
    ConversationLoadOptions, TranscriptRangeContext,
    load_conversation_with_tail_window_and_marker_updates,
};
use crate::commands::agent::types::Session;

pub(in crate::commands::agent::watch_web) fn conversation_contains_markdown_source(
    session_id: &str,
    load_session: impl FnMut(&str) -> Result<Option<Session>>,
    load_user_marker: impl FnOnce(&str) -> Result<Option<String>>,
    loaders: &RouteLoaders,
    expected_message: &str,
) -> Result<bool> {
    let conversation =
        load_conversation_without_marking(session_id, load_session, load_user_marker, loaders)?;
    Ok(conversation.is_some_and(|conversation| {
        command_source::contains_markdown_source(&conversation.messages, expected_message)
    }))
}

/// The messages the conversation still lists as waiting to be read, apart from the held ones:
/// each ID, and whether it is shown as not delivered.
pub(in crate::commands::agent::watch_web) fn handed_over_queued_messages(
    session_id: &str,
    load_session: impl FnMut(&str) -> Result<Option<Session>>,
    load_user_marker: impl FnOnce(&str) -> Result<Option<String>>,
    loaders: &RouteLoaders,
) -> Result<Vec<(String, bool)>> {
    let conversation =
        load_conversation_without_marking(session_id, load_session, load_user_marker, loaders)?;
    Ok(conversation
        .into_iter()
        .flat_map(|conversation| conversation.messages)
        .filter_map(|message| match message {
            ChatItem::QueuedUser {
                queued_prompt_id: Some(id),
                undelivered,
                when_idle: false,
                ..
            } => Some((id, undelivered)),
            _ => None,
        })
        .collect())
}

/// The conversation as the screen shows it, read without recording what it resolves.
fn load_conversation_without_marking(
    session_id: &str,
    load_session: impl FnMut(&str) -> Result<Option<Session>>,
    load_user_marker: impl FnOnce(&str) -> Result<Option<String>>,
    loaders: &RouteLoaders,
) -> Result<Option<ConversationResponse>> {
    load_conversation_with_tail_window_and_marker_updates(
        session_id,
        load_session,
        load_user_marker,
        loaders,
        ConversationLoadOptions {
            tail_window_limit: None,
            mark_resolved_queued_prompts: false,
            range: TranscriptRangeContext::default(),
        },
    )
}
