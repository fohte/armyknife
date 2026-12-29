//! Watch-web messages the server keeps until the turn ends.

use std::path::Path;

use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::resolution_lock::lock_resolution_file;
use super::{WatchWebQueuedAttachment, WatchWebQueuedPrompt, open_connection, validate_session_id};
use crate::shared::file_lock::LockedFile;

/// Why a queued prompt has not been handed to the agent. `None` on a row means it was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WatchWebPromptHold {
    Held,
    /// Held until the next turn finishes, because the last one failed.
    HeldAfterFailedTurn,
    Delivering,
    Undelivered,
    Cancelled,
}

impl WatchWebPromptHold {
    /// Whether the server keeps the message to send it later.
    pub(crate) fn is_held(self) -> bool {
        matches!(self, Self::Held | Self::HeldAfterFailedTurn)
    }

    pub(super) fn from_db_value(value: Option<String>) -> Result<Option<Self>> {
        let Some(value) = value else {
            return Ok(None);
        };
        match value.as_str() {
            "held" => Ok(Some(Self::Held)),
            "delivering" => Ok(Some(Self::Delivering)),
            "undelivered" => Ok(Some(Self::Undelivered)),
            "cancelled" => Ok(Some(Self::Cancelled)),
            _ => anyhow::bail!("unknown watch-web queued prompt hold state: {value}"),
        }
    }
}

pub(crate) fn insert(
    sessions_dir: &Path,
    session_id: &str,
    message_id: &str,
    content: &str,
    attachments: &[WatchWebQueuedAttachment],
    queued_at: DateTime<Utc>,
) -> Result<()> {
    let attachments = serde_json::to_string(attachments)?;
    let mut connection = connection(sessions_dir, session_id)?;
    write_shown(&mut connection, session_id, |connection| {
        // A message held after a failed turn waits for the next turn like the earlier ones, even
        // once a restart has changed the status.
        connection.execute(
            "INSERT INTO watch_web_queued_prompt
                 (session_id, message_id, content, attachments, sent_at, hold_state, resolved,
                  awaiting_turn)
             VALUES (?1, ?2, ?3, ?4, ?5, 'held', 0,
                 EXISTS (SELECT 1 FROM watch_web_queued_prompt
                         WHERE session_id = ?1 AND hold_state = 'held' AND awaiting_turn = 1)
                 OR EXISTS (SELECT 1 FROM sessions
                            WHERE session_id = ?1 AND CASE WHEN json_valid(data)
                                THEN CASE json_extract(data, '$.status')
                                    WHEN 'waiting_input'
                                    THEN json_extract(data, '$.status_after_permission')
                                    ELSE json_extract(data, '$.status')
                                END = 'failed' END))",
            params![
                session_id,
                message_id,
                content,
                attachments,
                queued_at.to_rfc3339(),
            ],
        )
    })?;
    Ok(())
}

/// Also finds cancelled messages.
pub(crate) fn find(
    sessions_dir: &Path,
    session_id: &str,
    message_id: &str,
) -> Result<Option<WatchWebQueuedPrompt>> {
    let connection = connection(sessions_dir, session_id)?;
    Ok(
        super::queued_prompts::query_queued_prompts(&connection, session_id, true)?
            .into_iter()
            .find(|prompt| prompt.message_id.as_deref() == Some(message_id)),
    )
}

/// Takes the right to deliver a held message. Only one caller across processes gets `true`.
pub(crate) fn claim(
    sessions_dir: &Path,
    session_id: &str,
    id: i64,
    sent_at: DateTime<Utc>,
) -> Result<bool> {
    let mut connection = connection(sessions_dir, session_id)?;
    let updated = write_shown(&mut connection, session_id, |connection| {
        connection.execute(
            "UPDATE watch_web_queued_prompt
             SET hold_state = 'delivering', sent_at = ?3, awaiting_turn = 1
             WHERE session_id = ?1 AND id = ?2 AND hold_state = 'held'",
            params![session_id, id, sent_at.to_rfc3339()],
        )
    })?;
    Ok(updated == 1)
}

