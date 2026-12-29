use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params, params_from_iter};

use super::super::{increment_revision, open_connection};
use super::{
    WatchWebUntilDoneOutcome, WatchWebUntilDoneResult,
    clear_watch_web_until_done_wait_in_transaction,
};

pub(crate) fn finish_watch_web_until_done(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    expected_targets: Option<&[String]>,
    result: Option<&WatchWebUntilDoneResult>,
    needs_action: bool,
) -> Result<bool> {
    super::super::validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(false);
    }
    let result_targets = result
        .map(|result| serde_json::to_string(&result.targets))
        .transpose()?;
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let session_exists = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE session_id = ?1)",
        [session_id],
        |row| row.get::<_, bool>(0),
    )?;
    if !session_exists {
        transaction.rollback()?;
        return Ok(false);
    }

    let cleared = match expected_targets {
        Some(targets) => {
            clear_watch_web_until_done_wait_in_transaction(
                &transaction,
                session_id,
                Some((task_id, targets)),
            )? > 0
        }
        None => {
            let has_until_done_wait = transaction.query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM watch_web_session_state
                    WHERE session_id = ?1
                      AND (until_done_task_id IS NOT NULL OR until_done_targets IS NOT NULL)
                )",
                [session_id],
                |row| row.get::<_, bool>(0),
            )?;
            if has_until_done_wait {
                false
            } else {
                transaction.execute(
                    "UPDATE watch_web_session_state
                     SET later_until = NULL, activity_snapshot = NULL, until_activity = 0,
                         until_done_message_id = NULL, until_done_message_sent_at = NULL
                     WHERE session_id = ?1",
                    [session_id],
                )?;
                true
            }
        }
    };
    if !cleared {
        if result.is_some_and(|result| result.outcome == WatchWebUntilDoneOutcome::Resumed) {
            insert_until_done_result(&transaction, session_id, result, result_targets)?;
            let revision = increment_revision(&transaction)?;
            let updated = transaction.execute(
                "UPDATE sessions SET rev = ?1 WHERE session_id = ?2",
                params![revision, session_id],
            )?;
            if updated != 1 {
                anyhow::bail!(
                    "session {session_id} disappeared while recording its until-done result"
                );
            }
            transaction.commit()?;
            return Ok(true);
        }
        transaction.rollback()?;
        return Ok(false);
    }

    insert_until_done_result(&transaction, session_id, result, result_targets)?;
    if needs_action {
        transaction.execute(
            "INSERT INTO watch_web_until_done_needs_action (session_id, task_id)
             VALUES (?1, ?2)
             ON CONFLICT(session_id) DO UPDATE SET task_id = excluded.task_id",
            params![session_id, task_id],
        )?;
    } else {
        transaction.execute(
            "DELETE FROM watch_web_until_done_needs_action WHERE session_id = ?1",
            [session_id],
        )?;
    }
    let revision = increment_revision(&transaction)?;
    let session_updated = transaction.execute(
        "UPDATE sessions SET rev = ?1 WHERE session_id = ?2",
        params![revision, session_id],
    )?;
    if session_updated != 1 {
        anyhow::bail!("session {session_id} disappeared while completing its until-done wait");
    }
    transaction.commit()?;
    Ok(true)
}

fn insert_until_done_result(
    transaction: &rusqlite::Transaction<'_>,
    session_id: &str,
    result: Option<&WatchWebUntilDoneResult>,
    targets: Option<String>,
) -> Result<()> {
    if let (Some(result), Some(targets)) = (result, targets) {
        transaction.execute(
            "INSERT INTO watch_web_until_done_result
                (session_id, task_id, outcome, targets, occurred_at, reason)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                session_id,
                result.task_id,
                outcome_db_value(result.outcome),
                targets,
                result.occurred_at.to_rfc3339(),
                result.reason,
            ],
        )?;
    }
    Ok(())
}

pub(crate) fn watch_web_until_done_results(
    sessions_dir: &Path,
    session_ids: &[String],
) -> Result<Vec<(String, WatchWebUntilDoneResult)>> {
    watch_web_until_done_results_with_latest_only(sessions_dir, session_ids, false)
}

pub(crate) fn watch_web_latest_until_done_results(
    sessions_dir: &Path,
    session_ids: &[String],
) -> Result<Vec<(String, WatchWebUntilDoneResult)>> {
    watch_web_until_done_results_with_latest_only(sessions_dir, session_ids, true)
}

fn watch_web_until_done_results_with_latest_only(
    sessions_dir: &Path,
    session_ids: &[String],
    latest_only: bool,
) -> Result<Vec<(String, WatchWebUntilDoneResult)>> {
    if session_ids.is_empty() || !sessions_dir.exists() {
        return Ok(Vec::new());
    }
    let connection = open_connection(sessions_dir)?;
    watch_web_until_done_results_with_latest_only_from_connection(
        &connection,
        session_ids,
        latest_only,
    )
}

