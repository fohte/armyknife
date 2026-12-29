#[cfg(test)]
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use chrono::{DateTime, Utc};

use super::error::CcError;
use super::types::{
    Engine, Session, SessionStatus, TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY, TmuxInfo,
};
use crate::infra::tmux;
use crate::shared::cache;
use crate::shared::file_lock::LockedFile;

mod archive;
mod cleanup;
mod database;
mod pane_liveness;
mod peer_out_messages;
mod queued_prompts;
#[cfg(test)]
mod test_support;
mod todos;
mod usage;

pub(crate) use archive::{ArchiveLogContext, archive_codex_thread_before_delete_with};
pub(crate) use database::AgentFile;
pub(crate) use database::IncompleteAgentTodo;
pub(crate) use database::ProposalResolution;
pub(crate) use database::UnansweredProposalRow;
pub(crate) use database::WatchWebReadStore;
pub(crate) use database::WithdrawalReason;
pub(crate) use database::check_unreported_stop;
pub(crate) use database::open_connection;
pub(crate) use database::pending_watch_web_restart_when_idle_session_ids as pending_watch_web_restart_when_idle_session_ids_from;
pub(crate) use database::set_watch_web_compacting;
pub(crate) use database::set_watch_web_restart_when_idle;
pub(crate) use database::validate_session_id;
pub(crate) use database::watch_web_restart_when_idle as watch_web_restart_when_idle_from;
pub(crate) use database::{
    AgentProposal, PermissionDeniedOperation, PermissionDeniedResolution, PermissionRequestData,
    PermissionRequestDecision, PermissionRequestResolution, PermissionRequestWait,
    PermissionRequestWaiter, RanTool, SessionLock, SessionStoreChanges, SettledPermissionRequest,
    WakeLock, WatchWebActionEventData, WatchWebActionEventKind, WatchWebPeerOutMessage,
    WatchWebPromptEventData, WatchWebQueuedAttachment, WatchWebQueuedPrompt, WatchWebSessionState,
    WatchWebTargetCondition, WatchWebTodoEventData, WatchWebWaitTarget, WatchWebWaitTargetKind,
    permission_request_data, permission_request_data_for_agents, resolve_permission_request,
    resolve_permission_request_with_answers, resolve_permission_requests_with_answers,
    serialize_session,
};
pub(crate) use database::{AgentTodo, TodoResolution};
pub(crate) use database::{
    DeferredStop, DeferredStopOutcome, DeferredStopVerdict, PendingDeferredStop,
    clear_deferred_stop, next_deferred_stop_due, record_deferred_stop, take_mature_deferred_stops,
};
pub(crate) use database::{WatchWebPromptHold, held_prompts};
pub(crate) use database::{
    WatchWebUntilDoneOutcome, WatchWebUntilDoneResult, WatchWebUntilDoneTarget,
    WatchWebUntilDoneWait,
};
pub(crate) use database::{
    cancel_watch_web_restart_when_idle, has_latest_model_update, mark_latest_model_update_resumed,
    request_latest_model_update,
};
pub(crate) use database::{
    event_subscription_ids, forget_event_subscription, record_event_subscription,
};
pub(crate) use peer_out_messages::insert_watch_web_peer_out_message_from;
pub(crate) use peer_out_messages::{
    insert_watch_web_peer_out_message, mark_watch_web_peer_out_message_delivered_from,
};
pub(crate) use queued_prompts::{
    claim_watch_web_launch_prompt_from, delete_watch_web_queued_prompts_from,
    ensure_watch_web_user_marker_from, insert_watch_web_later_until_done_event_from,
    insert_watch_web_queued_prompt_from, insert_watch_web_todo_event_from,
    mark_watch_web_queued_prompts_resolved, mark_watch_web_queued_prompts_resolved_from,
    record_watch_web_later_until_done_event_delivery_from,
    set_watch_web_queued_prompt_receiver_pid_from,
    set_watch_web_queued_prompt_resend_message_id_from, watch_web_later_until_done_events_from,
    watch_web_launch_session_id, watch_web_queued_prompt_message_id_exists_from,
    watch_web_queued_prompt_resend_message_id_from, watch_web_queued_prompts_from,
};
pub(crate) use todos::{resolve_agent_todo_at, resolve_agent_todo_from_at};
pub(crate) use usage::record_usage_from;

pub(crate) fn watch_web_until_done_results_from(
    sessions_dir: &Path,
    session_ids: &[String],
) -> Result<Vec<(String, WatchWebUntilDoneResult)>> {
    database::watch_web_until_done_results(sessions_dir, session_ids)
}

pub(crate) fn lock_watch_web_until_done_delivery_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<LockedFile> {
    database::lock_watch_web_until_done_delivery(sessions_dir, session_id)
}

pub(crate) fn lock_watch_web_until_done_task_from(
    sessions_dir: &Path,
    task_id: &str,
) -> Result<LockedFile> {
    database::lock_watch_web_until_done_task(sessions_dir, task_id)
}

pub(crate) fn mark_watch_web_until_done_delivery_sent_from(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    targets: &[String],
    message_id: &str,
    sent_at: DateTime<Utc>,
) -> Result<bool> {
    database::mark_watch_web_until_done_delivery_sent(
        sessions_dir,
        session_id,
        task_id,
        targets,
        message_id,
        sent_at,
    )
}

pub(crate) fn watch_web_latest_until_done_results_from(
    sessions_dir: &Path,
    session_ids: &[String],
) -> Result<Vec<(String, WatchWebUntilDoneResult)>> {
    database::watch_web_latest_until_done_results(sessions_dir, session_ids)
}

pub(crate) fn claim_watch_web_until_done_delivery_id_from(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    targets: &[String],
) -> Result<Option<String>> {
    database::claim_watch_web_until_done_delivery_id(sessions_dir, session_id, task_id, targets)
}

pub(crate) fn watch_web_until_done_delivery_sent_at_from(
    sessions_dir: &Path,
    session_id: &str,
    message_id: &str,
) -> Result<Option<DateTime<Utc>>> {
    database::watch_web_until_done_delivery_sent_at(sessions_dir, session_id, message_id)
}

pub(crate) fn watch_web_until_done_needs_action_from(
    sessions_dir: &Path,
    session_ids: &[String],
) -> Result<Vec<String>> {
    database::watch_web_until_done_needs_action(sessions_dir, session_ids)
}

pub(crate) fn set_watch_web_until_done_needs_action_from(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    needs_action: bool,
) -> Result<bool> {
    database::set_watch_web_until_done_needs_action(sessions_dir, session_id, task_id, needs_action)
}

pub(crate) fn finish_watch_web_until_done_from(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    expected_targets: Option<&[String]>,
    result: Option<&WatchWebUntilDoneResult>,
    needs_action: bool,
) -> Result<bool> {
    database::finish_watch_web_until_done(
        sessions_dir,
        session_id,
        task_id,
        expected_targets,
        result,
        needs_action,
    )
}

pub(crate) fn clear_watch_web_until_done_wait_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<bool> {
    database::clear_watch_web_until_done_wait(sessions_dir, session_id)
}

pub(crate) fn watch_web_until_done_wait_matches_from(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    targets: &[String],
) -> Result<bool> {
    database::watch_web_until_done_wait_matches(sessions_dir, session_id, task_id, targets)
}

pub(crate) fn is_session_closed_from(sessions_dir: &Path, session_id: &str) -> Result<bool> {
    database::is_session_closed(sessions_dir, session_id)
}

/// Threshold in seconds for sort stability.
/// Sessions updated within this window are sorted by created_at instead,
/// preventing rapid reordering during concurrent agent execution.
pub(crate) const SORT_STABILITY_THRESHOLD_SECS: i64 = 30;

/// Minimum retention period for ended sessions before garbage collection.
/// Ended sessions are kept so that `claude -c` resume can restore
/// label and ancestor chain, then become collectible after this period.
/// Ancestor rows remain while an uncollectable descendant references them.
const ENDED_SESSION_RETENTION_DAYS: i64 = 7;

/// Returns the directory for storing Claude Code session data.
/// Path: ~/.cache/armyknife/cc/sessions/
pub fn sessions_dir() -> Result<PathBuf> {
    cache::base_dir()
        .map(|d| d.join("cc").join("sessions"))
        .ok_or_else(|| CcError::CacheDirNotFound.into())
}

/// Returns the directory for crit lifecycle markers.
pub fn crit_dir() -> Result<PathBuf> {
    cache::base_dir()
        .map(|d| d.join("cc").join("crit"))
        .ok_or_else(|| CcError::CacheDirNotFound.into())
}

pub(crate) fn lock_crit_port_from(sessions_dir: &Path, port: u16) -> Result<LockedFile> {
    database::lock_crit_port(sessions_dir, port)
}

/// Returns the file path for storing the last selected session ID.
/// Path: ~/.cache/armyknife/cc/last_selected_session
pub fn last_selected_session_file() -> Result<PathBuf> {
    cache::base_dir()
        .map(|d| d.join("cc").join("last_selected_session"))
        .ok_or_else(|| CcError::CacheDirNotFound.into())
}

/// Saves the last selected session ID to disk.
/// Uses atomic write (temp file + rename) to prevent corruption.
pub fn save_last_selected_session(session_id: &str) -> Result<()> {
    save_last_selected_session_to(&last_selected_session_file()?, session_id)
}

/// Saves the last selected session ID to a specific path.
/// Allows testing with temporary directories.
pub(crate) fn save_last_selected_session_to(path: &Path, session_id: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // Atomic write via temp file + rename
    let temp_path = path.with_extension("tmp");
    fs::write(&temp_path, session_id)?;
    fs::rename(&temp_path, path)?;
    Ok(())
}

/// Loads the last selected session ID from disk.
/// Returns Ok(None) if the file doesn't exist or is empty.
pub fn load_last_selected_session() -> Result<Option<String>> {
    load_last_selected_session_from(&last_selected_session_file()?)
}

/// Loads the last selected session ID from a specific path.
/// Allows testing with temporary directories.
pub(crate) fn load_last_selected_session_from(path: &Path) -> Result<Option<String>> {
    if !path.exists() {
        return Ok(None);
    }
    let content = fs::read_to_string(path)?;
    let session_id = content.trim().to_string();
    if session_id.is_empty() {
        return Ok(None);
    }
    Ok(Some(session_id))
}

/// Loads a session by ID from the session database.
/// Returns Ok(None) if the record doesn't exist.
///
/// If the stored JSON is corrupted, Ok(None) is returned.
pub fn load_session(session_id: &str) -> Result<Option<Session>> {
    let dir = sessions_dir()?;
    load_session_from(&dir, session_id)
}

/// Loads a session from a database in a specific directory.
/// Allows testing with temporary directories.
pub(crate) fn load_session_from(sessions_dir: &Path, session_id: &str) -> Result<Option<Session>> {
    database::load_session(sessions_dir, session_id)
}

pub(crate) fn load_hook_session_state_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<(Option<Session>, Option<bool>)> {
    database::load_hook_session_state(sessions_dir, session_id)
}

/// Saves a session to the database in a specific directory.
/// Allows testing with temporary directories.
pub(crate) fn save_session_to(sessions_dir: &Path, session: &Session) -> Result<()> {
    database::save_session(sessions_dir, session)
}

pub(crate) fn set_has_parent_agent_process_from(
    sessions_dir: &Path,
    session_id: &str,
    has_parent_agent: Option<bool>,
) -> Result<()> {
    database::set_has_parent_agent_process(sessions_dir, session_id, has_parent_agent)
}

pub(crate) fn mark_pending_initial_prompt(session_id: &str) -> Result<()> {
    mark_pending_initial_prompt_from(&sessions_dir()?, session_id)
}

pub(crate) fn clear_pending_initial_prompt(session_id: &str) -> Result<()> {
    database::clear_pending_initial_prompt(&sessions_dir()?, session_id)
}

pub(crate) fn mark_pending_initial_prompt_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<()> {
    database::mark_pending_initial_prompt(sessions_dir, session_id)
}

pub(crate) fn save_rewind_sessions(
    sessions_dir: &Path,
    previous: &Session,
    forked: &Session,
) -> Result<()> {
    database::save_rewind_sessions(sessions_dir, previous, forked)
}

pub(crate) fn resolve_current_session_id_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<String> {
    database::resolve_current_session_id(sessions_dir, session_id)
}

pub(crate) fn watch_web_user_marker(session_id: &str) -> Result<Option<String>> {
    database::watch_web_user_marker(&sessions_dir()?, session_id)
}

pub(crate) fn claim_auto_title_generation_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<bool> {
    database::claim_auto_title_generation(sessions_dir, session_id)
}

pub(crate) fn has_auto_title_generation_attempt_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<bool> {
    database::has_auto_title_generation_attempt(sessions_dir, session_id)
}

pub(crate) fn release_auto_title_generation_claim_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<()> {
    database::release_auto_title_generation_claim(sessions_dir, session_id)
}

pub(crate) fn watch_web_user_marker_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Option<String>> {
    database::watch_web_user_marker(sessions_dir, session_id)
}