pub(crate) fn finish(
    sessions_dir: &Path,
    session_id: &str,
    id: i64,
    delivered: bool,
) -> Result<()> {
    let mut connection = connection(sessions_dir, session_id)?;
    if delivered {
        // Shown the same as before, and recording the delivery writes the session next.
        connection.execute(
            "UPDATE watch_web_queued_prompt SET hold_state = NULL
             WHERE session_id = ?1 AND id = ?2 AND hold_state = 'delivering'",
            params![session_id, id],
        )?;
    } else {
        write_shown(&mut connection, session_id, |connection| {
            connection.execute(
                "UPDATE watch_web_queued_prompt SET hold_state = 'undelivered', awaiting_turn = 0
                 WHERE session_id = ?1 AND id = ?2 AND hold_state = 'delivering'",
                params![session_id, id],
            )
        })?;
    }
    Ok(())
}

/// Cancels a held message. Also `true` when it was already cancelled.
pub(crate) fn cancel(sessions_dir: &Path, session_id: &str, id: i64) -> Result<bool> {
    apply_cancel(
        sessions_dir,
        session_id,
        id,
        "UPDATE watch_web_queued_prompt SET hold_state = 'cancelled', awaiting_turn = 0
         WHERE session_id = ?1 AND id = ?2 AND hold_state = 'held'",
    )
}

/// Cancels a message the agent has been handed but not read. Also `true` when it was already
/// cancelled.
pub(crate) fn cancel_handed_over(sessions_dir: &Path, session_id: &str, id: i64) -> Result<bool> {
    apply_cancel(
        sessions_dir,
        session_id,
        id,
        "UPDATE watch_web_queued_prompt
         SET hold_state = 'cancelled', awaiting_turn = 0
         WHERE session_id = ?1 AND id = ?2 AND read_by_agent = 0
             AND hold_state IS NULL AND resolved = 0",
    )
}

/// `update` must not match a cancelled message, so that repeating a cancel leaves the session
/// revision alone.
fn apply_cancel(sessions_dir: &Path, session_id: &str, id: i64, update: &str) -> Result<bool> {
    let mut connection = connection(sessions_dir, session_id)?;
    let updated = write_shown(&mut connection, session_id, |connection| {
        connection.execute(update, params![session_id, id])
    })?;
    // A cancelled message never leaves that state, so this check cannot race another write.
    Ok(updated == 1
        || connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM watch_web_queued_prompt
             WHERE session_id = ?1 AND id = ?2 AND hold_state = 'cancelled')",
            params![session_id, id],
            |row| row.get(0),
        )?)
}

/// Records that the agent is reading a message. `false` when it was cancelled first.
pub(crate) fn mark_read(sessions_dir: &Path, session_id: &str, message_id: &str) -> Result<bool> {
    let connection = connection(sessions_dir, session_id)?;
    connection.execute(
        "UPDATE watch_web_queued_prompt SET read_by_agent = 1
         WHERE session_id = ?1 AND message_id = ?2 AND hold_state IS NOT 'cancelled'",
        params![session_id, message_id],
    )?;
    // A cancelled message never leaves that state, so this check cannot race a cancel.
    let cancelled: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM watch_web_queued_prompt
         WHERE session_id = ?1 AND message_id = ?2 AND hold_state = 'cancelled')",
        params![session_id, message_id],
        |row| row.get(0),
    )?;
    Ok(!cancelled)
}

/// Asks the hooks of the unread messages sent after a refused one to send them again, recording
/// the `prompt_id` it was refused under.
pub(crate) fn request_resend(
    sessions_dir: &Path,
    session_id: &str,
    refused_message_id: &str,
    prompt_id: &str,
) -> Result<()> {
    // Not the earlier ones: one that was itself sent again would be sent twice, out of order.
    connection(sessions_dir, session_id)?.execute(
        "UPDATE watch_web_queued_prompt SET resend_after_prompt_id = ?3
         WHERE session_id = ?1 AND read_by_agent = 0 AND resolved = 0
             AND (hold_state IS NULL OR hold_state = 'delivering')
             AND sent_at > (SELECT sent_at FROM watch_web_queued_prompt
                            WHERE session_id = ?1 AND message_id = ?2)",
        params![session_id, refused_message_id, prompt_id],
    )?;
    Ok(())
}