pub(in crate::commands::agent::store::database) fn watch_web_until_done_results_with_latest_only_from_connection(
    connection: &Connection,
    session_ids: &[String],
    latest_only: bool,
) -> Result<Vec<(String, WatchWebUntilDoneResult)>> {
    if session_ids.is_empty() {
        return Ok(Vec::new());
    }
    const SESSION_ID_BATCH_SIZE: usize = 500;
    let session_ids = session_ids
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let mut rows = Vec::new();
    for session_id_batch in session_ids.chunks(SESSION_ID_BATCH_SIZE) {
        let placeholders = (1..=session_id_batch.len())
            .map(|index| format!("?{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let latest_clause = if latest_only {
            "AND id = (
                SELECT MAX(latest.id) FROM watch_web_until_done_result AS latest
                WHERE latest.session_id = watch_web_until_done_result.session_id
            )"
        } else {
            ""
        };
        let query = format!(
            "SELECT id, session_id, task_id, outcome, targets, occurred_at, reason
             FROM watch_web_until_done_result
             WHERE session_id IN ({placeholders}) {latest_clause}
             ORDER BY id",
        );
        let mut statement = connection.prepare(&query)?;
        rows.extend(
            statement
                .query_map(params_from_iter(session_id_batch.iter()), |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, Option<String>>(6)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        );
    }
    rows.sort_by_key(|(id, ..)| *id);
    rows.into_iter()
        .map(
            |(_, session_id, task_id, outcome, targets, occurred_at, reason)| {
                Ok((
                    session_id,
                    WatchWebUntilDoneResult {
                        outcome: outcome_from_db_value(&outcome)?,
                        task_id,
                        targets: serde_json::from_str(&targets)?,
                        occurred_at: DateTime::parse_from_rfc3339(&occurred_at)?
                            .with_timezone(&Utc),
                        reason,
                    },
                ))
            },
        )
        .collect()
}

pub(crate) fn set_watch_web_until_done_needs_action(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    needs_action: bool,
) -> Result<bool> {
    if !sessions_dir.exists() {
        return Ok(false);
    }
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let exists = transaction
        .query_row(
            "SELECT 1 FROM sessions WHERE session_id = ?1",
            [session_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if !exists {
        transaction.rollback()?;
        return Ok(false);
    }
    let changed = if needs_action {
        transaction.execute(
            "INSERT INTO watch_web_until_done_needs_action (session_id, task_id)
             VALUES (?1, ?2)
             ON CONFLICT(session_id) DO UPDATE SET task_id = excluded.task_id
             WHERE watch_web_until_done_needs_action.task_id != excluded.task_id",
            params![session_id, task_id],
        )?
    } else {
        transaction.execute(
            "DELETE FROM watch_web_until_done_needs_action WHERE session_id = ?1",
            [session_id],
        )?
    };
    if changed > 0 {
        increment_revision(&transaction)?;
    }
    transaction.commit()?;
    Ok(true)
}

pub(crate) fn watch_web_until_done_needs_action(
    sessions_dir: &Path,
    session_ids: &[String],
) -> Result<Vec<String>> {
    if session_ids.is_empty() || !sessions_dir.exists() {
        return Ok(Vec::new());
    }
    let connection = open_connection(sessions_dir)?;
    watch_web_until_done_needs_action_from_connection(&connection, session_ids)
}

pub(in crate::commands::agent::store::database) fn watch_web_until_done_needs_action_from_connection(
    connection: &Connection,
    session_ids: &[String],
) -> Result<Vec<String>> {
    if session_ids.is_empty() {
        return Ok(Vec::new());
    }
    const SESSION_ID_BATCH_SIZE: usize = 500;
    let session_ids = session_ids
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let mut found = Vec::new();
    for session_id_batch in session_ids.chunks(SESSION_ID_BATCH_SIZE) {
        let placeholders = (1..=session_id_batch.len())
            .map(|index| format!("?{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let query = format!(
            "SELECT session_id FROM watch_web_until_done_needs_action
             WHERE session_id IN ({placeholders})
             ORDER BY session_id",
        );
        let mut statement = connection.prepare(&query)?;
        found.extend(
            statement
                .query_map(params_from_iter(session_id_batch.iter()), |row| {
                    row.get::<_, String>(0)
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        );
    }
    found.sort();
    Ok(found)
}

fn outcome_db_value(outcome: WatchWebUntilDoneOutcome) -> &'static str {
    match outcome {
        WatchWebUntilDoneOutcome::Resumed => "resumed",
        WatchWebUntilDoneOutcome::Failed => "failed",
    }
}

fn outcome_from_db_value(value: &str) -> Result<WatchWebUntilDoneOutcome> {
    match value {
        "resumed" => Ok(WatchWebUntilDoneOutcome::Resumed),
        "failed" => Ok(WatchWebUntilDoneOutcome::Failed),
        _ => anyhow::bail!("unknown until-done outcome: {value}"),
    }
}
