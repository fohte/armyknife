//! Questions about what a conversation shows, asked without marking anything resolved.

use anyhow::Result;

use super::super::routes::RouteLoaders;
use super::super::{ChatItem, ConversationResponse, command_source};
use super::{
    ConversationLoadOptions, TranscriptRangeContext,
    load_conversation_with_tail_window_and_marker_updates,
};
use crate::commands::agent::types::Session;

/// Whether the conversation shows the message as waiting for the agent to read it.
pub(in crate::commands::agent::watch_web) fn conversation_shows_queued_prompt(
    session_id: &str,
    load_session: impl FnMut(&str) -> Result<Option<Session>>,
    load_user_marker: impl FnOnce(&str) -> Result<Option<String>>,
    loaders: &RouteLoaders,
    message_id: &str,
) -> Result<bool> {
    let conversation =
        load_conversation_without_marking(session_id, load_session, load_user_marker, loaders)?;
    Ok(conversation.is_some_and(|conversation| {
        conversation.messages.iter().any(|item| {
            matches!(
                item,
                ChatItem::QueuedUser {
                    queued_prompt_id: Some(id),
                    undelivered: false,
                    ..
                } if id == message_id
            )
        })
    }))
}

pub(in crate::commands::agent::watch_web) fn conversation_contains_markdown_source(
    session_id: &str,
    load_session: impl FnMut(&str) -> Result<Option<Session>>,
    load_user_marker: impl FnOnce(&str) -> Result<Option<String>>,
    loaders: &RouteLoaders,
    expected_message: &str,
) -> Result<bool> {
    let Some(conversation) =
        load_conversation_without_marking(session_id, load_session, load_user_marker, loaders)?
    else {
        return Ok(false);
    };

    Ok(command_source::contains_markdown_source(
        &conversation.messages,
        expected_message,
    ))
}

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