/// Takes the request to send a message again, so that it is sent only once. `None` when there is
/// none, or when the message was cancelled.
pub(crate) fn take_resend_request(
    sessions_dir: &Path,
    session_id: &str,
    message_id: &str,
) -> Result<Option<String>> {
    let connection = connection(sessions_dir, session_id)?;
    let request = connection
        .query_row(
            "SELECT resend_after_prompt_id FROM watch_web_queued_prompt
             WHERE session_id = ?1 AND message_id = ?2 AND hold_state IS NOT 'cancelled'",
            params![session_id, message_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten();
    if request.is_some() {
        connection.execute(
            "UPDATE watch_web_queued_prompt SET resend_after_prompt_id = NULL
             WHERE session_id = ?1 AND message_id = ?2",
            params![session_id, message_id],
        )?;
    }
    Ok(request)
}

/// Records on a cancelled message that the hook refused it.
pub(crate) fn record_refusal(
    sessions_dir: &Path,
    session_id: &str,
    message_id: &str,
    prompt_id: &str,
    refused_at: DateTime<Utc>,
) -> Result<()> {
    connection(sessions_dir, session_id)?.execute(
        "UPDATE watch_web_queued_prompt SET refused_at = ?3, refused_prompt_id = ?4
         WHERE session_id = ?1 AND message_id = ?2",
        params![session_id, message_id, refused_at.to_rfc3339(), prompt_id],
    )?;
    Ok(())
}

/// Records that a prompt of the session passed the hook, and takes every refusal recorded before
/// it: when, and under which `prompt_id`.
pub(crate) fn record_passed_prompt(
    sessions_dir: &Path,
    session_id: &str,
    passed_at: DateTime<Utc>,
) -> Result<Vec<(DateTime<Utc>, String)>> {
    let connection = connection(sessions_dir, session_id)?;
    connection.execute(
        "INSERT INTO watch_web_passed_prompt (session_id, passed_at) VALUES (?1, ?2)
         ON CONFLICT (session_id) DO UPDATE SET passed_at = excluded.passed_at",
        params![session_id, passed_at.to_rfc3339()],
    )?;
    let refusals = connection
        .prepare(
            "SELECT refused_at, refused_prompt_id FROM watch_web_queued_prompt
             WHERE session_id = ?1 AND refused_at IS NOT NULL",
        )?
        .query_map([session_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !refusals.is_empty() {
        connection.execute(
            "UPDATE watch_web_queued_prompt SET refused_at = NULL, refused_prompt_id = NULL
             WHERE session_id = ?1",
            [session_id],
        )?;
    }
    refusals
        .into_iter()
        .map(|(at, prompt_id)| {
            let at = DateTime::parse_from_rfc3339(&at)?.with_timezone(&Utc);
            Ok((at, prompt_id))
        })
        .collect()
}

/// When a prompt of the session last passed the hook. Unlike `Session::last_prompted_at`, this
/// counts notifications from other sessions too, and message delivery does not rewrite it.
pub(crate) fn last_passed_prompt_at(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Option<DateTime<Utc>>> {
    connection(sessions_dir, session_id)?
        .query_row(
            "SELECT passed_at FROM watch_web_passed_prompt WHERE session_id = ?1",
            [session_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|at| Ok(DateTime::parse_from_rfc3339(&at)?.with_timezone(&Utc)))
        .transpose()
}

/// Marks every held message undelivered, for a session that will not become idle again.
pub(crate) fn give_up(sessions_dir: &Path, session_id: &str) -> Result<()> {
    let mut connection = connection(sessions_dir, session_id)?;
    write_shown(&mut connection, session_id, |connection| {
        connection.execute(
            "UPDATE watch_web_queued_prompt SET hold_state = 'undelivered', awaiting_turn = 0
             WHERE session_id = ?1 AND hold_state = 'held'",
            [session_id],
        )
    })?;
    Ok(())
}

/// Keeps a sent message whose delivery failed, so that it can be sent again or discarded.
pub(crate) fn mark_undelivered(sessions_dir: &Path, session_id: &str, id: i64) -> Result<()> {
    let mut connection = connection(sessions_dir, session_id)?;
    write_shown(&mut connection, session_id, |connection| {
        connection.execute(
            "UPDATE watch_web_queued_prompt SET hold_state = 'undelivered'
             WHERE session_id = ?1 AND id = ?2 AND hold_state IS NULL",
            params![session_id, id],
        )
    })?;
    Ok(())
}

/// Sessions with a message still to deliver or to settle.
pub(crate) fn pending_session_ids(sessions_dir: &Path) -> Result<Vec<String>> {
    if !sessions_dir.exists() {
        return Ok(Vec::new());
    }
    let connection = open_connection(sessions_dir)?;
    pending_session_ids_from_connection(&connection)
}

pub(super) fn pending_session_ids_from_connection(
    connection: &rusqlite::Connection,
) -> Result<Vec<String>> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT session_id FROM watch_web_queued_prompt
         WHERE hold_state IN ('held', 'delivering')",
    )?;
    let rows = statement.query_map([], |row| row.get(0))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

/// A message handed to an agent that has been neither read nor settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnreadPrompt {
    pub(crate) session_id: String,
    pub(crate) id: i64,
    pub(crate) message_id: String,
}

/// The unread messages that the conversation shows as queued. Launch prompts are left out,
/// because their agent may still be starting.
pub(crate) fn unread(sessions_dir: &Path) -> Result<Vec<UnreadPrompt>> {
    if !sessions_dir.exists() {
        return Ok(Vec::new());
    }
    let connection = open_connection(sessions_dir)?;
    let mut statement = connection.prepare(
        "SELECT session_id, id, message_id FROM watch_web_queued_prompt
         WHERE resolved = 0 AND hold_state IS NULL AND read_by_agent = 0
             AND action_event_kind IS NULL AND message_id IS NOT NULL
             AND message_id NOT LIKE 'watch-web-launch:%'
         ORDER BY session_id, id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(UnreadPrompt {
            session_id: row.get(0)?,
            id: row.get(1)?,
            message_id: row.get(2)?,
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

/// Deletes the message that `message_id` was sending again, so that only one of the two is left.
pub(crate) fn delete_resend_source(
    sessions_dir: &Path,
    session_id: &str,
    message_id: &str,
) -> Result<()> {
    let mut connection = connection(sessions_dir, session_id)?;
    write_shown(&mut connection, session_id, |connection| {
        connection.execute(
            "DELETE FROM watch_web_queued_prompt
             WHERE session_id = ?1 AND resend_message_id = ?2",
            params![session_id, message_id],
        )
    })?;
    Ok(())
}

/// Runs a write to what the conversation shows of the queued prompts. When it changed a row,
/// bumps the session revision, which makes other screens refetch the conversation.
pub(super) fn write_shown(
    connection: &mut Connection,
    session_id: &str,
    write: impl FnOnce(&Connection) -> rusqlite::Result<usize>,
) -> Result<usize> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = write(&transaction)?;
    if changed > 0 {
        super::bump_session_revision_if_present(&transaction, session_id)?;
    }
    transaction.commit()?;
    Ok(changed)
}

/// Whether held messages wait for a turn to run: one was just delivered, or the turn failed.
pub(crate) fn awaiting_turn(sessions_dir: &Path, session_id: &str) -> Result<bool> {
    awaiting_turn_from_connection(&connection(sessions_dir, session_id)?, session_id)
}

pub(super) fn awaiting_turn_from_connection(
    connection: &Connection,
    session_id: &str,
) -> Result<bool> {
    validate_session_id(session_id)?;
    Ok(connection.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM watch_web_queued_prompt
             WHERE session_id = ?1 AND awaiting_turn = 1
         )",
        [session_id],
        |row| row.get(0),
    )?)
}

/// Held while delivering, across processes, so a `delivering` row seen under it is abandoned.
pub(crate) fn lock_delivery(sessions_dir: &Path, session_id: &str) -> Result<LockedFile> {
    validate_session_id(session_id)?;
    lock_resolution_file(sessions_dir, "watch-web-held-delivery-locks", session_id)
}

fn connection(sessions_dir: &Path, session_id: &str) -> Result<Connection> {
    validate_session_id(session_id)?;
    open_connection(sessions_dir)
}
