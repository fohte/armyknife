use std::path::Path;

use anyhow::Result;
use chrono::{DateTime, Utc};

use super::database::{
    self, WatchWebActionEventData, WatchWebActionEventKind, WatchWebQueuedAttachment,
    WatchWebQueuedPrompt, WatchWebTodoEventData,
};

pub(crate) fn ensure_watch_web_user_marker_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<String> {
    if let Some(marker) = super::watch_web_user_marker_from(sessions_dir, session_id)? {
        return Ok(marker);
    }
    database::lock_session_for_update(sessions_dir, session_id)?.ensure_watch_web_user_marker()
}

pub(crate) fn insert_watch_web_queued_prompt_from(
    sessions_dir: &Path,
    session_id: &str,
    message_id: &str,
    content: &str,
    attachments: &[WatchWebQueuedAttachment],
    action_event_kind: Option<WatchWebActionEventKind>,
    sent_at: DateTime<Utc>,
) -> Result<i64> {
    database::insert_watch_web_queued_prompt(
        sessions_dir,
        session_id,
        message_id,
        content,
        attachments,
        action_event_kind,
        sent_at,
    )
}

pub(crate) fn insert_watch_web_later_until_done_event_from(
    sessions_dir: &Path,
    session_id: &str,
    message_id: &str,
    content: &str,
    action_event_data: &WatchWebActionEventData,
) -> Result<i64> {
    database::insert_watch_web_later_until_done_event(
        sessions_dir,
        session_id,
        message_id,
        content,
        action_event_data,
    )
}

pub(crate) fn insert_watch_web_todo_event_from(
    sessions_dir: &Path,
    session_id: &str,
    message_id: &str,
    content: &str,
    attachments: &[WatchWebQueuedAttachment],
    event: (WatchWebActionEventKind, &WatchWebTodoEventData),
    sent_at: DateTime<Utc>,
) -> Result<i64> {
    database::insert_watch_web_todo_event(
        sessions_dir,
        session_id,
        message_id,
        content,
        attachments,
        event,
        sent_at,
    )
}

pub(crate) fn record_watch_web_later_until_done_event_delivery_from(
    sessions_dir: &Path,
    session_id: &str,
    message_id: &str,
    action_event_data: &WatchWebActionEventData,
) -> Result<()> {
    database::record_watch_web_later_until_done_event_delivery(
        sessions_dir,
        session_id,
        message_id,
        action_event_data,
    )
}

pub(crate) fn watch_web_later_until_done_events_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Vec<WatchWebActionEventData>> {
    database::watch_web_later_until_done_events(sessions_dir, session_id)
}

pub(crate) fn watch_web_launch_session_id(launch_id: &str) -> String {
    format!("watch-web-launch:{launch_id}")
}

pub(crate) fn claim_watch_web_launch_prompt_from(
    sessions_dir: &Path,
    launch_id: &str,
    session_id: &str,
) -> Result<()> {
    let launch_session_id = watch_web_launch_session_id(launch_id);
    database::move_watch_web_queued_prompts_to_session(sessions_dir, &launch_session_id, session_id)
}

pub(crate) fn watch_web_queued_prompt_message_id_exists_from(
    sessions_dir: &Path,
    session_id: &str,
    message_id: &str,
) -> Result<bool> {
    database::watch_web_queued_prompt_message_id_exists(sessions_dir, session_id, message_id)
}

pub(crate) fn delete_watch_web_queued_prompts_from(
    sessions_dir: &Path,
    session_id: &str,
    ids: &[i64],
) -> Result<()> {
    database::delete_watch_web_queued_prompts(sessions_dir, session_id, ids)
}

pub(crate) fn mark_watch_web_queued_prompts_resolved_from(
    sessions_dir: &Path,
    session_id: &str,
    ids: &[i64],
) -> Result<()> {
    database::mark_watch_web_queued_prompts_resolved(sessions_dir, session_id, ids)
}

pub(crate) fn set_watch_web_queued_prompt_receiver_pid_from(
    sessions_dir: &Path,
    session_id: &str,
    id: i64,
    receiver_pid: u32,
) -> Result<()> {
    database::set_watch_web_queued_prompt_receiver_pid(sessions_dir, session_id, id, receiver_pid)
}

pub(crate) fn watch_web_queued_prompt_resend_message_id_from(
    sessions_dir: &Path,
    session_id: &str,
    id: i64,
) -> Result<Option<String>> {
    database::watch_web_queued_prompt_resend_message_id(sessions_dir, session_id, id)
}

pub(crate) fn set_watch_web_queued_prompt_resend_message_id_from(
    sessions_dir: &Path,
    session_id: &str,
    id: i64,
    message_id: &str,
) -> Result<()> {
    database::set_watch_web_queued_prompt_resend_message_id(
        sessions_dir,
        session_id,
        id,
        message_id,
    )
}

pub(crate) fn watch_web_queued_prompts_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Vec<WatchWebQueuedPrompt>> {
    database::watch_web_queued_prompts(sessions_dir, session_id)
}

pub(crate) fn mark_watch_web_queued_prompts_resolved(session_id: &str, ids: &[i64]) -> Result<()> {
    mark_watch_web_queued_prompts_resolved_from(&super::sessions_dir()?, session_id, ids)
}
