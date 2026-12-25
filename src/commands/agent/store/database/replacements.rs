use std::collections::HashSet;
use std::path::Path;

use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::{
    decode_session, increment_revision, open_connection, validate_session_id, write_session,
};
use crate::commands::agent::types::{Session, SessionStatus};

pub(crate) fn save_rewind_sessions(
    sessions_dir: &Path,
    previous: &Session,
    forked: &Session,
) -> Result<()> {
    ensure!(
        previous.session_id != forked.session_id,
        "rewound session ID must differ from the original"
    );
    ensure!(
        previous.status == SessionStatus::Ended,
        "rewound session must be marked ended"
    );
    ensure!(
        previous.ancestor_session_ids == forked.ancestor_session_ids,
        "rewound session must preserve the original ancestors"
    );
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Before ending the original session, which would give up on its held messages.
    transaction.execute(
        "UPDATE watch_web_queued_prompt SET session_id = ?2
         WHERE session_id = ?1 AND hold_state = 'held'",
        params![previous.session_id, forked.session_id],
    )?;
    // The fork's transcript can still hold what is left of a cancelled message.
    transaction.execute(
        "INSERT INTO watch_web_queued_prompt
             (session_id, message_id, content, attachments, sent_at, hold_state, resolved)
         SELECT ?2, message_id, content, attachments, sent_at, hold_state, resolved
         FROM watch_web_queued_prompt
         WHERE session_id = ?1 AND hold_state = 'cancelled'",
        params![previous.session_id, forked.session_id],
    )?;
    let previous_revision = write_session(&transaction, previous)?;
    write_session(&transaction, forked)?;
    transaction.execute(
        "INSERT INTO session_replacement (session_id, replaced_by_session_id)
         VALUES (?1, ?2)
         ON CONFLICT(session_id) DO UPDATE SET
             replaced_by_session_id = excluded.replaced_by_session_id",
        params![previous.session_id, forked.session_id],
    )?;

    let descendants = {
        let mut statement = transaction.prepare("SELECT session_id, data FROM sessions")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (session_id, data) in descendants {
        if session_id == previous.session_id || session_id == forked.session_id {
            continue;
        }
        let Some(mut descendant) = decode_session(&session_id, &data) else {
            continue;
        };
        let mut changed = false;
        for ancestor_id in &mut descendant.ancestor_session_ids {
            if ancestor_id == &previous.session_id {
                *ancestor_id = forked.session_id.clone();
                changed = true;
            }
        }
        if changed {
            write_session(&transaction, &descendant)?;
        }
    }

    transaction.execute(
        "INSERT INTO watch_web_session_state
            (session_id, is_today, primary_task_id, watch_web_user_marker, blocker_later_disabled, until_done_task_id, until_done_targets, until_done_message_id, until_done_message_sent_at, latest_model_update, until_done_registered_at)
         SELECT ?2, is_today, primary_task_id, watch_web_user_marker, blocker_later_disabled, until_done_task_id, until_done_targets, until_done_message_id, until_done_message_sent_at, latest_model_update, until_done_registered_at
         FROM watch_web_session_state WHERE session_id = ?1
         ON CONFLICT(session_id) DO UPDATE SET
             is_today = excluded.is_today,
             primary_task_id = excluded.primary_task_id,
             watch_web_user_marker = excluded.watch_web_user_marker,
             blocker_later_disabled = excluded.blocker_later_disabled,
             until_done_task_id = excluded.until_done_task_id,
             until_done_targets = excluded.until_done_targets,
             until_done_message_id = excluded.until_done_message_id,
             until_done_message_sent_at = excluded.until_done_message_sent_at,
             latest_model_update = excluded.latest_model_update,
             until_done_registered_at = excluded.until_done_registered_at",
        params![previous.session_id, forked.session_id],
    )?;
    let forked_revision = increment_revision(&transaction)?;
    transaction.execute(
        "UPDATE sessions SET rev = ?1 WHERE session_id = ?2",
        params![forked_revision, forked.session_id],
    )?;
    ensure!(
        previous_revision < forked_revision,
        "rewind session revisions are not increasing"
    );
    transaction.commit()?;
    Ok(())
}

pub(crate) fn all_unreplaced_sessions(sessions_dir: &Path) -> Result<Vec<Session>> {
    if !sessions_dir.exists() {
        return Ok(Vec::new());
    }
    let connection = open_connection(sessions_dir)?;
    all_unreplaced_sessions_from_connection(&connection)
}

pub(crate) fn all_unreplaced_sessions_from_connection(
    connection: &Connection,
) -> Result<Vec<Session>> {
    let mut statement = connection.prepare(
        "SELECT sessions.session_id, sessions.data
         FROM sessions
         WHERE NOT EXISTS (
             SELECT 1 FROM session_replacement
             WHERE session_replacement.session_id = sessions.session_id
         )",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut sessions = Vec::new();
    for row in rows {
        let (session_id, data) = row?;
        if let Some(session) = decode_session(&session_id, &data) {
            sessions.push(session);
        }
    }
    Ok(sessions)
}

pub(crate) fn sessions_with_web_ui_registrations_from_connection(
    connection: &Connection,
) -> Result<Vec<Session>> {
    let mut statement = connection.prepare(
        "SELECT sessions.session_id, sessions.data
         FROM sessions
         WHERE NOT EXISTS (
             SELECT 1 FROM session_replacement
             WHERE session_replacement.session_id = sessions.session_id
         )
         -- Mirror Session::is_living, and reject empty web_uis before decoding.
         AND CASE WHEN json_valid(sessions.data) THEN (
             json_extract(sessions.data, '$.status') != 'ended'
             AND json_extract(sessions.data, '$.archived_at') IS NULL
             AND json_type(sessions.data, '$.web_uis') = 'array'
             AND json_array_length(sessions.data, '$.web_uis') > 0
         ) ELSE 1 END",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut sessions = Vec::new();
    for row in rows {
        let (session_id, data) = row?;
        if let Some(session) = decode_session(&session_id, &data) {
            sessions.push(session);
        }
    }
    Ok(sessions)
}

pub(crate) fn resolve_current_session_id(sessions_dir: &Path, session_id: &str) -> Result<String> {
    validate_session_id(session_id)?;
    let connection = open_connection(sessions_dir)?;
    let mut current = session_id.to_string();
    let mut visited = HashSet::new();
    loop {
        ensure!(
            visited.insert(current.clone()),
            "session replacement cycle includes {current}"
        );
        let replacement = connection
            .query_row(
                "SELECT replaced_by_session_id FROM session_replacement WHERE session_id = ?1",
                [&current],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let Some(replacement) = replacement else {
            return Ok(current);
        };
        validate_session_id(&replacement)?;
        current = replacement;
    }
}