/// Acquires the exclusive session lock ahead of a load-mutate-save round
/// trip (see `SessionLock`).
pub(crate) fn lock_session_for_update(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<SessionLock> {
    database::lock_session_for_update(sessions_dir, session_id)
}

pub(crate) fn lock_session_for_wake(sessions_dir: &Path, session_id: &str) -> Result<WakeLock> {
    database::lock_session_for_wake(sessions_dir, session_id)
}

/// Loads a session under the write transaction, lets `mutate` decide whether
/// and how to change it, and writes the result back iff `mutate` returns
/// `true`. A no-op when the record is missing or corrupted.
///
/// Holds the exclusive lock across the whole load-modify-save round-trip so
/// a concurrent hook write of the full session (e.g. a new `last_message`)
/// cannot interleave with this one and tear the result. Shared by session
/// updates so the atomic-write plumbing exists once.
pub(crate) fn update_session_in(
    sessions_dir: &Path,
    session_id: &str,
    mutate: impl FnOnce(&mut Session) -> bool,
) -> Result<()> {
    database::update_session(sessions_dir, session_id, mutate)
}

/// Rewrites an existing session so file watchers observe derived status changes.
pub(crate) fn touch_session(session_id: &str) -> Result<()> {
    touch_session_in(&sessions_dir()?, session_id)
}

pub(crate) fn touch_session_in(sessions_dir: &Path, session_id: &str) -> Result<()> {
    database::touch_session(sessions_dir, session_id)
}

/// Atomically marks an unread stopped session as read.
/// Used by tmux focus hooks so revisiting a pane does not rewrite the timestamp.
pub(crate) fn mark_session_read_in(
    sessions_dir: &Path,
    session_id: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    update_session_in(sessions_dir, session_id, |session| {
        if session.status != SessionStatus::Stopped || session.read_at.is_some() {
            return false;
        }
        session.read_at = Some(now);
        true
    })
}

/// Marks any non-ended session as read. Overwrites an existing timestamp so a
/// new Inbox item remains unopened when its request time, or `since`, is newer
/// than `read_at`.
pub(crate) fn mark_session_read_from_web_in(
    sessions_dir: &Path,
    session_id: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    update_session_in(sessions_dir, session_id, |session| {
        if session.status == SessionStatus::Ended {
            return false;
        }
        session.read_at = Some(now);
        true
    })
}

/// Overwrites a session's `last_message` field under a freshly acquired
/// transaction, but only if its current stored value still equals
/// `expected_current` (the value read before `SessionLock` was released for
/// the hook handler's possibly slow transcript read -- see that struct's
/// doc comment for why the read cannot happen while the lock is held).
/// Without this compare-and-swap, a slow transcript read from one hook event
/// could overwrite a fresher `last_message` already saved by a later event
/// on the same session.
pub(crate) fn update_session_last_message_if_unchanged_in(
    sessions_dir: &Path,
    session_id: &str,
    expected_current: Option<&str>,
    last_message: Option<String>,
) -> Result<()> {
    update_session_in(sessions_dir, session_id, |session| {
        if session.last_message.as_deref() != expected_current {
            return false;
        }
        session.last_message = last_message;
        true
    })
}

/// Atomically overwrites a session's `label` field. Unlike
/// `mark_session_read_in` there is no precondition on the current value --
/// `label` is always overwritten with the given value.
pub(crate) fn update_session_label_in(
    sessions_dir: &Path,
    session_id: &str,
    label: Option<String>,
) -> Result<()> {
    update_session_in(sessions_dir, session_id, |session| {
        session.label = label;
        true
    })
}

/// Sets `label` on a session, but only if its current on-disk value still
/// equals `expected_current`. Resolves the default sessions directory --
/// see `update_session_label_if_unchanged_in` for the full contract.
pub fn update_session_label_if_unchanged(
    session_id: &str,
    expected_current: Option<&str>,
    new_label: Option<String>,
) -> Result<bool> {
    update_session_label_if_unchanged_in(&sessions_dir()?, session_id, expected_current, new_label)
}

/// Compare-and-swap variant of `update_session_label_in`: applies
/// `new_label` only when the session's current `label` still equals
/// `expected_current`, so a manual rename made after `expected_current` was
/// snapshotted is never clobbered by a stale write (e.g. a detached title
/// generation that finishes after the user renamed the session by hand).
/// Returns whether the write happened -- `false` covers both a mismatched
/// label and a missing session record.
pub(crate) fn update_session_label_if_unchanged_in(
    sessions_dir: &Path,
    session_id: &str,
    expected_current: Option<&str>,
    new_label: Option<String>,
) -> Result<bool> {
    let mut applied = false;
    update_session_in(sessions_dir, session_id, |session| {
        if session.label.as_deref() != expected_current {
            return false;
        }
        session.label = new_label;
        applied = true;
        true
    })?;
    Ok(applied)
}

/// Rebinds a session to a restored tmux pane and clears its archive marker.
/// The archive marker is cleared even when `tmux_info` is unchanged.
///
/// tmux-resurrect restarts the tmux server, renumbering every pane_id.
/// `resurrect::run_restore` calls this so the record names the restored pane:
/// both a pane takeover and `peer wake` act on the pane the record names.
pub(crate) fn update_session_tmux_info_in(
    sessions_dir: &Path,
    session_id: &str,
    tmux_info: &TmuxInfo,
) -> Result<Option<(SessionStatus, DateTime<Utc>, Engine)>> {
    let mut session_snapshot = None;
    update_session_in(sessions_dir, session_id, |session| {
        let mut changed = session.restore_from_archive();
        if session.tmux_info.as_ref() != Some(tmux_info) {
            // A restore can change pane IDs; advancing updated_at here would extend paused/ended retention.
            session.tmux_info = Some(tmux_info.clone());
            changed = true;
        }
        session_snapshot = Some((session.status, session.updated_at, session.engine));
        changed
    })?;
    Ok(session_snapshot)
}

/// Archives a Codex thread before deleting its session record.
/// Returns false when an incomplete todo keeps the row available or it was already absent.
pub fn delete_session(session_id: &str) -> Result<bool> {
    archive::delete_session_with_archive(session_id)
}

/// Deletes a session without archiving its Codex thread.
/// Used when cleanup handles archive ordering separately.
/// Returns false when an incomplete todo keeps the row available or it was already absent.
pub(crate) fn delete_session_without_archive(session_id: &str) -> Result<bool> {
    let sessions_dir = sessions_dir()?;
    let storage_root = agent_file_storage_root();
    delete_session_from_with_storage(&sessions_dir, session_id, storage_root.as_deref())
}

/// Deletes a session from a specific directory.
/// Allows testing with temporary directories.
/// Returns false when an incomplete todo keeps the row available or it was already absent.
pub(crate) fn delete_session_from(sessions_dir: &Path, session_id: &str) -> Result<bool> {
    let storage_root = agent_file_storage_root();
    delete_session_from_with_storage(sessions_dir, session_id, storage_root.as_deref())
}

pub(crate) fn delete_session_from_with_storage(
    sessions_dir: &Path,
    session_id: &str,
    storage_root: Option<&Path>,
) -> Result<bool> {
    let removed = database::delete_session(sessions_dir, session_id)?;
    if removed {
        match storage_root {
            Some(storage_root) => {
                if let Err(error) = super::file::remove_session_storage(storage_root, session_id) {
                    tracing::warn!(%session_id, %error, "failed to remove stored session attachments");
                }
            }
            None => tracing::warn!(
                %session_id,
                "could not resolve file attachment storage for deleted session"
            ),
        }
    }
    Ok(removed)
}

fn agent_file_storage_root() -> Option<PathBuf> {
    match super::file::storage_root() {
        Ok(root) => Some(root),
        Err(error) => {
            tracing::warn!(%error, "failed to resolve agent file storage directory");
            None
        }
    }
}

/// Sorts sessions by updated_at descending with stability threshold.
///
/// Sessions updated within [`SORT_STABILITY_THRESHOLD_SECS`] of each other
/// are considered equivalent and sorted by created_at descending instead.
/// This prevents rapid reordering when multiple sessions are updated concurrently.
pub fn sort_sessions(sessions: &mut [Session]) {
    sessions.sort_by(compare_session_order);
}

pub(crate) fn sort_shared_sessions(sessions: &mut [Arc<Session>]) {
    sessions.sort_by(|a, b| compare_session_order(a, b));
}

fn compare_session_order(a: &Session, b: &Session) -> std::cmp::Ordering {
    let bucket_a = a.updated_at.timestamp() / SORT_STABILITY_THRESHOLD_SECS;
    let bucket_b = b.updated_at.timestamp() / SORT_STABILITY_THRESHOLD_SECS;
    bucket_b
        .cmp(&bucket_a)
        .then_with(|| b.created_at.cmp(&a.created_at))
}

/// Lists current active sessions from disk, excluding ended and replaced sessions.
pub fn list_sessions() -> Result<Vec<Session>> {
    let mut sessions = database::all_unreplaced_sessions(&sessions_dir()?)?;
    sessions.retain(Session::is_living);
    sort_sessions(&mut sessions);
    Ok(sessions)
}

/// Lists every non-archived, unreplaced session from disk, including ended ones.
/// Callers use this when a session must be resolvable after it ended -- e.g.
/// reading `ancestor_session_ids` off a delegated session that already exited.
pub fn list_all_sessions() -> Result<Vec<Session>> {
    list_all_sessions_from(&sessions_dir()?)
}

/// Lists every non-archived, unreplaced session from a directory, including ended ones.
pub(crate) fn list_all_sessions_from(sessions_dir: &Path) -> Result<Vec<Session>> {
    Ok(sort_and_filter_all_sessions(
        database::all_unreplaced_sessions(sessions_dir)?,
    ))
}

fn sort_and_filter_all_sessions(mut sessions: Vec<Session>) -> Vec<Session> {
    sessions.retain(|session| session.archived_at.is_none());
    sort_sessions(&mut sessions);
    sessions
}

pub(crate) fn all_session_rows_from(sessions_dir: &Path) -> Result<Vec<Session>> {
    database::all_sessions(sessions_dir)
}

pub(crate) fn all_session_statuses_from(
    sessions_dir: &Path,
) -> Result<std::collections::HashMap<String, Option<SessionStatus>>> {
    database::all_session_statuses(sessions_dir)
}

pub(crate) fn session_store_revision() -> Result<i64> {
    session_store_revision_from(&sessions_dir()?)
}

pub(crate) fn mark_session_closed_from(sessions_dir: &Path, session_id: &str) -> Result<()> {
    database::mark_session_closed(sessions_dir, session_id)
}

pub(crate) fn clear_session_closed_from(sessions_dir: &Path, session_id: &str) -> Result<()> {
    database::clear_session_closed(sessions_dir, session_id)
}

pub(crate) fn session_store_revision_from(sessions_dir: &Path) -> Result<i64> {
    database::session_store_revision(sessions_dir)
}

pub(crate) fn add_permission_denied_from(
    sessions_dir: &Path,
    session_id: &str,
    tool_use_id: Option<&str>,
    tool_name: &str,
    tool_input: &serde_json::Value,
    reason: Option<&str>,
) -> Result<i64> {
    database::add_permission_denied(
        sessions_dir,
        session_id,
        tool_use_id,
        tool_name,
        tool_input,
        reason,
    )
}

pub(crate) fn permission_denied_operations_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Vec<PermissionDeniedOperation>> {
    database::permission_denied_operations(sessions_dir, session_id)
}

pub(crate) fn resolve_permission_denied_from(
    sessions_dir: &Path,
    session_id: &str,
    seq: i64,
    resolution: PermissionDeniedResolution,
) -> Result<bool> {
    database::resolve_permission_denied(sessions_dir, session_id, seq, resolution)
}

pub(crate) fn resolve_matching_unclassified_permission_denials_from(
    sessions_dir: &Path,
    session_id: &str,
    tool_name: &str,
    tool_input: &serde_json::Value,
    resolution: PermissionDeniedResolution,
) -> Result<usize> {
    database::resolve_matching_unclassified_permission_denials(
        sessions_dir,
        session_id,
        tool_name,
        tool_input,
        resolution,
    )
}

pub(crate) fn insert_permission_retry_approval_from(
    sessions_dir: &Path,
    session_id: &str,
    tool_name: &str,
    tool_input: &serde_json::Value,
    expires_at: i64,
) -> Result<i64> {
    database::insert_permission_retry_approval(
        sessions_dir,
        session_id,
        tool_name,
        tool_input,
        expires_at,
    )
}

pub(crate) fn revoke_permission_retry_approval_from(
    sessions_dir: &Path,
    approval_id: i64,
) -> Result<bool> {
    database::revoke_permission_retry_approval(sessions_dir, approval_id)
}

pub(crate) fn consume_permission_retry_approval_from(
    sessions_dir: &Path,
    session_id: &str,
    tool_name: &str,
    tool_input: &serde_json::Value,
    now: i64,
) -> Result<bool> {
    database::consume_permission_retry_approval(
        sessions_dir,
        session_id,
        tool_name,
        tool_input,
        now,
    )
}

pub(crate) fn add_agent_proposal_in(
    sessions_dir: &Path,
    session_id: &str,
    body: &str,
) -> Result<i64> {
    database::add_agent_proposal(sessions_dir, session_id, body)
}

pub(crate) fn edit_agent_proposal_from(
    sessions_dir: &Path,
    session_id: &str,
    seq: i64,
    body: &str,
) -> Result<bool> {
    database::edit_agent_proposal(sessions_dir, session_id, seq, body)
}

pub(crate) fn agent_proposals(session_id: &str) -> Result<Vec<AgentProposal>> {
    agent_proposals_from(&sessions_dir()?, session_id)
}

pub(crate) fn agent_proposals_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Vec<AgentProposal>> {
    database::agent_proposals(sessions_dir, session_id)
}

pub(crate) fn agent_proposal_from(
    sessions_dir: &Path,
    session_id: &str,
    seq: i64,
) -> Result<Option<AgentProposal>> {
    database::agent_proposal(sessions_dir, session_id, seq)
}

pub(crate) fn write_agent_proposal_answer_at(
    session_id: &str,
    seq: i64,
    answer: &str,
    resolved_at: chrono::DateTime<chrono::Utc>,
) -> Result<bool> {
    write_agent_proposal_answer_at_from(&sessions_dir()?, session_id, seq, answer, resolved_at)
}

pub(crate) fn write_agent_proposal_answer_at_from(
    sessions_dir: &Path,
    session_id: &str,
    seq: i64,
    answer: &str,
    resolved_at: chrono::DateTime<chrono::Utc>,
) -> Result<bool> {
    database::write_agent_proposal_answer_at(sessions_dir, session_id, seq, answer, resolved_at)
}

#[cfg(test)]
pub(crate) fn resolve_agent_proposal_from(
    sessions_dir: &Path,
    session_id: &str,
    seq: i64,
    comment: Option<&str>,
) -> Result<bool> {
    database::resolve_agent_proposal(sessions_dir, session_id, seq, comment)
}

pub(crate) fn resolve_agent_proposal_from_with_reason(
    sessions_dir: &Path,
    session_id: &str,
    seq: i64,
    comment: Option<&str>,
    withdrawal_reason: WithdrawalReason,
) -> Result<bool> {
    database::resolve_agent_proposal_with_reason(
        sessions_dir,
        session_id,
        seq,
        comment,
        Some(withdrawal_reason),
        Utc::now(),
    )
}

pub(crate) fn lock_agent_proposal_resolution_from(
    sessions_dir: &Path,
    session_id: &str,
    seq: i64,
) -> Result<LockedFile> {
    database::lock_agent_proposal_resolution(sessions_dir, session_id, seq)
}

pub(crate) fn add_agent_todo_in(
    sessions_dir: &Path,
    session_id: &str,
    title: &str,
    detail: Option<&str>,
    folded: bool,
) -> Result<i64> {
    database::add_agent_todo(sessions_dir, session_id, title, detail, folded)
}

pub(crate) fn edit_agent_todo_from(
    sessions_dir: &Path,
    session_id: &str,
    seq: i64,
    title: &str,
    detail: Option<&str>,
    folded: bool,
) -> Result<bool> {
    database::edit_agent_todo(sessions_dir, session_id, seq, title, detail, folded)
}

pub(crate) fn agent_todos_from(sessions_dir: &Path, session_id: &str) -> Result<Vec<AgentTodo>> {
    database::agent_todos(sessions_dir, session_id)
}

pub(crate) fn agent_todos(session_id: &str) -> Result<Vec<AgentTodo>> {
    agent_todos_from(&sessions_dir()?, session_id)
}

pub(crate) fn agent_file_from(
    sessions_dir: &Path,
    session_id: &str,
    file_id: &str,
) -> Result<Option<AgentFile>> {
    database::agent_file(sessions_dir, session_id, file_id)
}

#[cfg(test)]
pub(crate) fn resolve_agent_todo_from(
    sessions_dir: &Path,
    session_id: &str,
    seq: i64,
    resolution: TodoResolution,
    comment: Option<&str>,
) -> Result<bool> {
    database::resolve_agent_todo(sessions_dir, session_id, seq, resolution, comment)
}

pub(crate) fn resolve_agent_todo_from_with_reason(
    sessions_dir: &Path,
    session_id: &str,
    seq: i64,
    resolution: TodoResolution,
    comment: Option<&str>,
    withdrawal_reason: WithdrawalReason,
) -> Result<bool> {
    database::resolve_agent_todo_at_with_reason(
        sessions_dir,
        session_id,
        seq,
        resolution,
        comment,
        Some(withdrawal_reason),
        Utc::now(),
    )
}

pub(crate) fn lock_agent_todo_resolution(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<LockedFile> {
    database::lock_agent_todo_resolution(sessions_dir, session_id)
}

pub(crate) fn watch_web_session_states_from(
    sessions_dir: &Path,
) -> Result<Vec<WatchWebSessionState>> {
    database::watch_web_session_states(sessions_dir)
}

pub(crate) fn watch_web_session_state_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Option<WatchWebSessionState>> {
    database::watch_web_session_state(sessions_dir, session_id)
}

pub(crate) fn watch_web_session_start_generation_from(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<i64> {
    database::watch_web_session_start_generation(sessions_dir, session_id)
}

pub(crate) fn set_watch_web_later(
    session_id: &str,
    later_until: Option<DateTime<Utc>>,
    activity_snapshot: DateTime<Utc>,
    until_activity: bool,
) -> Result<bool> {
    database::set_watch_web_later(
        &sessions_dir()?,
        session_id,
        later_until,
        activity_snapshot,
        until_activity,
    )
}

pub(crate) fn set_watch_web_later_in(
    sessions_dir: &Path,
    session_id: &str,
    later_until: Option<DateTime<Utc>>,
    activity_snapshot: DateTime<Utc>,
    until_activity: bool,
) -> Result<bool> {
    database::set_watch_web_later(
        sessions_dir,
        session_id,
        later_until,
        activity_snapshot,
        until_activity,
    )
}

pub(crate) fn set_watch_web_later_after_until_done(
    session_id: &str,
    task_id: &str,
    targets: &[String],
    activity_snapshot: DateTime<Utc>,
    registered_at: DateTime<Utc>,
) -> Result<bool> {
    database::set_watch_web_later_after_until_done(
        &sessions_dir()?,
        session_id,
        task_id,
        targets,
        activity_snapshot,
        registered_at,
    )
}

pub(crate) fn set_watch_web_later_after_until_done_in(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    targets: &[String],
    activity_snapshot: DateTime<Utc>,
    registered_at: DateTime<Utc>,
) -> Result<bool> {
    database::set_watch_web_later_after_until_done(
        sessions_dir,
        session_id,
        task_id,
        targets,
        activity_snapshot,
        registered_at,
    )
}

pub(crate) fn restore_watch_web_later_in(
    sessions_dir: &Path,
    session_id: &str,
    previous: Option<&WatchWebSessionState>,
) -> Result<bool> {
    database::restore_watch_web_later(sessions_dir, session_id, previous)
}

pub(crate) fn clear_watch_web_later(session_id: &str) -> Result<bool> {
    database::clear_watch_web_later(&sessions_dir()?, session_id)
}

pub(crate) fn clear_watch_web_later_in(sessions_dir: &Path, session_id: &str) -> Result<bool> {
    database::clear_watch_web_later(sessions_dir, session_id)
}

pub(crate) fn clear_watch_web_later_after_back_now(session_id: &str) -> Result<bool> {
    database::clear_watch_web_later_after_back_now(&sessions_dir()?, session_id)
}

pub(crate) fn clear_watch_web_later_after_back_now_in(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<bool> {
    database::clear_watch_web_later_after_back_now(sessions_dir, session_id)
}

pub(crate) fn set_watch_web_today(session_id: &str, is_today: bool) -> Result<bool> {
    database::set_watch_web_today(&sessions_dir()?, session_id, is_today)
}

pub(crate) fn set_watch_web_today_in(
    sessions_dir: &Path,
    session_id: &str,
    is_today: bool,
) -> Result<bool> {
    database::set_watch_web_today(sessions_dir, session_id, is_today)
}

pub(crate) fn set_watch_web_primary_task_in(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
) -> Result<bool> {
    database::set_watch_web_primary_task(sessions_dir, session_id, task_id)
}

pub(crate) fn session_changes_since(
    sessions_dir: &Path,
    revision: i64,
) -> Result<SessionStoreChanges> {
    database::session_changes_since(sessions_dir, revision)
}

/// Archives stale sessions and removes records whose retention period expired.
/// Ancestor records remain while an uncollectable descendant references them.
///
/// A session is considered stale if its tmux pane no longer exists.
/// Sessions without tmux_info are kept (they may be running outside tmux).
/// Sessions are checked against their recorded server; failed server queries
/// leave those sessions untouched.
pub fn cleanup_stale_sessions() -> Result<bool> {
    let span = tracing::info_span!(
        "agent.store.cleanup",
        run_id = %crate::shared::log::short_run_id(),
    );
    let _entered = span.enter();
    // `Path::exists()` also returns false on ambiguous errors (e.g. permission
    // denied, a transient mount issue), not just on confirmed deletion. Treat
    // only a confirmed NotFound as "gone" so a live session's file is never
    // deleted because of a stat() error that isn't really about the cwd
    // being removed.
    let cwd_exists =
        |cwd: &Path| !matches!(fs::metadata(cwd), Err(e) if e.kind() == io::ErrorKind::NotFound);
    let storage_root = agent_file_storage_root();
    cleanup_stale_sessions_by_socket_with_storage(
        &sessions_dir()?,
        pane_process_info_for_cleanup,
        cwd_exists,
        storage_root.as_deref(),
    )
}

/// A stopped server is an error here, not an empty list: restoring tmux brings its panes back.
pub(crate) fn pane_process_info_for_cleanup(
    socket_path: Option<&str>,
) -> tmux::Result<Vec<tmux::PaneProcessInfo>> {
    tmux::list_all_pane_process_info_for_socket(
        socket_path,
        TMUX_SESSION_OPTION,
        TMUX_SESSION_OPTION_LEGACY,
    )
}

#[cfg(test)]
fn cleanup_stale_sessions_by_socket<F, G>(dir: &Path, list_panes: F, cwd_exists: G) -> Result<bool>
where
    F: FnMut(Option<&str>) -> tmux::Result<Vec<tmux::PaneProcessInfo>>,
    G: Fn(&Path) -> bool,
{
    cleanup_stale_sessions_by_socket_with_storage(dir, list_panes, cwd_exists, None)
}

fn cleanup_stale_sessions_by_socket_with_storage<F, G>(
    dir: &Path,
    list_panes: F,
    cwd_exists: G,
    storage_root: Option<&Path>,
) -> Result<bool>
where
    F: FnMut(Option<&str>) -> tmux::Result<Vec<tmux::PaneProcessInfo>>,
    G: Fn(&Path) -> bool,
{
    let pane_state = pane_liveness::CachedSessionPaneState::new(list_panes);
    cleanup::cleanup_stale_sessions_in_with_archive_at_storage(
        dir,
        storage_root,
        &pane_state,
        cwd_exists,
        Utc::now(),
        crate::commands::agent::codex_steer::archive_thread,
    )
}

/// Returns whether cleanup archived or removed at least one session record.
#[cfg(test)]
fn cleanup_stale_sessions_in<F, G>(dir: &Path, is_pane_alive: F, cwd_exists: G) -> Result<bool>
where
    F: Fn(&super::types::TmuxInfo) -> Option<bool>,
    G: Fn(&Path) -> bool,
{
    cleanup_stale_sessions_in_with_archive(
        dir,
        is_pane_alive,
        cwd_exists,
        crate::commands::agent::codex_steer::archive_thread,
    )
}

#[cfg(test)]
fn cleanup_stale_sessions_in_with_archive<F, G, A>(
    dir: &Path,
    is_pane_alive: F,
    cwd_exists: G,
    archive_codex_thread: A,
) -> Result<bool>
where
    F: Fn(&super::types::TmuxInfo) -> Option<bool>,
    G: Fn(&Path) -> bool,
    A: FnMut(&str) -> anyhow::Result<()>,
{
    cleanup_stale_sessions_in_with_archive_and_storage(
        dir,
        is_pane_alive,
        cwd_exists,
        archive_codex_thread,
        None,
    )
}

#[cfg(test)]
fn cleanup_stale_sessions_in_with_archive_and_storage<F, G, A>(
    dir: &Path,
    is_pane_alive: F,
    cwd_exists: G,
    archive_codex_thread: A,
    storage_root: Option<&Path>,
) -> Result<bool>
where
    F: Fn(&super::types::TmuxInfo) -> Option<bool>,
    G: Fn(&Path) -> bool,
    A: FnMut(&str) -> anyhow::Result<()>,
{
    archive::cleanup_stale_sessions_in_with_archive_at_and_storage(
        dir,
        storage_root,
        is_pane_alive,
        cwd_exists,
        Utc::now(),
        archive_codex_thread,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::SessionStatus;
    use chrono::{TimeDelta, TimeZone, Utc};
    use rstest::{fixture, rstest};
    use rusqlite::{Connection, OptionalExtension};
    use std::fs::OpenOptions;
    use tempfile::TempDir;

    struct TempSessionDir {
        temp_dir: TempDir,
        sessions_path: PathBuf,
    }

    struct StoredSessionProbe {
        sessions_dir: PathBuf,
        session_id: String,
        legacy_json_path: PathBuf,
    }

    impl StoredSessionProbe {
        fn is_stored(&self) -> bool {
            database::load_session(&self.sessions_dir, &self.session_id)
                .ok()
                .flatten()
                .is_some()
        }

        fn legacy_json_path(&self) -> &Path {
            &self.legacy_json_path
        }

        fn legacy_json_lock_path(&self) -> PathBuf {
            self.legacy_json_path.with_extension("json.lock")
        }
    }

    fn session_record_in(sessions_dir: &Path, session_id: &str) -> Result<StoredSessionProbe> {
        database::validate_session_id(session_id)?;
        Ok(StoredSessionProbe {
            sessions_dir: sessions_dir.to_path_buf(),
            session_id: session_id.to_string(),
            legacy_json_path: sessions_dir.join(format!("{session_id}.json")),
        })
    }

    #[fixture]
    fn temp_session_dir() -> TempSessionDir {
        let temp_dir = TempDir::new().expect("temp dir creation should succeed");
        let sessions_path = temp_dir.path().join("sessions");
        fs::create_dir_all(&sessions_path).expect("dir creation should succeed");
        TempSessionDir {
            temp_dir,
            sessions_path,
        }
    }

    fn copy_initialized_database_for_legacy_import(
        temp_session_dir: &TempSessionDir,
        copy_name: &str,
    ) -> PathBuf {
        let source_path = temp_session_dir.sessions_path.join("sessions.db");
        let connection = Connection::open(&source_path).expect("source database should open");
        connection
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .expect("source database should checkpoint");
        drop(connection);

        let sessions_dir = temp_session_dir.temp_dir.path().join(copy_name);
        fs::create_dir_all(&sessions_dir).expect("copy directory should exist");
        fs::copy(source_path, sessions_dir.join("sessions.db"))
            .expect("initialized database should copy");
        sessions_dir
    }

    fn create_test_session(id: &str) -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: id.to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/tmp/test"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: SessionStatus::Running,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: std::collections::BTreeSet::new(),
            pending_agent_task_ids: std::collections::BTreeSet::new(),
            pending_permission_agent_ids: std::collections::BTreeSet::new(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            agent_status: None,
            agent_status_clear_pending: false,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[test]
    fn session_lists_exclude_ended_replaced_and_archived_sessions() {
        let temp_dir = TempDir::new().expect("temp dir creation should succeed");
        let cache_home = temp_dir.path().to_str().expect("utf8 path").to_string();
        let sessions_path = temp_dir
            .path()
            .join("armyknife")
            .join("cc")
            .join("sessions");

        let mut ended = create_test_session("ended-1");
        ended.status = SessionStatus::Ended;
        let running = create_test_session("running-1");
        let mut replaced = create_test_session("replaced-1");
        replaced.status = SessionStatus::Ended;
        let mut replacement = replaced.clone();
        replacement.session_id = "replacement-1".to_string();
        replacement.status = SessionStatus::Stopped;
        let archived_at = Utc
            .with_ymd_and_hms(2025, 1, 1, 0, 0, 0)
            .single()
            .expect("timestamp should be valid");
        let mut archived = create_test_session("archived-1");
        archived.archived_at = Some(archived_at);
        save_session_to(&sessions_path, &ended).expect("save should succeed");
        save_session_to(&sessions_path, &running).expect("save should succeed");
        save_session_to(&sessions_path, &archived).expect("save should succeed");
        save_rewind_sessions(&sessions_path, &replaced, &replacement)
            .expect("rewind sessions should save");

        let (mut active_ids, mut all_ids, archived_record) =
            temp_env::with_vars([("XDG_CACHE_HOME", Some(cache_home.as_str()))], || {
                let active: Vec<String> = list_sessions()
                    .expect("list_sessions should succeed")
                    .into_iter()
                    .map(|s| s.session_id)
                    .collect();
                let all: Vec<String> = list_all_sessions()
                    .expect("list_all_sessions should succeed")
                    .into_iter()
                    .map(|s| s.session_id)
                    .collect();
                let archived_record =
                    load_session_from(&sessions_path, "archived-1").expect("load should succeed");
                (
                    active,
                    all,
                    archived_record.map(|session| session.archived_at),
                )
            });
        active_ids.sort();
        all_ids.sort();

        assert_eq!(
            (active_ids, all_ids, archived_record),
            (
                vec!["replacement-1".to_string(), "running-1".to_string()],
                vec![
                    "ended-1".to_string(),
                    "replacement-1".to_string(),
                    "running-1".to_string(),
                ],
                Some(Some(archived_at)),
            )
        );
    }

    #[rstest::rstest]
    fn list_all_sessions_from_skips_archived_and_malformed_sessions(
        temp_session_dir: TempSessionDir,
    ) {
        let running = create_test_session("running-session");
        let mut ended = create_test_session("ended-session");
        ended.status = SessionStatus::Ended;
        let mut archived = create_test_session("archived-session");
        archived.archived_at = Some(Utc::now());
        let mut replaced = create_test_session("replaced-session");
        replaced.status = SessionStatus::Ended;
        let mut replacement = replaced.clone();
        replacement.session_id = "replacement-session".to_string();
        replacement.status = SessionStatus::Stopped;
        save_session_to(&temp_session_dir.sessions_path, &running).expect("save running session");
        save_session_to(&temp_session_dir.sessions_path, &ended).expect("save ended session");
        save_session_to(&temp_session_dir.sessions_path, &archived).expect("save archived session");
        save_rewind_sessions(&temp_session_dir.sessions_path, &replaced, &replacement)
            .expect("save replacement sessions");
        fs::write(
            temp_session_dir
                .sessions_path
                .join("malformed-session.json"),
            "not json",
        )
        .expect("write malformed session");

        let mut actual = list_all_sessions_from(&temp_session_dir.sessions_path)
            .expect("list should succeed")
            .into_iter()
            .map(|session| session.session_id)
            .collect::<Vec<_>>();
        actual.sort();

        assert_eq!(
            actual,
            vec![
                "ended-session".to_string(),
                "replacement-session".to_string(),
                "running-session".to_string()
            ]
        );
    }

    #[rstest::rstest]
    fn list_all_sessions_from_adds_context_when_database_directory_cannot_be_created(
        temp_session_dir: TempSessionDir,
    ) {
        let file_path = temp_session_dir.sessions_path.join("not-a-directory");
        fs::write(&file_path, "").expect("write file");

        let error = list_all_sessions_from(&file_path).expect_err("file is not a directory");

        assert_eq!(
            error.to_string(),
            format!("creating sessions dir {}", file_path.display())
        );
    }

    #[test]
    fn test_session_serialization() {
        let session = create_test_session("test-123");
        let json = serde_json::to_string(&session).expect("serialization should succeed");
        let parsed: Session = serde_json::from_str(&json).expect("deserialization should succeed");

        assert_eq!(parsed.session_id, "test-123");
        assert_eq!(parsed.status, SessionStatus::Running);
    }

    #[rstest::rstest]
    fn imports_legacy_json_and_removes_its_lock_file(temp_session_dir: TempSessionDir) {
        let session = create_test_session("import-target");
        let json_path = temp_session_dir.sessions_path.join("import-target.json");
        let lock_path = temp_session_dir
            .sessions_path
            .join("import-target.json.lock");
        let backup_path = temp_session_dir
            .sessions_path
            .join("legacy-json")
            .join("import-target.json");
        fs::write(
            &json_path,
            serde_json::to_vec_pretty(&session).expect("session should serialize"),
        )
        .expect("legacy session should write");
        fs::write(&lock_path, "").expect("legacy lock file should write");

        let imported = load_session_from(&temp_session_dir.sessions_path, "import-target")
            .expect("legacy import should succeed")
            .expect("imported session should load");
        let actual = (
            serde_json::to_value(imported).expect("imported session should serialize"),
            json_path.exists(),
            backup_path.exists(),
            lock_path.exists(),
        );
        let expected = (
            serde_json::to_value(session).expect("expected session should serialize"),
            false,
            true,
            false,
        );

        assert_eq!(actual, expected);
    }

    #[rstest::rstest]
    fn legacy_import_prefers_newer_updated_at_values(temp_session_dir: TempSessionDir) {
        let newer_at = Utc
            .with_ymd_and_hms(2026, 4, 2, 12, 0, 0)
            .single()
            .expect("timestamp should be valid");
        let older_at = newer_at - TimeDelta::hours(1);
        let mut stored = create_test_session("updated-target");
        stored.updated_at = newer_at;
        stored.label = Some("stored value".to_string());
        save_session_to(&temp_session_dir.sessions_path, &stored).expect("stored row should save");
        let older_sessions_dir =
            copy_initialized_database_for_legacy_import(&temp_session_dir, "older-import");
        let newer_sessions_dir =
            copy_initialized_database_for_legacy_import(&temp_session_dir, "newer-import");

        let mut legacy = stored.clone();
        legacy.updated_at = older_at;
        legacy.label = Some("older JSON value".to_string());
        let older_json_path = older_sessions_dir.join("updated-target.json");
        fs::write(
            &older_json_path,
            serde_json::to_vec(&legacy).expect("legacy session should serialize"),
        )
        .expect("legacy session should write");
        let after_older_import = load_session_from(&older_sessions_dir, "updated-target")
            .expect("older legacy import should succeed")
            .expect("stored row should remain");

        legacy.updated_at = newer_at + TimeDelta::hours(1);
        legacy.label = Some("newer JSON value".to_string());
        let newer_json_path = newer_sessions_dir.join("updated-target.json");
        fs::write(
            &newer_json_path,
            serde_json::to_vec(&legacy).expect("newer legacy session should serialize"),
        )
        .expect("newer legacy session should write");
        let after_newer_import = load_session_from(&newer_sessions_dir, "updated-target")
            .expect("newer legacy import should succeed")
            .expect("newer row should load");

        assert_eq!(
            (
                after_older_import.updated_at,
                after_older_import.label,
                after_newer_import.updated_at,
                after_newer_import.label,
            ),
            (
                newer_at,
                Some("stored value".to_string()),
                newer_at + TimeDelta::hours(1),
                Some("newer JSON value".to_string()),
            ),
        );
    }

    #[rstest::rstest]
    fn legacy_import_skips_recreated_session_with_newer_created_at(
        temp_session_dir: TempSessionDir,
    ) {
        let mut stored = create_test_session("recreated-target");
        stored.created_at = Utc
            .with_ymd_and_hms(2026, 4, 2, 12, 0, 0)
            .single()
            .expect("timestamp should be valid");
        stored.updated_at = Utc
            .with_ymd_and_hms(2026, 4, 2, 13, 0, 0)
            .single()
            .expect("timestamp should be valid");
        stored.ancestor_session_ids = vec!["ancestor-session".to_string()];
        save_session_to(&temp_session_dir.sessions_path, &stored).expect("stored row should save");
        let sessions_dir =
            copy_initialized_database_for_legacy_import(&temp_session_dir, "recreated-import");

        let mut recreated = stored.clone();
        recreated.created_at += TimeDelta::minutes(1);
        recreated.updated_at += TimeDelta::minutes(1);
        recreated.ancestor_session_ids.clear();
        let json_path = sessions_dir.join("recreated-target.json");
        fs::write(
            &json_path,
            serde_json::to_vec(&recreated).expect("recreated session should serialize"),
        )
        .expect("recreated legacy session should write");

        let imported = load_session_from(&sessions_dir, "recreated-target")
            .expect("legacy import should succeed")
            .expect("stored row should remain");
        let backup_path = sessions_dir
            .join("legacy-json")
            .join("recreated-target.json");
        let actual = (
            imported.created_at,
            imported.updated_at,
            imported.ancestor_session_ids,
            json_path.exists(),
            backup_path.exists(),
        );
        let expected = (
            stored.created_at,
            stored.updated_at,
            stored.ancestor_session_ids,
            false,
            true,
        );

        assert_eq!(actual, expected);
    }

    #[rstest::rstest]
    fn removes_legacy_backup_after_thirty_days(temp_session_dir: TempSessionDir) {
        save_session_to(
            &temp_session_dir.sessions_path,
            &create_test_session("retained-legacy"),
        )
        .expect("session should save");
        let source_connection =
            Connection::open(temp_session_dir.sessions_path.join("sessions.db"))
                .expect("database should open");
        source_connection
            .execute(
                "INSERT INTO session_store_meta (key, value) VALUES ('legacy-imported-at', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [(Utc::now() - TimeDelta::days(31)).to_rfc3339()],
            )
            .expect("legacy import time should update");
        drop(source_connection);
        let sessions_dir =
            copy_initialized_database_for_legacy_import(&temp_session_dir, "expired-backup");
        let backup_dir = sessions_dir.join("legacy-json");
        fs::create_dir_all(&backup_dir).expect("legacy backup directory should exist");
        fs::write(backup_dir.join("retained-legacy.json"), "fixture backup")
            .expect("legacy backup should write");

        list_all_sessions_from(&sessions_dir)
            .expect("opening the database should clean expired backups");

        assert!(!backup_dir.exists());
    }

    #[rstest::rstest]
    fn late_legacy_import_refreshes_backup_retention(temp_session_dir: TempSessionDir) {
        let initial = create_test_session("existing-row");
        save_session_to(&temp_session_dir.sessions_path, &initial).expect("row should save");
        let sessions_dir =
            copy_initialized_database_for_legacy_import(&temp_session_dir, "late-import");
        let backup_dir = sessions_dir.join("legacy-json");
        fs::create_dir_all(&backup_dir).expect("legacy backup directory should exist");
        let earlier_backup = backup_dir.join("earlier-import.json");
        fs::write(&earlier_backup, "retained backup").expect("earlier backup should write");
        let connection =
            Connection::open(sessions_dir.join("sessions.db")).expect("database should open");
        connection
            .execute(
                "INSERT INTO session_store_meta (key, value) VALUES ('legacy-imported-at', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [(Utc::now() - TimeDelta::days(31)).to_rfc3339()],
            )
            .expect("legacy import time should update");
        drop(connection);

        let late_session = create_test_session("late-import");
        let late_json = sessions_dir.join("late-import.json");
        fs::write(
            &late_json,
            serde_json::to_vec(&late_session).expect("legacy session should serialize"),
        )
        .expect("late legacy session should write");
        let loaded = load_session_from(&sessions_dir, "late-import")
            .expect("late legacy import should succeed")
            .expect("late session should load");

        assert_eq!(
            (
                loaded.session_id,
                earlier_backup.exists(),
                backup_dir.join("late-import.json").exists(),
            ),
            ("late-import".to_string(), true, true),
        );
    }

    #[rstest::rstest]
    fn preserves_active_orphaned_legacy_lock_files(temp_session_dir: TempSessionDir) {
        let lock_path = temp_session_dir
            .sessions_path
            .join("creating-session.json.lock");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .expect("legacy lock should open");
        lock.try_lock().expect("legacy lock should be acquired");

        database::open_connection(&temp_session_dir.sessions_path)
            .expect("database should open while the legacy writer holds its lock");
        let lock_exists_while_owned = lock_path.exists();
        drop(lock);

        database::open_connection(&temp_session_dir.sessions_path)
            .expect("database should open after the legacy writer releases its lock");

        assert_eq!((lock_exists_while_owned, lock_path.exists()), (true, false));
    }

    const UNDECODABLE_SESSION_ID: &str = "undecodable-session";

    struct UndecodableSession {
        temp_session_dir: TempSessionDir,
        data: String,
    }

    #[fixture]
    fn undecodable_session(temp_session_dir: TempSessionDir) -> UndecodableSession {
        let data = "{not-json".to_string();
        let connection = database::open_connection(&temp_session_dir.sessions_path)
            .expect("session database should open");
        connection
            .execute(
                "INSERT INTO sessions (session_id, data, rev) VALUES (?1, ?2, 7)",
                rusqlite::params![UNDECODABLE_SESSION_ID, data],
            )
            .expect("undecodable session row should insert");
        connection
            .execute(
                "UPDATE session_store_meta SET value = '7' WHERE key = 'revision'",
                [],
            )
            .expect("revision should match inserted row");
        UndecodableSession {
            temp_session_dir,
            data,
        }
    }

    #[rstest::rstest]
    fn session_lock_load_reports_undecodable_records(undecodable_session: UndecodableSession) {
        let lock = lock_session_for_update(
            &undecodable_session.temp_session_dir.sessions_path,
            UNDECODABLE_SESSION_ID,
        )
        .expect("session lock should open");
        let actual = lock.load().err().map(|error| error.to_string());

        assert_eq!(
            actual,
            Some(format!(
                "session {UNDECODABLE_SESSION_ID} is stored but its data cannot be decoded"
            )),
        );
    }

    #[rstest::rstest]
    fn load_skips_undecodable_records(undecodable_session: UndecodableSession) {
        let actual = load_session_from(
            &undecodable_session.temp_session_dir.sessions_path,
            UNDECODABLE_SESSION_ID,
        )
        .expect("reading an undecodable session should succeed")
        .map(|session| session.session_id);

        assert_eq!(actual, None);
    }

    #[rstest::rstest]
    fn save_does_not_overwrite_undecodable_records(undecodable_session: UndecodableSession) {
        let sessions_dir = &undecodable_session.temp_session_dir.sessions_path;
        let save_result =
            save_session_to(sessions_dir, &create_test_session(UNDECODABLE_SESSION_ID));
        let connection = rusqlite::Connection::open(sessions_dir.join("sessions.db"))
            .expect("session database should open");
        let stored_row = connection
            .query_row(
                "SELECT data, rev FROM sessions WHERE session_id = ?1",
                [UNDECODABLE_SESSION_ID],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .expect("undecodable row should remain stored");
        let revision = connection
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM session_store_meta WHERE key = 'revision'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .expect("store revision should remain readable");

        assert_eq!(
            (save_result.is_ok(), stored_row, revision),
            (false, (undecodable_session.data, 7), 7),
        );
    }

    #[rstest::rstest]
    fn update_skips_undecodable_records(undecodable_session: UndecodableSession) {
        let sessions_dir = &undecodable_session.temp_session_dir.sessions_path;
        let update_result = update_session_in(sessions_dir, UNDECODABLE_SESSION_ID, |session| {
            session.label = Some("replacement".to_string());
            true
        });
        let connection = rusqlite::Connection::open(sessions_dir.join("sessions.db"))
            .expect("session database should open");
        let stored_row = connection
            .query_row(
                "SELECT data, rev FROM sessions WHERE session_id = ?1",
                [UNDECODABLE_SESSION_ID],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .expect("undecodable row should remain stored");
        let revision = connection
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM session_store_meta WHERE key = 'revision'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .expect("store revision should remain readable");

        assert_eq!(
            (update_result.is_ok(), stored_row, revision),
            (true, (undecodable_session.data, 7), 7),
        );
    }

    #[rstest::rstest]
    fn legacy_import_skips_undecodable_database_rows(undecodable_session: UndecodableSession) {
        let sessions_dir = copy_initialized_database_for_legacy_import(
            &undecodable_session.temp_session_dir,
            "undecodable-import",
        );
        let legacy_json = sessions_dir.join(format!("{UNDECODABLE_SESSION_ID}.json"));
        fs::write(
            &legacy_json,
            serde_json::to_vec(&create_test_session(UNDECODABLE_SESSION_ID))
                .expect("legacy session should serialize"),
        )
        .expect("legacy session should write");

        let importable_session = create_test_session("valid-legacy-session");
        let importable_legacy_json = sessions_dir.join("valid-legacy-session.json");
        fs::write(
            &importable_legacy_json,
            serde_json::to_vec(&importable_session).expect("legacy session should serialize"),
        )
        .expect("legacy session should write");

        let connection = database::open_connection(&sessions_dir)
            .expect("database should open when legacy data conflicts with an undecodable row");
        let stored_data = connection
            .query_row(
                "SELECT data FROM sessions WHERE session_id = ?1",
                [UNDECODABLE_SESSION_ID],
                |row| row.get::<_, String>(0),
            )
            .expect("undecodable row should remain stored");
        let backup_path = sessions_dir
            .join("legacy-json")
            .join(format!("{UNDECODABLE_SESSION_ID}.json"));
        let imported_data: Option<String> = connection
            .query_row(
                "SELECT data FROM sessions WHERE session_id = ?1",
                [importable_session.session_id.as_str()],
                |row| row.get(0),
            )
            .optional()
            .expect("valid legacy session should be queryable");
        let importable_backup_path = sessions_dir
            .join("legacy-json")
            .join("valid-legacy-session.json");

        assert_eq!(
            (
                stored_data,
                legacy_json.exists(),
                backup_path.exists(),
                imported_data,
                importable_legacy_json.exists(),
                importable_backup_path.exists(),
            ),
            (
                undecodable_session.data,
                true,
                false,
                Some(
                    database::serialize_session(&importable_session)
                        .expect("legacy session should serialize"),
                ),
                false,
                true,
            ),
        );
    }

    #[rstest::rstest]
    fn database_open_succeeds_when_legacy_import_fails(temp_session_dir: TempSessionDir) {
        let legacy_json = temp_session_dir.sessions_path.join("blocked-import.json");
        fs::write(&legacy_json, "invalid legacy record").expect("legacy JSON should write");
        fs::create_dir(legacy_json.with_extension("json.lock"))
            .expect("legacy lock path should become unreadable");

        let connection = database::open_connection(&temp_session_dir.sessions_path)
            .expect("legacy import failure should not prevent opening the database");
        let row_count = connection
            .query_row("SELECT COUNT(*) FROM sessions", [], |row| {
                row.get::<_, i64>(0)
            })
            .expect("database should remain usable");

        assert_eq!(row_count, 0);
    }

    #[test]
    fn test_save_and_load_session() {
        let temp_dir = TempDir::new().expect("temp dir creation should succeed");
        let sessions_path = temp_dir.path().join("sessions");
        std::fs::create_dir_all(&sessions_path).expect("dir creation should succeed");

        let session = create_test_session("save-load-test");
        save_session_to(&sessions_path, &session).expect("save should succeed");
        let loaded = load_session_from(&sessions_path, "save-load-test")
            .expect("load should succeed")
            .expect("session should exist");

        assert_eq!(
            (loaded.session_id, loaded.status),
            ("save-load-test".to_string(), SessionStatus::Running),
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running, true)]
    #[case::waiting_input(SessionStatus::WaitingInput, true)]
    #[case::failed(SessionStatus::Failed, true)]
    #[case::stopped(SessionStatus::Stopped, false)]
    #[case::paused(SessionStatus::Paused, false)]
    #[case::ended(SessionStatus::Ended, false)]
    fn load_forgets_permission_requests_of_a_session_that_stopped(
        temp_session_dir: TempSessionDir,
        #[case] status: SessionStatus,
        #[case] kept: bool,
    ) {
        let mut session = create_test_session("permission-load");
        session.status = status;
        session.pending_permission_agent_ids = ["agent-a".to_string()].into();
        session.pending_permission_request_ids =
            [("agent-a".to_string(), "request-a".to_string())].into();
        session.status_after_permission = Some(SessionStatus::Running);
        save_session_to(&temp_session_dir.sessions_path, &session).expect("save");

        let loaded = load_session_from(&temp_session_dir.sessions_path, "permission-load")
            .expect("load")
            .expect("session should exist");

        let expected = if kept {
            (
                session.pending_permission_agent_ids,
                session.pending_permission_request_ids,
                session.status_after_permission,
            )
        } else {
            Default::default()
        };
        assert_eq!(
            (
                loaded.pending_permission_agent_ids,
                loaded.pending_permission_request_ids,
                loaded.status_after_permission,
            ),
            expected
        );
    }

    #[rstest]
    #[case::empty_id("", false)]
    #[case::parent_traversal("../etc/passwd", false)]
    #[case::nested_path("foo/bar", false)]
    #[case::windows_nested_path("foo\\bar", false)]
    #[case::dot_dot("..", false)]
    #[case::valid_hyphenated_id("valid-session-id", true)]
    #[case::valid_underscored_id("session_123", true)]
    fn session_store_rejects_invalid_ids_at_its_api(
        temp_session_dir: TempSessionDir,
        #[case] session_id: &str,
        #[case] expected_to_load: bool,
    ) {
        let actual_to_load = load_session_from(&temp_session_dir.sessions_path, session_id).is_ok();

        assert_eq!(actual_to_load, expected_to_load);
    }

    mod session_lock_tests {
        use super::*;
        use rstest::rstest;
        use std::sync::{Arc, Barrier};

        #[rstest]
        fn load_then_save_round_trips_a_mutation(temp_session_dir: TempSessionDir) {
            let session = create_test_session("lock-test");
            save_session_to(&temp_session_dir.sessions_path, &session).expect("save");

            let lock = lock_session_for_update(&temp_session_dir.sessions_path, "lock-test")
                .expect("lock");
            let mut loaded = lock.load().expect("load").expect("session exists");
            loaded
                .pending_permission_agent_ids
                .insert("agent-a".to_string());
            lock.save(&loaded).expect("save");
            drop(lock);

            let reloaded = load_session_from(&temp_session_dir.sessions_path, "lock-test")
                .expect("load")
                .expect("session exists");
            assert_eq!(
                reloaded.pending_permission_agent_ids,
                std::collections::BTreeSet::from(["agent-a".to_string()])
            );
        }

        #[rstest]
        fn concurrent_updates_do_not_overwrite_same_or_different_sessions(
            temp_session_dir: TempSessionDir,
        ) {
            let sessions_dir = temp_session_dir.sessions_path.clone();
            let worker_count = 8;
            save_session_to(&sessions_dir, &create_test_session("shared-row"))
                .expect("shared row should save");
            let worker_ids = (0..worker_count)
                .map(|index| format!("worker-{index}"))
                .collect::<Vec<_>>();
            for worker_id in &worker_ids {
                save_session_to(&sessions_dir, &create_test_session(worker_id))
                    .expect("worker row should save");
            }

            let barrier = Arc::new(Barrier::new(worker_count + 1));
            let workers = worker_ids
                .iter()
                .map(|worker_id| {
                    let sessions_dir = sessions_dir.clone();
                    let worker_id = worker_id.clone();
                    let barrier = Arc::clone(&barrier);
                    std::thread::spawn(move || {
                        barrier.wait();
                        update_session_in(&sessions_dir, "shared-row", |session| {
                            session
                                .pending_permission_agent_ids
                                .insert(worker_id.clone());
                            true
                        })
                        .expect("shared row update should succeed");
                        update_session_in(&sessions_dir, &worker_id, |session| {
                            session
                                .pending_permission_agent_ids
                                .insert(worker_id.clone());
                            true
                        })
                        .expect("independent row update should succeed");
                    })
                })
                .collect::<Vec<_>>();
            barrier.wait();
            for worker in workers {
                worker.join().expect("writer thread should complete");
            }

            let shared = load_session_from(&sessions_dir, "shared-row")
                .expect("shared row should load")
                .expect("shared row should exist")
                .pending_permission_agent_ids;
            let independent = worker_ids
                .iter()
                .map(|worker_id| {
                    load_session_from(&sessions_dir, worker_id)
                        .expect("worker row should load")
                        .expect("worker row should exist")
                        .pending_permission_agent_ids
                })
                .collect::<Vec<_>>();
            let expected_shared = worker_ids
                .iter()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>();
            let expected_independent = worker_ids
                .iter()
                .map(|worker_id| std::collections::BTreeSet::from([worker_id.clone()]))
                .collect::<Vec<_>>();

            assert_eq!(
                (shared, independent),
                (expected_shared, expected_independent)
            );
        }

        #[rstest]
        fn touch_advances_revision_without_changing_session_data(temp_session_dir: TempSessionDir) {
            let session = create_test_session("touch-row");
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("session should save");
            let before_revision = database::session_store_revision(&temp_session_dir.sessions_path)
                .expect("revision should load");
            let before = serde_json::to_value(
                load_session_from(&temp_session_dir.sessions_path, "touch-row")
                    .expect("session should load")
                    .expect("session should exist"),
            )
            .expect("session should serialize");

            database::touch_session(&temp_session_dir.sessions_path, "touch-row")
                .expect("touch should succeed");

            let after = serde_json::to_value(
                load_session_from(&temp_session_dir.sessions_path, "touch-row")
                    .expect("session should load")
                    .expect("session should exist"),
            )
            .expect("session should serialize");
            let after_revision = database::session_store_revision(&temp_session_dir.sessions_path)
                .expect("revision should load");
            assert_eq!(
                (before == after, after_revision),
                (true, before_revision + 1),
            );
        }
    }

    mod cleanup_stale_sessions_tests {
        use super::*;
        use crate::commands::agent::types::TmuxInfo;
        use rstest::rstest;
        use sha2::{Digest, Sha256};

        /// Mock that treats all panes as dead
        fn mock_pane_always_dead(_info: &TmuxInfo) -> Option<bool> {
            Some(false)
        }

        /// Mock that treats all panes as alive
        fn mock_pane_always_alive(_info: &TmuxInfo) -> Option<bool> {
            Some(true)
        }

        /// Mock that treats every cwd as existing on disk
        fn mock_cwd_always_exists(_cwd: &Path) -> bool {
            true
        }

        /// Mock that treats every cwd as missing from disk
        fn mock_cwd_always_missing(_cwd: &Path) -> bool {
            false
        }

        #[rstest]
        #[case::running(SessionStatus::Running)]
        #[case::paused(SessionStatus::Paused)]
        fn archives_session_with_dead_pane(
            temp_session_dir: TempSessionDir,
            #[case] status: SessionStatus,
        ) {
            let session_id = "dead-pane-test";
            let path = session_record_in(&temp_session_dir.sessions_path, session_id)
                .expect("session_record_in should succeed");

            let mut session = create_test_session(session_id);
            session.status = status;
            session.tmux_info = Some(TmuxInfo {
                session_name: "test".to_string(),
                window_name: "test".to_string(),
                window_index: 0,
                pane_id: "%99999".to_string(),
                socket_path: None,
            });
            session.label = Some("retained label".to_string());
            session.crit_urls = vec!["https://example.invalid/review".to_string()];
            session.ancestor_session_ids = vec!["parent-session".to_string()];
            session
                .pending_bg_task_ids
                .insert("background-task".to_string());
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("save should succeed");
            assert!(
                path.is_stored(),
                "session record should exist before cleanup"
            );

            let archived_at = Utc
                .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
                .single()
                .expect("timestamp should be valid");
            let changed = archive::cleanup_stale_sessions_in_with_archive_at(
                &temp_session_dir.sessions_path,
                mock_pane_always_dead,
                mock_cwd_always_exists,
                archived_at,
                |_| Ok(()),
            )
            .expect("cleanup should succeed");

            let restored = load_session_from(&temp_session_dir.sessions_path, session_id)
                .expect("load should succeed")
                .map(|session| {
                    (
                        session.archived_at,
                        session.label,
                        session.crit_urls,
                        session.ancestor_session_ids,
                        session.pending_bg_task_ids,
                    )
                });
            assert_eq!(
                (changed, path.is_stored(), restored),
                (
                    true,
                    true,
                    Some((
                        Some(archived_at),
                        Some("retained label".to_string()),
                        vec!["https://example.invalid/review".to_string()],
                        vec!["parent-session".to_string()],
                        std::collections::BTreeSet::from(["background-task".to_string()]),
                    )),
                ),
            );
        }

        #[rstest]
        fn archives_codex_thread_only_when_archived_session_is_collected(
            temp_session_dir: TempSessionDir,
        ) {
            let session_id = "stale-codex-session";
            let path = session_record_in(&temp_session_dir.sessions_path, session_id)
                .expect("session_record_in should succeed");
            let mut session = create_test_session(session_id);
            session.engine = Engine::Codex;
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("save should succeed");
            let archive_calls = std::cell::RefCell::new(Vec::new());
            let archived_at = Utc
                .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
                .single()
                .expect("timestamp should be valid");

            let first_changed = archive::cleanup_stale_sessions_in_with_archive_at(
                &temp_session_dir.sessions_path,
                mock_pane_always_alive,
                mock_cwd_always_missing,
                archived_at,
                |_| Ok(()),
            )
            .expect("cleanup should succeed");
            let archived_record = load_session_from(&temp_session_dir.sessions_path, session_id)
                .expect("load should succeed")
                .map(|session| session.archived_at);
            let calls_before_collection = archive_calls.borrow().clone();

            let removed_after_retention = archive::cleanup_stale_sessions_in_with_archive_at(
                &temp_session_dir.sessions_path,
                mock_pane_always_alive,
                mock_cwd_always_exists,
                archived_at + TimeDelta::days(8),
                |thread_id| {
                    let lock_available =
                        lock_session_for_update(&temp_session_dir.sessions_path, thread_id).is_ok();
                    archive_calls.borrow_mut().push((
                        thread_id.to_string(),
                        path.is_stored(),
                        lock_available,
                    ));
                    Err(anyhow::anyhow!("fixture archive failure"))
                },
            )
            .expect("cleanup should continue after archive failure");

            assert_eq!(
                (
                    first_changed,
                    archived_record,
                    calls_before_collection,
                    removed_after_retention,
                    archive_calls.into_inner(),
                    path.is_stored(),
                ),
                (
                    true,
                    Some(Some(archived_at)),
                    Vec::new(),
                    true,
                    vec![("stale-codex-session".to_string(), true, true)],
                    false,
                ),
            );
        }

        #[rstest]
        fn keeps_session_restored_during_codex_archiving(temp_session_dir: TempSessionDir) {
            let session_id = "restored-during-gc";
            let path = session_record_in(&temp_session_dir.sessions_path, session_id)
                .expect("session_record_in should succeed");
            let now = Utc
                .with_ymd_and_hms(2026, 1, 10, 0, 0, 0)
                .single()
                .expect("timestamp should be valid");
            let mut session = create_test_session(session_id);
            session.engine = Engine::Codex;
            session.archived_at = Some(now - TimeDelta::days(8));
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("save should succeed");
            let archive_calls = std::cell::RefCell::new(Vec::new());

            let changed = archive::cleanup_stale_sessions_in_with_archive_at(
                &temp_session_dir.sessions_path,
                mock_pane_always_alive,
                mock_cwd_always_exists,
                now,
                |thread_id| {
                    archive_calls.borrow_mut().push(thread_id.to_string());
                    update_session_in(&temp_session_dir.sessions_path, thread_id, |session| {
                        session.archived_at = None;
                        session.status = SessionStatus::Running;
                        session.updated_at = now;
                        true
                    })?;
                    Ok(())
                },
            )
            .expect("cleanup should preserve a session restored during archiving");

            let restored = load_session_from(&temp_session_dir.sessions_path, session_id)
                .expect("load should succeed")
                .map(|session| (session.archived_at, session.status));
            assert_eq!(
                (
                    changed,
                    archive_calls.into_inner(),
                    path.is_stored(),
                    restored
                ),
                (
                    false,
                    vec!["restored-during-gc".to_string()],
                    true,
                    Some((None, SessionStatus::Running)),
                ),
            );
        }

        #[rstest]
        fn cleanup_archives_sessions_from_the_database(temp_session_dir: TempSessionDir) {
            let now = Utc
                .with_ymd_and_hms(2026, 1, 10, 0, 0, 0)
                .single()
                .expect("timestamp should be valid");
            for session_id in ["locked-session", "available-session"] {
                let mut session = create_test_session(session_id);
                session.tmux_info = Some(TmuxInfo {
                    session_name: "test".to_string(),
                    window_name: "test".to_string(),
                    window_index: 0,
                    pane_id: "%99999".to_string(),
                    socket_path: None,
                });
                save_session_to(&temp_session_dir.sessions_path, &session)
                    .expect("save should succeed");
            }

            let changed = archive::cleanup_stale_sessions_in_with_archive_at(
                &temp_session_dir.sessions_path,
                mock_pane_always_dead,
                mock_cwd_always_exists,
                now,
                |_| Ok(()),
            )
            .expect("cleanup should succeed");

            let actual = (
                changed,
                load_session_from(&temp_session_dir.sessions_path, "locked-session")
                    .expect("load should succeed")
                    .map(|session| session.archived_at),
                load_session_from(&temp_session_dir.sessions_path, "available-session")
                    .expect("load should succeed")
                    .map(|session| session.archived_at),
            );
            assert_eq!(actual, (true, Some(Some(now)), Some(Some(now))));
        }

        #[rstest]
        fn keeps_session_with_alive_pane(temp_session_dir: TempSessionDir) {
            let session_id = "alive-pane-test";
            let path = session_record_in(&temp_session_dir.sessions_path, session_id)
                .expect("session_record_in should succeed");

            let mut session = create_test_session(session_id);
            session.tmux_info = Some(TmuxInfo {
                session_name: "test".to_string(),
                window_name: "test".to_string(),
                window_index: 0,
                pane_id: "%1".to_string(),
                socket_path: None,
            });
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("save should succeed");

            cleanup_stale_sessions_in(
                &temp_session_dir.sessions_path,
                mock_pane_always_alive,
                mock_cwd_always_exists,
            )
            .expect("cleanup should succeed");

            assert!(path.is_stored(), "session with alive pane should be kept");
        }

        #[rstest]
        fn keeps_session_without_tmux_info(temp_session_dir: TempSessionDir) {
            let session_id = "no-tmux-test";
            let path = session_record_in(&temp_session_dir.sessions_path, session_id)
                .expect("session_record_in should succeed");

            let mut session = create_test_session(session_id);
            session.tmux_info = None;
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("save should succeed");

            // Even with mock that treats all panes as dead, sessions without
            // tmux_info should be kept.
            cleanup_stale_sessions_in(
                &temp_session_dir.sessions_path,
                mock_pane_always_dead,
                mock_cwd_always_exists,
            )
            .expect("cleanup should succeed");

            assert!(path.is_stored(), "session without tmux_info should be kept");
        }

        #[rstest]
        fn archives_session_without_creating_a_lock_file(temp_session_dir: TempSessionDir) {
            let session_id = "with-lock-test";
            let path = session_record_in(&temp_session_dir.sessions_path, session_id)
                .expect("session_record_in should succeed");

            let mut session = create_test_session(session_id);
            session.tmux_info = Some(TmuxInfo {
                session_name: "test".to_string(),
                window_name: "test".to_string(),
                window_index: 0,
                pane_id: "%99999".to_string(),
                socket_path: None,
            });
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("save should succeed");

            let lock_path = path.legacy_json_lock_path();
            assert!(path.is_stored(), "session record should exist");

            let archived_at = Utc
                .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
                .single()
                .expect("timestamp should be valid");
            let changed = archive::cleanup_stale_sessions_in_with_archive_at(
                &temp_session_dir.sessions_path,
                mock_pane_always_dead,
                mock_cwd_always_exists,
                archived_at,
                |_| Ok(()),
            )
            .expect("cleanup should succeed");

            let stored_archived_at = load_session_from(&temp_session_dir.sessions_path, session_id)
                .expect("load should succeed")
                .map(|session| session.archived_at);
            assert_eq!(
                (
                    changed,
                    path.is_stored(),
                    lock_path.exists(),
                    stored_archived_at
                ),
                (true, true, false, Some(Some(archived_at))),
            );
        }

        #[rstest]
        #[case::running(SessionStatus::Running)]
        #[case::waiting(SessionStatus::WaitingInput)]
        #[case::stopped(SessionStatus::Stopped)]
        #[case::paused(SessionStatus::Paused)]
        fn archives_session_when_cwd_is_gone(
            temp_session_dir: TempSessionDir,
            #[case] status: SessionStatus,
        ) {
            let session_id = "orphan-test";
            let path = session_record_in(&temp_session_dir.sessions_path, session_id)
                .expect("session_record_in should succeed");

            let mut session = create_test_session(session_id);
            session.status = status;
            // tmux_info is None here to also cover the straggler-hook case:
            // a Notification fired after worktree cleanup recreates the file with
            // no pane info, so `stale_pane` alone would never catch it.
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("save should succeed");
            assert!(
                path.is_stored(),
                "session record should exist before cleanup"
            );

            let archived_at = Utc
                .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
                .single()
                .expect("timestamp should be valid");
            let changed = archive::cleanup_stale_sessions_in_with_archive_at(
                &temp_session_dir.sessions_path,
                mock_pane_always_alive,
                mock_cwd_always_missing,
                archived_at,
                |_| Ok(()),
            )
            .expect("cleanup should succeed");

            let stored_archived_at = load_session_from(&temp_session_dir.sessions_path, session_id)
                .expect("load should succeed")
                .map(|session| session.archived_at);
            assert_eq!(
                (changed, path.is_stored(), stored_archived_at),
                (true, true, Some(Some(archived_at))),
            );
        }

        #[rstest]
        #[case::running(SessionStatus::Running)]
        #[case::waiting(SessionStatus::WaitingInput)]
        #[case::stopped(SessionStatus::Stopped)]
        #[case::paused(SessionStatus::Paused)]
        fn keeps_session_when_cwd_still_exists(
            temp_session_dir: TempSessionDir,
            #[case] status: SessionStatus,
        ) {
            let session_id = "live-test";
            let path = session_record_in(&temp_session_dir.sessions_path, session_id)
                .expect("session_record_in should succeed");

            let mut session = create_test_session(session_id);
            session.status = status;
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("save should succeed");

            cleanup_stale_sessions_in(
                &temp_session_dir.sessions_path,
                mock_pane_always_dead,
                mock_cwd_always_exists,
            )
            .expect("cleanup should succeed");

            assert!(
                path.is_stored(),
                "session should be kept while its cwd exists"
            );
        }

        #[rstest]
        fn keeps_ended_session_when_cwd_is_gone_but_not_expired(temp_session_dir: TempSessionDir) {
            let session_id = "ended-not-expired";
            let path = session_record_in(&temp_session_dir.sessions_path, session_id)
                .expect("session_record_in should succeed");

            let mut session = create_test_session(session_id);
            session.status = SessionStatus::Ended;
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("save should succeed");

            cleanup_stale_sessions_in(
                &temp_session_dir.sessions_path,
                mock_pane_always_dead,
                mock_cwd_always_missing,
            )
            .expect("cleanup should succeed");

            assert!(
                path.is_stored(),
                "ended session should rely on retention, not cwd existence"
            );
        }

        #[rstest]
        #[case::ended(SessionStatus::Ended, false, false)]
        #[case::paused_without_a_pane(SessionStatus::Paused, false, true)]
        #[case::archived(SessionStatus::Stopped, true, false)]
        fn cleans_up_expired_sessions_without_lock_files(
            temp_session_dir: TempSessionDir,
            #[case] status: SessionStatus,
            #[case] archived: bool,
            #[case] expected_stored: bool,
        ) {
            let session_id = "expired-session";
            let path = session_record_in(&temp_session_dir.sessions_path, session_id)
                .expect("session_record_in should succeed");
            let lock_path = path.legacy_json_lock_path();
            let now = Utc
                .with_ymd_and_hms(2026, 1, 10, 0, 0, 0)
                .single()
                .expect("timestamp should be valid");
            let mut session = create_test_session(session_id);
            session.status = status;
            if archived {
                session.archived_at = Some(now - TimeDelta::days(8));
            } else {
                session.updated_at = now - TimeDelta::days(8);
            }
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("save should succeed");

            let changed = archive::cleanup_stale_sessions_in_with_archive_at(
                &temp_session_dir.sessions_path,
                mock_pane_always_alive,
                mock_cwd_always_exists,
                now,
                |_| Ok(()),
            )
            .expect("cleanup should succeed");

            assert_eq!(
                (changed, path.is_stored(), lock_path.exists()),
                (true, expected_stored, false),
            );
        }

        #[rstest]
        fn removes_stored_file_bytes_when_expired_session_is_collected(
            temp_session_dir: TempSessionDir,
        ) {
            let session_id = "expired-session-with-file";
            let now = Utc
                .with_ymd_and_hms(2026, 1, 10, 0, 0, 0)
                .single()
                .expect("timestamp should be valid");
            let mut session = create_test_session(session_id);
            session.status = SessionStatus::Ended;
            session.updated_at = now - TimeDelta::days(8);
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("session should save");

            let storage_root = temp_session_dir.temp_dir.path().join("attachments");
            let session_storage = storage_root.join(crate::shared::hex::encode(&Sha256::digest(
                session_id.as_bytes(),
            )));
            fs::create_dir_all(&session_storage).expect("attachment directory should be created");
            let file_id = uuid::Uuid::new_v4().to_string();
            fs::write(session_storage.join(&file_id), b"fixture bytes")
                .expect("attachment should be written");
            let file = crate::commands::agent::store::AgentFile {
                id: file_id,
                position: 0,
                name: "fixture.txt".to_owned(),
                caption: None,
                mime_type: None,
                size: b"fixture bytes".len() as i64,
                created_at: now,
            };
            Connection::open(temp_session_dir.sessions_path.join("sessions.db"))
                .expect("session database should open")
                .execute(
                    "INSERT INTO agent_file (session_id, id, position, name, caption, mime_type, size, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    rusqlite::params![
                        session_id,
                        file.id,
                        file.position,
                        file.name,
                        file.caption,
                        file.mime_type,
                        file.size,
                        file.created_at.to_rfc3339(),
                    ],
                )
                .expect("attachment record should be inserted");

            let read_store = WatchWebReadStore::open(&temp_session_dir.sessions_path);
            let stored_files = read_store
                .agent_files(session_id)
                .expect("file records should load");
            let removed = archive::cleanup_stale_sessions_in_with_archive_at_and_storage(
                &temp_session_dir.sessions_path,
                Some(&storage_root),
                mock_pane_always_alive,
                mock_cwd_always_exists,
                now,
                |_| Ok(()),
            )
            .expect("cleanup should succeed");
            let remaining_files = read_store
                .agent_files(session_id)
                .expect("file records should load");

            assert_eq!(
                (
                    removed,
                    session_record_in(&temp_session_dir.sessions_path, session_id)
                        .expect("session record should resolve")
                        .is_stored(),
                    session_storage.exists(),
                    stored_files,
                    remaining_files,
                ),
                (true, false, false, vec![file], Vec::new()),
            );
        }

        #[rstest]
        #[case::non_vibe_descendant_keeps_all_ancestors(
            false,
            false,
            false,
            vec!["descendant", "enabling-ancestor", "intermediate-ancestor"]
        )]
        #[case::vibe_descendant_keeps_all_ancestors(
            true,
            true,
            false,
            vec!["descendant", "enabling-ancestor", "intermediate-ancestor"]
        )]
        #[case::expired_descendant_releases_ancestors(true, true, true, vec![])]
        fn keeps_expired_ancestors_of_an_unexpired_descendant(
            temp_session_dir: TempSessionDir,
            #[case] ancestor_vibe_enabled: bool,
            #[case] descendant_launched_with_vibe: bool,
            #[case] descendant_expired: bool,
            #[case] expected_remaining: Vec<&str>,
        ) {
            let now = Utc
                .with_ymd_and_hms(2026, 1, 10, 0, 0, 0)
                .single()
                .expect("timestamp should be valid");
            let mut ancestor = create_test_session("enabling-ancestor");
            ancestor.status = SessionStatus::Ended;
            ancestor.updated_at = now - TimeDelta::days(8);
            ancestor.vibe_enabled = ancestor_vibe_enabled;
            let mut intermediate = create_test_session("intermediate-ancestor");
            intermediate.status = SessionStatus::Ended;
            intermediate.updated_at = now - TimeDelta::days(8);
            intermediate.ancestor_session_ids = vec!["enabling-ancestor".to_string()];
            intermediate.launched_with_vibe = true;
            let mut descendant = create_test_session("descendant");
            descendant.ancestor_session_ids = vec![
                "enabling-ancestor".to_string(),
                "intermediate-ancestor".to_string(),
            ];
            descendant.launched_with_vibe = descendant_launched_with_vibe;
            if descendant_expired {
                descendant.status = SessionStatus::Ended;
                descendant.updated_at = now - TimeDelta::days(8);
            } else {
                descendant.status = SessionStatus::Paused;
                descendant.updated_at = now;
            }
            for session in [&ancestor, &intermediate, &descendant] {
                save_session_to(&temp_session_dir.sessions_path, session)
                    .expect("save should succeed");
            }

            archive::cleanup_stale_sessions_in_with_archive_at(
                &temp_session_dir.sessions_path,
                mock_pane_always_alive,
                mock_cwd_always_exists,
                now,
                |_| Ok(()),
            )
            .expect("cleanup should succeed");

            let mut remaining = database::all_sessions(&temp_session_dir.sessions_path)
                .expect("sessions should load")
                .into_iter()
                .map(|session| session.session_id)
                .collect::<Vec<_>>();
            remaining.sort();
            assert_eq!(remaining, expected_remaining);
        }

        #[rstest]
        fn retains_archived_session_until_its_archive_retention_expires(
            temp_session_dir: TempSessionDir,
        ) {
            let session_id = "recently-archived";
            let path = session_record_in(&temp_session_dir.sessions_path, session_id)
                .expect("session_record_in should succeed");
            let now = Utc
                .with_ymd_and_hms(2026, 1, 10, 0, 0, 0)
                .single()
                .expect("timestamp should be valid");
            let archived_at = now - TimeDelta::days(3);
            let mut session = create_test_session(session_id);
            session.archived_at = Some(archived_at);
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("save should succeed");

            let changed = archive::cleanup_stale_sessions_in_with_archive_at(
                &temp_session_dir.sessions_path,
                mock_pane_always_dead,
                mock_cwd_always_missing,
                now,
                |_| Ok(()),
            )
            .expect("cleanup should succeed");
            let stored_archived_at = load_session_from(&temp_session_dir.sessions_path, session_id)
                .expect("load should succeed")
                .map(|session| session.archived_at);

            assert_eq!(
                (changed, path.is_stored(), stored_archived_at),
                (false, true, Some(Some(archived_at))),
            );
        }

        #[rstest]
        fn cleanup_uses_recorded_sockets_and_keeps_records_when_a_server_is_unavailable(
            temp_session_dir: TempSessionDir,
        ) {
            let records = [
                ("default-live", "%731", None),
                ("default-stale", "%732", None),
                ("private-live", "%733", Some("/tmp/armyknife-test/private")),
                (
                    "unavailable-server",
                    "%734",
                    Some("/tmp/armyknife-test/unavailable"),
                ),
            ];
            let mut paths = HashMap::new();

            for (session_id, pane_id, socket_path) in records {
                let mut session = create_test_session(session_id);
                session.tmux_info = Some(TmuxInfo {
                    session_name: "fixture-session".to_string(),
                    window_name: "fixture-window".to_string(),
                    window_index: 0,
                    pane_id: pane_id.to_string(),
                    socket_path: socket_path.map(str::to_owned),
                });
                let path = session_record_in(&temp_session_dir.sessions_path, session_id)
                    .expect("session path should be valid");
                save_session_to(&temp_session_dir.sessions_path, &session)
                    .expect("session should save");
                paths.insert(session_id, path);
            }

            let query_counts = std::cell::RefCell::new(HashMap::<Option<String>, usize>::new());
            let pane_info = |pane_id: &str| tmux::PaneProcessInfo {
                pane_id: pane_id.to_string(),
                pane_pid: Some(1),
                session_id: None,
            };
            let removed = cleanup_stale_sessions_by_socket(
                &temp_session_dir.sessions_path,
                |socket_path| {
                    let socket_path = socket_path.map(str::to_owned);
                    *query_counts
                        .borrow_mut()
                        .entry(socket_path.clone())
                        .or_default() += 1;
                    match socket_path.as_deref() {
                        None => Ok(vec![pane_info("%731")]),
                        Some("/tmp/armyknife-test/private") => Ok(vec![pane_info("%733")]),
                        Some("/tmp/armyknife-test/unavailable") => Err(tmux::TmuxError::Internal(
                            "fixture server unavailable".to_string(),
                        )),
                        Some(_) => Err(tmux::TmuxError::Internal("unexpected socket".to_string())),
                    }
                },
                mock_cwd_always_exists,
            )
            .expect("cleanup should tolerate a server query failure");

            assert_eq!(
                (
                    removed,
                    paths["default-live"].is_stored(),
                    paths["default-stale"].is_stored(),
                    paths["private-live"].is_stored(),
                    paths["unavailable-server"].is_stored(),
                    query_counts.into_inner(),
                ),
                (
                    true,
                    true,
                    true,
                    true,
                    true,
                    HashMap::from([
                        (None, 1),
                        (Some("/tmp/armyknife-test/private".to_string()), 1),
                        (Some("/tmp/armyknife-test/unavailable".to_string()), 1),
                    ]),
                ),
            );
        }

        #[derive(Debug)]
        struct PausedPaneOwnershipCase {
            pane_is_listed: bool,
            pane_has_process: bool,
            query_succeeds: bool,
            pane_session_id: Option<&'static str>,
            expected_archived: bool,
        }

        #[rstest]
        #[case::same_session_pane(PausedPaneOwnershipCase {
            pane_is_listed: true,
            pane_has_process: true,
            query_succeeds: true,
            pane_session_id: Some("paused-session"),
            expected_archived: false,
        })]
        #[case::same_session_pane_without_process(PausedPaneOwnershipCase {
            pane_is_listed: true,
            pane_has_process: false,
            query_succeeds: true,
            pane_session_id: Some("paused-session"),
            expected_archived: false,
        })]
        #[case::reused_pane_id(PausedPaneOwnershipCase {
            pane_is_listed: true,
            pane_has_process: true,
            query_succeeds: true,
            pane_session_id: Some("different-session"),
            expected_archived: true,
        })]
        #[case::pane_session_option_is_missing(PausedPaneOwnershipCase {
            pane_is_listed: true,
            pane_has_process: true,
            query_succeeds: true,
            pane_session_id: None,
            expected_archived: true,
        })]
        #[case::pane_missing(PausedPaneOwnershipCase {
            pane_is_listed: false,
            pane_has_process: false,
            query_succeeds: true,
            pane_session_id: None,
            expected_archived: true,
        })]
        #[case::tmux_query_unavailable(PausedPaneOwnershipCase {
            pane_is_listed: true,
            pane_has_process: true,
            query_succeeds: false,
            pane_session_id: None,
            expected_archived: false,
        })]
        fn cleanup_uses_pane_session_option_before_archiving_expired_paused_sessions(
            temp_session_dir: TempSessionDir,
            #[case] case: PausedPaneOwnershipCase,
        ) {
            let session_id = "paused-session";
            let mut session = create_test_session(session_id);
            session.status = SessionStatus::Paused;
            session.updated_at = Utc::now() - TimeDelta::days(ENDED_SESSION_RETENTION_DAYS + 1);
            session.tmux_info = Some(TmuxInfo {
                session_name: "fixture-session".to_string(),
                window_name: "fixture-window".to_string(),
                window_index: 0,
                pane_id: "%99".to_string(),
                socket_path: None,
            });
            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("session should save");

            let changed = cleanup_stale_sessions_by_socket_with_storage(
                &temp_session_dir.sessions_path,
                |_| {
                    if !case.query_succeeds {
                        return Err(tmux::TmuxError::Internal(
                            "fixture server unavailable".to_string(),
                        ));
                    }
                    Ok(if case.pane_is_listed {
                        vec![tmux::PaneProcessInfo {
                            pane_id: "%99".to_string(),
                            pane_pid: case.pane_has_process.then_some(1),
                            session_id: case.pane_session_id.map(str::to_owned),
                        }]
                    } else {
                        Vec::new()
                    })
                },
                mock_cwd_always_exists,
                None,
            )
            .expect("cleanup should tolerate a server query failure");
            let archived = load_session_from(&temp_session_dir.sessions_path, session_id)
                .expect("session should load")
                .map(|session| session.archived_at.is_some());

            assert_eq!(
                (changed, archived),
                (case.expected_archived, Some(case.expected_archived))
            );
        }
    }

    mod mark_session_read_tests {
        use super::*;
        use rstest::rstest;

        fn make_session(status: SessionStatus, read_at: Option<DateTime<Utc>>) -> Session {
            let mut s = create_test_session("mark-target");
            s.status = status;
            s.read_at = read_at;
            s
        }

        #[rstest]
        #[case::unread_stopped_marked(SessionStatus::Stopped, None, true)]
        #[case::running_noop(SessionStatus::Running, None, false)]
        #[case::waiting_input_noop(SessionStatus::WaitingInput, None, false)]
        #[case::failed_noop(SessionStatus::Failed, None, false)]
        #[case::paused_noop(SessionStatus::Paused, None, false)]
        #[case::ended_noop(SessionStatus::Ended, None, false)]
        // Existing timestamps are preserved.
        #[case::read_stopped_noop(
            SessionStatus::Stopped,
            Some(Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap()),
            false,
        )]
        #[case::read_running_noop(
            SessionStatus::Running,
            Some(Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap()),
            false,
        )]
        fn tmux_mark_read_marks_only_unread_stopped_sessions(
            temp_session_dir: TempSessionDir,
            #[case] status: SessionStatus,
            #[case] initial: Option<DateTime<Utc>>,
            #[case] now_should_be_written: bool,
        ) {
            let session = make_session(status, initial);
            save_session_to(&temp_session_dir.sessions_path, &session).expect("save");

            let now = Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap();
            mark_session_read_in(&temp_session_dir.sessions_path, "mark-target", now)
                .expect("mark-read should succeed");

            let reloaded = load_session_from(&temp_session_dir.sessions_path, "mark-target")
                .expect("load")
                .expect("session exists");
            let expected = if now_should_be_written {
                Some(now)
            } else {
                initial
            };
            assert_eq!(reloaded.read_at, expected);
        }

        #[rstest]
        #[case::stopped(SessionStatus::Stopped, None)]
        #[case::running(SessionStatus::Running, None)]
        #[case::waiting_input(SessionStatus::WaitingInput, None)]
        #[case::failed(SessionStatus::Failed, None)]
        #[case::paused(SessionStatus::Paused, None)]
        #[case::overwrites_existing_timestamp(
            SessionStatus::WaitingInput,
            Some(Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap()),
        )]
        #[case::ended_is_unchanged(SessionStatus::Ended, None)]
        fn web_mark_read_marks_any_non_ended_session(
            temp_session_dir: TempSessionDir,
            #[case] status: SessionStatus,
            #[case] initial: Option<DateTime<Utc>>,
        ) {
            let session = make_session(status, initial);
            save_session_to(&temp_session_dir.sessions_path, &session).expect("save");

            let now = Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap();
            mark_session_read_from_web_in(&temp_session_dir.sessions_path, "mark-target", now)
                .expect("web mark-read should succeed");

            let reloaded = load_session_from(&temp_session_dir.sessions_path, "mark-target")
                .expect("load")
                .expect("session exists");
            assert_eq!(
                reloaded.read_at,
                (status != SessionStatus::Ended).then_some(now)
            );
        }

        #[rstest]
        fn missing_session_record_is_noop(temp_session_dir: TempSessionDir) {
            let now = Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap();
            mark_session_read_in(&temp_session_dir.sessions_path, "ghost", now)
                .expect("missing session should be ok");
        }
    }

    mod update_session_label_tests {
        use super::*;
        use rstest::rstest;

        fn make_session(label: Option<&str>) -> Session {
            let mut s = create_test_session("label-target");
            s.label = label.map(str::to_string);
            s
        }

        #[rstest]
        #[case::sets_label_on_none(None, Some("New Title"), Some("New Title"))]
        #[case::overwrites_existing_label(Some("Old Title"), Some("New Title"), Some("New Title"))]
        #[case::clears_via_none(Some("Old Title"), None, None)]
        fn overwrites_label(
            temp_session_dir: TempSessionDir,
            #[case] initial: Option<&str>,
            #[case] update: Option<&str>,
            #[case] expected: Option<&str>,
        ) {
            let session = make_session(initial);
            save_session_to(&temp_session_dir.sessions_path, &session).expect("save");

            update_session_label_in(
                &temp_session_dir.sessions_path,
                "label-target",
                update.map(str::to_string),
            )
            .expect("update should succeed");

            let reloaded = load_session_from(&temp_session_dir.sessions_path, "label-target")
                .expect("load")
                .expect("session exists");
            assert_eq!(reloaded.label, expected.map(str::to_string));
        }

        #[rstest]
        fn missing_session_record_is_noop(temp_session_dir: TempSessionDir) {
            update_session_label_in(
                &temp_session_dir.sessions_path,
                "ghost",
                Some("New Title".to_string()),
            )
            .expect("missing session should be ok");
        }
    }

    mod update_session_label_if_unchanged_tests {
        use super::*;
        use rstest::rstest;

        fn make_session(label: Option<&str>) -> Session {
            let mut s = create_test_session("label-target");
            s.label = label.map(str::to_string);
            s
        }

        #[rstest]
        #[case::none_to_none_matches(None, None, Some("New Title"))]
        #[case::some_to_some_matches(Some("Old Title"), Some("Old Title"), Some("New Title"))]
        fn applies_when_expected_matches_current(
            temp_session_dir: TempSessionDir,
            #[case] initial: Option<&str>,
            #[case] expected_current: Option<&str>,
            #[case] new_label: Option<&str>,
        ) {
            let session = make_session(initial);
            save_session_to(&temp_session_dir.sessions_path, &session).expect("save");

            let applied = update_session_label_if_unchanged_in(
                &temp_session_dir.sessions_path,
                "label-target",
                expected_current,
                new_label.map(str::to_string),
            )
            .expect("update should succeed");

            let reloaded = load_session_from(&temp_session_dir.sessions_path, "label-target")
                .expect("load")
                .expect("session exists");
            assert_eq!(
                (applied, reloaded.label),
                (true, new_label.map(str::to_string))
            );
        }

        #[rstest]
        #[case::none_to_some_mismatches(None, Some("Something Else"))]
        #[case::some_to_none_mismatches(Some("Old Title"), None)]
        #[case::some_to_different_some_mismatches(Some("Old Title"), Some("Different"))]
        fn does_not_apply_when_current_label_changed(
            temp_session_dir: TempSessionDir,
            #[case] initial: Option<&str>,
            #[case] expected_current: Option<&str>,
        ) {
            let session = make_session(initial);
            save_session_to(&temp_session_dir.sessions_path, &session).expect("save");

            let applied = update_session_label_if_unchanged_in(
                &temp_session_dir.sessions_path,
                "label-target",
                expected_current,
                Some("New Title".to_string()),
            )
            .expect("update should succeed");

            let reloaded = load_session_from(&temp_session_dir.sessions_path, "label-target")
                .expect("load")
                .expect("session exists");
            assert_eq!(
                (applied, reloaded.label),
                (false, initial.map(str::to_string))
            );
        }

        #[rstest]
        fn missing_session_record_returns_false_without_error(temp_session_dir: TempSessionDir) {
            let applied = update_session_label_if_unchanged_in(
                &temp_session_dir.sessions_path,
                "ghost",
                None,
                Some("New Title".to_string()),
            )
            .expect("missing session should be ok");

            assert!(!applied);
        }
    }

    mod update_session_tmux_info_tests {
        use super::*;
        use crate::commands::agent::types::TmuxInfo;
        use rstest::rstest;

        fn make_session(tmux_info: Option<TmuxInfo>) -> Session {
            let mut s = create_test_session("pane-target");
            s.tmux_info = tmux_info;
            s
        }

        fn tmux_info(pane_id: &str) -> TmuxInfo {
            TmuxInfo {
                session_name: "main".to_string(),
                window_name: "dev".to_string(),
                window_index: 0,
                pane_id: pane_id.to_string(),
                socket_path: Some("/tmp/armyknife-test/default".to_string()),
            }
        }

        #[rstest]
        #[case::new_pane_id("%1", "%42")]
        #[case::same_pane_id("%42", "%42")]
        fn updates_tmux_info_and_clears_archive(
            temp_session_dir: TempSessionDir,
            #[case] existing_pane_id: &str,
            #[case] restored_pane_id: &str,
        ) {
            let mut session = make_session(Some(tmux_info(existing_pane_id)));
            let archived_at = Utc
                .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
                .single()
                .expect("timestamp should be valid");
            session.archived_at = Some(archived_at);
            let expected_updated_at = session.updated_at;
            save_session_to(&temp_session_dir.sessions_path, &session).expect("save");

            let session_snapshot = update_session_tmux_info_in(
                &temp_session_dir.sessions_path,
                "pane-target",
                &tmux_info(restored_pane_id),
            )
            .expect("update should succeed");

            let reloaded = load_session_from(&temp_session_dir.sessions_path, "pane-target")
                .expect("load")
                .expect("session exists");
            assert_eq!(
                (
                    session_snapshot.map(|(status, updated_at, engine)| (
                        status,
                        updated_at == expected_updated_at,
                        engine,
                    )),
                    reloaded.updated_at == expected_updated_at,
                    reloaded.tmux_info,
                    reloaded.archived_at,
                ),
                (
                    Some((SessionStatus::Running, true, Engine::Claude)),
                    true,
                    Some(TmuxInfo {
                        session_name: "main".to_string(),
                        window_name: "dev".to_string(),
                        window_index: 0,
                        pane_id: restored_pane_id.to_string(),
                        socket_path: Some("/tmp/armyknife-test/default".to_string()),
                    }),
                    None,
                ),
            );
        }

        #[rstest]
        fn populates_tmux_info_and_clears_archive_when_missing(temp_session_dir: TempSessionDir) {
            let mut session = make_session(None);
            session.archived_at = Some(
                Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
                    .single()
                    .expect("timestamp should be valid"),
            );
            let expected_updated_at = session.updated_at;
            save_session_to(&temp_session_dir.sessions_path, &session).expect("save");

            let session_snapshot = update_session_tmux_info_in(
                &temp_session_dir.sessions_path,
                "pane-target",
                &tmux_info("%42"),
            )
            .expect("update should succeed");

            let reloaded = load_session_from(&temp_session_dir.sessions_path, "pane-target")
                .expect("load")
                .expect("session exists");
            assert_eq!(
                (
                    session_snapshot.map(|(status, updated_at, engine)| (
                        status,
                        updated_at == expected_updated_at,
                        engine,
                    )),
                    reloaded.updated_at == expected_updated_at,
                    reloaded.tmux_info,
                    reloaded.archived_at,
                ),
                (
                    Some((SessionStatus::Running, true, Engine::Claude)),
                    true,
                    Some(tmux_info("%42")),
                    None,
                ),
            );
        }

        #[rstest]
        fn missing_session_record_is_noop(temp_session_dir: TempSessionDir) {
            let session_snapshot = update_session_tmux_info_in(
                &temp_session_dir.sessions_path,
                "ghost",
                &tmux_info("%42"),
            )
            .expect("missing session should be ok");

            assert_eq!(session_snapshot, None);
        }
    }

    mod update_session_last_message_if_unchanged_tests {
        use super::*;
        use rstest::rstest;

        fn make_session(last_message: Option<&str>) -> Session {
            let mut s = create_test_session("message-target");
            s.last_message = last_message.map(str::to_string);
            s
        }

        #[rstest]
        fn applies_when_expected_matches_current(temp_session_dir: TempSessionDir) {
            let session = make_session(Some("old message"));
            save_session_to(&temp_session_dir.sessions_path, &session).expect("save");

            update_session_last_message_if_unchanged_in(
                &temp_session_dir.sessions_path,
                "message-target",
                Some("old message"),
                Some("new message".to_string()),
            )
            .expect("update should succeed");

            let reloaded = load_session_from(&temp_session_dir.sessions_path, "message-target")
                .expect("load")
                .expect("session exists");
            assert_eq!(reloaded.last_message, Some("new message".to_string()));
        }

        #[rstest]
        fn does_not_apply_when_current_message_changed(temp_session_dir: TempSessionDir) {
            // Simulates a slower sibling hook event whose transcript read
            // (based on the stale "old message" snapshot) finishes after a
            // faster event already saved "message from newer event".
            let session = make_session(Some("message from newer event"));
            save_session_to(&temp_session_dir.sessions_path, &session).expect("save");

            update_session_last_message_if_unchanged_in(
                &temp_session_dir.sessions_path,
                "message-target",
                Some("old message"),
                Some("message from stale read".to_string()),
            )
            .expect("update should succeed");

            let reloaded = load_session_from(&temp_session_dir.sessions_path, "message-target")
                .expect("load")
                .expect("session exists");
            assert_eq!(
                reloaded.last_message,
                Some("message from newer event".to_string())
            );
        }

        #[rstest]
        fn missing_session_record_is_noop(temp_session_dir: TempSessionDir) {
            update_session_last_message_if_unchanged_in(
                &temp_session_dir.sessions_path,
                "ghost",
                None,
                Some("new message".to_string()),
            )
            .expect("missing session should be ok");
        }
    }

    mod corrupted_file_recovery_tests {
        use super::*;
        use rstest::rstest;

        #[test]
        fn invalid_legacy_json_does_not_require_the_writer_lock_for_reads() {
            let temp_session_dir = temp_session_dir();
            let legacy_json = temp_session_dir.sessions_path.join("invalid.json");
            fs::write(&legacy_json, "{").expect("invalid legacy JSON should be written");
            let mut connection = database::open_connection(&temp_session_dir.sessions_path)
                .expect("session database should open");
            let writer = connection
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .expect("writer transaction should start");

            let loaded = load_session_from(&temp_session_dir.sessions_path, "not-present")
                .expect("read should not wait for a writer transaction");

            assert_eq!(
                (
                    loaded.is_none(),
                    legacy_json.with_extension("json.lock").exists()
                ),
                (true, false)
            );
            drop(writer);
        }

        #[rstest]
        #[case::corrupted_with_extra_data(
            r#"{"session_id": "test", "current_tool": "Bash(cd ...)"}>/dev/null)"}"#,
            "corrupted"
        )]
        #[case::truncated_json(r#"{"session_id": "test", "cwd": "/tmp""#, "truncated")]
        #[case::empty_file("", "empty")]
        fn load_invalid_json_returns_none(
            temp_session_dir: TempSessionDir,
            #[case] content: &str,
            #[case] prefix: &str,
        ) {
            let session_id = format!("{}-test", prefix);
            let path = session_record_in(&temp_session_dir.sessions_path, &session_id)
                .expect("session_record_in should succeed");

            fs::write(path.legacy_json_path(), content).expect("write should succeed");

            let result = load_session_from(&temp_session_dir.sessions_path, &session_id)
                .expect("load should not error");
            assert!(result.is_none(), "{} session should return None", prefix);
            // Invalid legacy JSON is preserved for inspection.
            assert!(
                path.legacy_json_path().exists(),
                "{} JSON should still exist",
                prefix
            );
        }

        #[rstest]
        fn load_valid_session_succeeds(temp_session_dir: TempSessionDir) {
            let session_id = "valid-test";
            let session = create_test_session(session_id);

            save_session_to(&temp_session_dir.sessions_path, &session)
                .expect("save should succeed");

            let loaded = load_session_from(&temp_session_dir.sessions_path, session_id)
                .expect("load should succeed");
            assert!(loaded.is_some(), "valid session should load");
            assert_eq!(loaded.unwrap().session_id, session_id);
        }
    }

    mod sort_sessions_tests {
        use super::*;
        use chrono::{DateTime, TimeDelta};

        /// Fixed base time for deterministic tests.
        /// Aligned to a bucket boundary (timestamp divisible by 30) so that
        /// small positive deltas stay within the same bucket.
        fn base_time() -> DateTime<Utc> {
            DateTime::from_timestamp(1_700_000_400, 0).expect("valid fixed timestamp")
        }

        fn session_with_times(
            id: &str,
            created_at: DateTime<Utc>,
            updated_at: DateTime<Utc>,
        ) -> Session {
            Session {
                launch_id: None,
                archived_at: None,
                pr_context: None,
                created_pr_urls: Vec::new(),
                session_id: id.to_string(),
                work_type: None,
                work_type_pinned: false,
                vibe_enabled: false,
                launched_with_vibe: false,
                child_launch: Default::default(),
                crit_urls: Vec::new(),
                crit_not_waiting_urls: Default::default(),
                web_uis: Vec::new(),
                pending_human_review_ids: Default::default(),
                cwd: PathBuf::from("/tmp/test"),
                transcript_path: None,
                tty: None,
                tmux_info: None,
                status: SessionStatus::Running,
                created_at,
                updated_at,
                last_prompted_at: None,
                last_message: None,
                current_tool: None,
                current_tool_name: None,
                label: None,
                ancestor_session_ids: Vec::new(),
                pending_bg_task_ids: std::collections::BTreeSet::new(),
                pending_agent_task_ids: std::collections::BTreeSet::new(),
                pending_permission_agent_ids: std::collections::BTreeSet::new(),
                status_after_permission: None,
                pending_permission_request_ids: Default::default(),
                read_at: None,
                sweep_signaled: false,
                stop_blocked_by_armyknife: false,
                prompt_id: None,
                agent_status: None,
                agent_status_clear_pending: false,
                engine: Engine::Claude,
                model: None,
                effort: None,
                persistent_skill: None,
            }
        }

        #[test]
        fn within_threshold_sorted_by_created_at() {
            let base = base_time();
            // Both updated_at values fit within the same 30s bucket
            let s1 = session_with_times(
                "older-created",
                base - TimeDelta::seconds(10),
                base + TimeDelta::seconds(5),
            );
            let s2 = session_with_times("newer-created", base, base);

            let mut sessions = vec![s1, s2];
            sort_sessions(&mut sessions);

            // newer created_at should come first (descending)
            assert_eq!(sessions[0].session_id, "newer-created");
            assert_eq!(sessions[1].session_id, "older-created");
        }

        #[test]
        fn beyond_threshold_sorted_by_updated_at() {
            let base = base_time();
            // Ensure sessions fall into different buckets by using a large gap
            let s1 = session_with_times(
                "old-update",
                base - TimeDelta::seconds(120),
                base - TimeDelta::seconds(60),
            );
            let s2 = session_with_times("new-update", base - TimeDelta::seconds(100), base);

            let mut sessions = vec![s1, s2];
            sort_sessions(&mut sessions);

            // More recently updated should come first
            assert_eq!(sessions[0].session_id, "new-update");
            assert_eq!(sessions[1].session_id, "old-update");
        }

        #[test]
        fn same_bucket_stable_by_created_at_descending() {
            let base = base_time();
            // All within the same 30s bucket
            let s1 = session_with_times("a", base - TimeDelta::seconds(20), base);
            let s2 = session_with_times(
                "b",
                base - TimeDelta::seconds(10),
                base + TimeDelta::seconds(3),
            );
            let s3 = session_with_times("c", base, base + TimeDelta::seconds(5));

            let mut sessions = vec![s1, s2, s3];
            sort_sessions(&mut sessions);

            // Should be sorted by created_at descending: c, b, a
            assert_eq!(sessions[0].session_id, "c");
            assert_eq!(sessions[1].session_id, "b");
            assert_eq!(sessions[2].session_id, "a");
        }

        #[test]
        fn mixed_buckets_and_tiebreaker() {
            let base = base_time();
            // s1 and s2 in the same bucket (recent), s3 in an older bucket
            let s1 = session_with_times("recent-old-created", base - TimeDelta::seconds(10), base);
            let s2 = session_with_times("recent-new-created", base, base + TimeDelta::seconds(2));
            let s3 = session_with_times(
                "old-bucket",
                base - TimeDelta::seconds(5),
                base - TimeDelta::seconds(60),
            );

            let mut sessions = vec![s3, s1, s2];
            sort_sessions(&mut sessions);

            // Recent bucket first (s2, s1 by created_at desc), then old bucket (s3)
            assert_eq!(sessions[0].session_id, "recent-new-created");
            assert_eq!(sessions[1].session_id, "recent-old-created");
            assert_eq!(sessions[2].session_id, "old-bucket");
        }
    }

    mod last_selected_session_tests {
        use super::*;
        use rstest::rstest;

        #[rstest]
        fn save_and_load_round_trip(temp_session_dir: TempSessionDir) {
            let file_path = temp_session_dir.sessions_path.join("last_selected_session");
            let session_id = "test-session-123";

            save_last_selected_session_to(&file_path, session_id).expect("save should succeed");

            let loaded = load_last_selected_session_from(&file_path).expect("load should succeed");

            assert_eq!(loaded, Some(session_id.to_string()));
        }

        #[rstest]
        fn load_returns_none_for_nonexistent_file(temp_session_dir: TempSessionDir) {
            let file_path = temp_session_dir.sessions_path.join("nonexistent");

            assert!(!file_path.exists());

            let result = load_last_selected_session_from(&file_path).expect("load should succeed");

            assert!(result.is_none());
        }

        #[rstest]
        fn load_returns_none_for_empty_file(temp_session_dir: TempSessionDir) {
            let file_path = temp_session_dir.sessions_path.join("empty_session");

            // Write empty content directly to test the load function behavior
            fs::write(&file_path, "").expect("write should succeed");

            let result = load_last_selected_session_from(&file_path).expect("load should succeed");

            assert!(result.is_none());
        }

        #[rstest]
        fn load_trims_whitespace(temp_session_dir: TempSessionDir) {
            let file_path = temp_session_dir.sessions_path.join("whitespace_session");

            // Write with trailing newline directly to test the load function behavior
            fs::write(&file_path, "test-session\n").expect("write should succeed");

            let loaded = load_last_selected_session_from(&file_path).expect("load should succeed");

            assert_eq!(loaded, Some("test-session".to_string()));
        }

        #[rstest]
        fn save_creates_parent_directories(temp_session_dir: TempSessionDir) {
            let nested_path = temp_session_dir
                .sessions_path
                .join("nested")
                .join("dir")
                .join("last_selected_session");
            let session_id = "nested-test";

            save_last_selected_session_to(&nested_path, session_id).expect("save should succeed");

            assert!(nested_path.exists());
            let loaded =
                load_last_selected_session_from(&nested_path).expect("load should succeed");
            assert_eq!(loaded, Some(session_id.to_string()));
        }

        #[rstest]
        fn save_overwrites_existing_file(temp_session_dir: TempSessionDir) {
            let file_path = temp_session_dir.sessions_path.join("overwrite_test");

            save_last_selected_session_to(&file_path, "first").expect("save should succeed");
            save_last_selected_session_to(&file_path, "second").expect("save should succeed");

            let loaded = load_last_selected_session_from(&file_path).expect("load should succeed");
            assert_eq!(loaded, Some("second".to_string()));
        }
    }
}
