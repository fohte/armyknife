use std::path::Path;

use anyhow::{Result, ensure};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::{increment_revision, open_connection};

mod compaction;
mod latest_model_update;
mod restart_when_idle;
pub(super) use compaction::{
    clear_watch_web_compaction_in_transaction, compaction_estimate_seconds_from_connection,
    complete_watch_web_compaction_in_transaction, start_watch_web_compaction_in_transaction,
};
pub(crate) use latest_model_update::{
    has_latest_model_update, mark_latest_model_update_resumed, request_latest_model_update,
};
pub(crate) use restart_when_idle::{
    cancel_watch_web_restart_when_idle, pending_watch_web_restart_when_idle_session_ids,
    set_watch_web_restart_when_idle, watch_web_restart_when_idle,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WatchWebSessionState {
    pub(crate) session_id: String,
    pub(crate) later_until: Option<DateTime<Utc>>,
    pub(crate) activity_snapshot: Option<DateTime<Utc>>,
    pub(crate) until_activity: bool,
    pub(crate) blocker_later_disabled: bool,
    pub(crate) until_done_task_id: Option<String>,
    pub(crate) until_done_targets: Option<Vec<String>>,
    /// `None` without a wait, and on a wait saved before this was recorded.
    pub(crate) until_done_registered_at: Option<DateTime<Utc>>,
    pub(crate) is_today: bool,
    pub(crate) is_compacting: bool,
    pub(crate) compacting_started_at: Option<DateTime<Utc>>,
    pub(crate) compaction_estimate_seconds: Option<u64>,
    pub(crate) restart_when_idle: bool,
    pub(crate) primary_task_id: Option<String>,
}

pub(in crate::commands::agent::store) fn watch_web_session_states(
    sessions_dir: &Path,
) -> Result<Vec<WatchWebSessionState>> {
    if !sessions_dir.exists() {
        return Ok(Vec::new());
    }
    let connection = open_connection(sessions_dir)?;
    watch_web_session_states_from_connection(&connection)
}

pub(in crate::commands::agent::store) fn watch_web_session_state(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Option<WatchWebSessionState>> {
    super::validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(None);
    }
    let connection = open_connection(sessions_dir)?;
    let state = connection
        .query_row(
            "SELECT session_id, later_until, activity_snapshot, until_activity, is_today, is_compacting,
                    compacting_started_at,
                    primary_task_id, blocker_later_disabled, until_done_task_id, until_done_targets,
                    restart_when_idle, until_done_registered_at
             FROM watch_web_session_state WHERE session_id = ?1",
            [session_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, bool>(3)?,
                    row.get::<_, bool>(4)?,
                    row.get::<_, Option<bool>>(5)?.unwrap_or(false),
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, bool>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                    row.get::<_, bool>(11)?,
                    row.get::<_, Option<String>>(12)?,
                ))
            },
        )
        .optional()?;
    state
        .map(
            |(
                session_id,
                later_until,
                activity_snapshot,
                until_activity,
                is_today,
                is_compacting,
                compacting_started_at,
                primary_task_id,
                blocker_later_disabled,
                until_done_task_id,
                until_done_targets,
                restart_when_idle,
                until_done_registered_at,
            )| {
                Ok(WatchWebSessionState {
                    session_id,
                    later_until: parse_timestamp(later_until)?,
                    activity_snapshot: parse_timestamp(activity_snapshot)?,
                    until_activity,
                    blocker_later_disabled,
                    until_done_task_id,
                    until_done_targets: until_done_targets
                        .map(|targets| serde_json::from_str(&targets))
                        .transpose()?,
                    until_done_registered_at: parse_timestamp(until_done_registered_at)?,
                    is_today,
                    is_compacting,
                    compaction_estimate_seconds: if compacting_started_at.is_some() {
                        compaction_estimate_seconds_from_connection(&connection)?
                    } else {
                        None
                    },
                    compacting_started_at: parse_timestamp(compacting_started_at)?,
                    restart_when_idle,
                    primary_task_id,
                })
            },
        )
        .transpose()
}

pub(super) fn watch_web_session_states_from_connection(
    connection: &Connection,
) -> Result<Vec<WatchWebSessionState>> {
    let mut statement = connection.prepare(
        "SELECT session_id, later_until, activity_snapshot, until_activity, is_today, is_compacting,
                compacting_started_at,
                primary_task_id, blocker_later_disabled, until_done_task_id, until_done_targets,
                restart_when_idle, until_done_registered_at
         FROM watch_web_session_state",
    )?;
    let rows = statement.query_map([], |row| {
        let later_until: Option<String> = row.get(1)?;
        let activity_snapshot: Option<String> = row.get(2)?;
        Ok((
            row.get::<_, String>(0)?,
            later_until,
            activity_snapshot,
            row.get::<_, bool>(3)?,
            row.get::<_, bool>(4)?,
            row.get::<_, Option<bool>>(5)?.unwrap_or(false),
            row.get::<_, Option<String>>(6)?,
            row.get::<_, Option<String>>(7)?,
            row.get::<_, bool>(8)?,
            row.get::<_, Option<String>>(9)?,
            row.get::<_, Option<String>>(10)?,
            row.get::<_, bool>(11)?,
            row.get::<_, Option<String>>(12)?,
        ))
    })?;
    rows.map(|row| {
        let (
            session_id,
            later_until,
            activity_snapshot,
            until_activity,
            is_today,
            is_compacting,
            compacting_started_at,
            primary_task_id,
            blocker_later_disabled,
            until_done_task_id,
            until_done_targets,
            restart_when_idle,
            until_done_registered_at,
        ) = row?;
        Ok(WatchWebSessionState {
            session_id,
            later_until: parse_timestamp(later_until)?,
            activity_snapshot: parse_timestamp(activity_snapshot)?,
            until_activity,
            blocker_later_disabled,
            until_done_task_id,
            until_done_targets: until_done_targets
                .map(|targets| serde_json::from_str(&targets))
                .transpose()?,
            until_done_registered_at: parse_timestamp(until_done_registered_at)?,
            is_today,
            is_compacting,
            compacting_started_at: parse_timestamp(compacting_started_at)?,
            compaction_estimate_seconds: None,
            restart_when_idle,
            primary_task_id,
        })
    })
    .collect::<Result<Vec<_>>>()?;
    let compaction_estimate_seconds = if states
        .iter()
        .any(|state| state.compacting_started_at.is_some())
    {
        compaction_estimate_seconds_from_connection(connection)?
    } else {
        None
    };
    for state in &mut states {
        if state.compacting_started_at.is_some() {
            state.compaction_estimate_seconds = compaction_estimate_seconds;
        }
    }
    Ok(states)
}

pub(crate) fn set_watch_web_compacting(
    sessions_dir: &Path,
    session_id: &str,
    is_compacting: bool,
) -> Result<bool> {
    super::validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(false);
    }

    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !set_watch_web_compacting_in_transaction(&transaction, session_id, is_compacting)? {
        transaction.rollback()?;
        return Ok(false);
    }

    let revision = super::increment_revision(&transaction)?;
    let changed = transaction.execute(
        "UPDATE sessions SET rev = ?1 WHERE session_id = ?2",
        params![revision, session_id],
    )?;
    ensure!(
        changed == 1,
        "session {session_id} disappeared during state update"
    );
    transaction.commit()?;
    Ok(true)
}

pub(in crate::commands::agent::store) fn watch_web_session_start_generation(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<i64> {
    super::validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(0);
    }

    let connection = open_connection(sessions_dir)?;
    watch_web_session_start_generation_in_transaction(&connection, session_id)
}

pub(super) fn watch_web_session_start_generation_in_transaction(
    connection: &Connection,
    session_id: &str,
) -> Result<i64> {
    connection
        .query_row(
            "SELECT generation FROM watch_web_session_start WHERE session_id = ?1",
            [session_id],
            |row| row.get(0),
        )
        .optional()
        .map(|generation| generation.unwrap_or_default())
        .map_err(Into::into)
}

pub(super) fn record_watch_web_session_start_in_transaction(
    connection: &Connection,
    session_id: &str,
    clear_until_done_needs_action: bool,
) -> Result<()> {
    connection.execute(
        "INSERT INTO watch_web_session_start (session_id, generation)
         VALUES (?1, 1)
         ON CONFLICT(session_id) DO UPDATE SET generation = generation + 1",
        [session_id],
    )?;
    if clear_until_done_needs_action {
        clear_watch_web_until_done_needs_action_in_transaction(connection, session_id)?;
    }
    Ok(())
}

pub(super) fn clear_watch_web_until_done_needs_action_in_transaction(
    connection: &Connection,
    session_id: &str,
) -> Result<()> {
    connection.execute(
        "DELETE FROM watch_web_until_done_needs_action WHERE session_id = ?1",
        [session_id],
    )?;
    Ok(())
}

pub(super) fn set_watch_web_compacting_in_transaction(
    connection: &Connection,
    session_id: &str,
    is_compacting: bool,
) -> Result<bool> {
    if is_compacting {
        start_watch_web_compaction_in_transaction(connection, session_id, Utc::now())
    } else {
        clear_watch_web_compaction_in_transaction(connection, session_id)
    }
}

pub(in crate::commands::agent::store) fn set_watch_web_primary_task(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
) -> Result<bool> {
    update_session_state(sessions_dir, session_id, |transaction| {
        transaction.execute(
            "INSERT INTO watch_web_session_state (session_id, primary_task_id)
             VALUES (?1, ?2)
             ON CONFLICT(session_id) DO UPDATE SET primary_task_id = excluded.primary_task_id",
            params![session_id, task_id],
        )?;
        Ok(())
    })
}

pub(in crate::commands::agent::store) fn set_watch_web_later(
    sessions_dir: &Path,
    session_id: &str,
    later_until: Option<DateTime<Utc>>,
    activity_snapshot: DateTime<Utc>,
    until_activity: bool,
) -> Result<bool> {
    set_watch_web_later_with_blocker_override(
        sessions_dir,
        session_id,
        later_until,
        activity_snapshot,
        until_activity,
        LaterBlockerUpdate {
            clear_blocker_later_disabled: false,
            until_done_task_id: None,
            until_done_targets: None,
            until_done_registered_at: None,
        },
    )
}

pub(in crate::commands::agent::store) fn set_watch_web_later_after_until_done(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    targets: &[String],
    activity_snapshot: DateTime<Utc>,
    registered_at: DateTime<Utc>,
) -> Result<bool> {
    let targets = serde_json::to_string(targets)?;
    set_watch_web_later_with_blocker_override(
        sessions_dir,
        session_id,
        None,
        activity_snapshot,
        false,
        LaterBlockerUpdate {
            clear_blocker_later_disabled: true,
            until_done_task_id: Some(task_id),
            until_done_targets: Some(&targets),
            until_done_registered_at: Some(registered_at),
        },
    )
}

pub(in crate::commands::agent::store) fn restore_watch_web_later(
    sessions_dir: &Path,
    session_id: &str,
    previous: Option<&WatchWebSessionState>,
) -> Result<bool> {
    let later_until = previous.and_then(|state| state.later_until.map(|value| value.to_rfc3339()));
    let activity_snapshot =
        previous.and_then(|state| state.activity_snapshot.map(|value| value.to_rfc3339()));
    let until_activity = previous.is_some_and(|state| state.until_activity);
    let blocker_later_disabled = previous.is_some_and(|state| state.blocker_later_disabled);
    let until_done_task_id = previous.and_then(|state| state.until_done_task_id.clone());
    let until_done_targets = previous
        .and_then(|state| state.until_done_targets.as_ref())
        .map(serde_json::to_string)
        .transpose()?;
    let until_done_registered_at = previous.and_then(|state| {
        state
            .until_done_registered_at
            .map(|value| value.to_rfc3339())
    });
    update_session_state(sessions_dir, session_id, |transaction| {
        transaction.execute(
            "INSERT INTO watch_web_session_state
                (session_id, later_until, activity_snapshot, until_activity, blocker_later_disabled, until_done_task_id, until_done_targets, until_done_registered_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(session_id) DO UPDATE SET
                later_until = excluded.later_until,
                activity_snapshot = excluded.activity_snapshot,
                until_activity = excluded.until_activity,
                blocker_later_disabled = excluded.blocker_later_disabled,
                until_done_task_id = excluded.until_done_task_id,
                until_done_targets = excluded.until_done_targets,
                until_done_registered_at = excluded.until_done_registered_at",
            params![
                session_id,
                later_until,
                activity_snapshot,
                until_activity,
                blocker_later_disabled,
                until_done_task_id,
                until_done_targets,
                until_done_registered_at,
            ],
        )?;
        Ok(())
    })
}

struct LaterBlockerUpdate<'a> {
    clear_blocker_later_disabled: bool,
    until_done_task_id: Option<&'a str>,
    until_done_targets: Option<&'a str>,
    until_done_registered_at: Option<DateTime<Utc>>,
}

fn set_watch_web_later_with_blocker_override(
    sessions_dir: &Path,
    session_id: &str,
    later_until: Option<DateTime<Utc>>,
    activity_snapshot: DateTime<Utc>,
    until_activity: bool,
    blocker_update: LaterBlockerUpdate<'_>,
) -> Result<bool> {
    update_session_state(sessions_dir, session_id, |transaction| {
        transaction.execute(
            "INSERT INTO watch_web_session_state
                (session_id, later_until, activity_snapshot, until_activity, blocker_later_disabled, until_done_task_id, until_done_targets, until_done_message_id, until_done_registered_at)
             VALUES (?1, ?2, ?3, ?4, 0, ?6, ?7, NULL, ?8)
             ON CONFLICT(session_id) DO UPDATE SET
                later_until = excluded.later_until,
                activity_snapshot = excluded.activity_snapshot,
                until_activity = excluded.until_activity,
                blocker_later_disabled = CASE WHEN ?5 THEN 0 ELSE watch_web_session_state.blocker_later_disabled END,
                until_done_task_id = ?6,
                until_done_targets = ?7,
                until_done_registered_at = ?8,
                until_done_message_id = NULL,
                until_done_message_sent_at = NULL",
            params![
                session_id,
                later_until.map(|value| value.to_rfc3339()),
                activity_snapshot.to_rfc3339(),
                until_activity,
                blocker_update.clear_blocker_later_disabled,
                blocker_update.until_done_task_id,
                blocker_update.until_done_targets,
                blocker_update
                    .until_done_registered_at
                    .map(|value| value.to_rfc3339()),
            ],
        )?;
        Ok(())
    })
}

pub(in crate::commands::agent::store) fn clear_watch_web_later(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<bool> {
    clear_watch_web_later_with_blocker_override(sessions_dir, session_id, false)
}

pub(in crate::commands::agent::store) fn clear_watch_web_later_after_back_now(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<bool> {
    clear_watch_web_later_with_blocker_override(sessions_dir, session_id, true)
}

fn clear_watch_web_later_with_blocker_override(
    sessions_dir: &Path,
    session_id: &str,
    disable_blocker_later: bool,
) -> Result<bool> {
    update_session_state(sessions_dir, session_id, |transaction| {
        transaction.execute(
            "INSERT INTO watch_web_session_state
                (session_id, later_until, activity_snapshot, until_activity, blocker_later_disabled)
             VALUES (?1, NULL, NULL, 0, ?2)
             ON CONFLICT(session_id) DO UPDATE SET
                later_until = NULL,
                activity_snapshot = NULL,
                until_activity = 0,
                until_done_task_id = NULL,
                until_done_targets = NULL,
                until_done_registered_at = NULL,
                until_done_message_id = NULL,
                until_done_message_sent_at = NULL,
                blocker_later_disabled = CASE WHEN ?2 THEN 1 ELSE watch_web_session_state.blocker_later_disabled END",
            params![session_id, disable_blocker_later],
        )?;
        Ok(())
    })
}

#[cfg(test)]
fn clear_watch_web_until_done(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    targets: &[String],
) -> Result<bool> {
    let targets = serde_json::to_string(targets)?;
    update_session_state(sessions_dir, session_id, |transaction| {
        transaction.execute(
            "UPDATE watch_web_session_state
             SET until_done_task_id = NULL, until_done_targets = NULL,
                 until_done_registered_at = NULL,
                 until_done_message_id = NULL, until_done_message_sent_at = NULL
             WHERE session_id = ?1 AND until_done_task_id = ?2 AND until_done_targets = ?3",
            params![session_id, task_id, targets],
        )?;
        Ok(())
    })
}

pub(in crate::commands::agent::store) fn set_watch_web_today(
    sessions_dir: &Path,
    session_id: &str,
    is_today: bool,
) -> Result<bool> {
    update_session_state(sessions_dir, session_id, |transaction| {
        transaction.execute(
            "INSERT INTO watch_web_session_state (session_id, is_today)
             VALUES (?1, ?2)
             ON CONFLICT(session_id) DO UPDATE SET is_today = excluded.is_today",
            params![session_id, is_today],
        )?;
        Ok(())
    })
}

pub(in crate::commands::agent::store) fn watch_web_user_marker(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<Option<String>> {
    super::validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(None);
    }
    let connection = open_connection(sessions_dir)?;
    watch_web_user_marker_from_connection(&connection, session_id)
}

pub(super) fn watch_web_user_marker_from_connection(
    connection: &Connection,
    session_id: &str,
) -> Result<Option<String>> {
    super::validate_session_id(session_id)?;
    connection
        .query_row(
            "SELECT watch_web_user_marker FROM watch_web_session_state WHERE session_id = ?1",
            [session_id],
            |row| row.get(0),
        )
        .optional()
        .map(Option::flatten)
        .map_err(Into::into)
}

pub(super) fn ensure_watch_web_user_marker_in_transaction(
    transaction: &Connection,
    session_id: &str,
) -> Result<String> {
    super::validate_session_id(session_id)?;
    let session_exists: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE session_id = ?1)",
        [session_id],
        |row| row.get(0),
    )?;
    let marker: Option<String> = transaction
        .query_row(
            "SELECT watch_web_user_marker FROM watch_web_session_state WHERE session_id = ?1",
            [session_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    if let Some(marker) = marker {
        return Ok(marker);
    }

    let marker = crate::commands::agent::watch_web_user_marker::generate();
    transaction.execute(
        "INSERT INTO watch_web_session_state (session_id, watch_web_user_marker)
         VALUES (?1, ?2)
         ON CONFLICT(session_id) DO UPDATE SET watch_web_user_marker = excluded.watch_web_user_marker",
        params![session_id, marker],
    )?;
    if session_exists {
        let revision = increment_revision(transaction)?;
        transaction.execute(
            "UPDATE sessions SET rev = ?1 WHERE session_id = ?2",
            params![revision, session_id],
        )?;
    }
    Ok(marker)
}

fn update_session_state(
    sessions_dir: &Path,
    session_id: &str,
    update_state: impl FnOnce(&Connection) -> Result<()>,
) -> Result<bool> {
    super::validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(false);
    }

    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let exists: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE session_id = ?1)",
        [session_id],
        |row| row.get(0),
    )?;
    if !exists {
        transaction.rollback()?;
        return Ok(false);
    }

    update_state(&transaction)?;
    let revision = increment_revision(&transaction)?;
    let changed = transaction.execute(
        "UPDATE sessions SET rev = ?1 WHERE session_id = ?2",
        params![revision, session_id],
    )?;
    ensure!(
        changed == 1,
        "session {session_id} disappeared during state update"
    );
    transaction.commit()?;
    Ok(true)
}

fn parse_timestamp(value: Option<String>) -> Result<Option<DateTime<Utc>>> {
    value
        .map(|value| DateTime::parse_from_rfc3339(&value).map(|value| value.with_timezone(&Utc)))
        .transpose()
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::test_support::{session, temp_dir};
    use super::*;
    use crate::commands::agent::store::database::{save_session, session_store_revision};
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    #[fixture]
    fn saved_session_dir(
        temp_dir: TempDir,
        session: crate::commands::agent::types::Session,
    ) -> TempDir {
        save_session(temp_dir.path(), &session).expect("session should save");
        temp_dir
    }

    #[rstest]
    fn watch_web_session_state_returns_saved_restart_when_idle(
        saved_session_dir: TempDir,
        session: crate::commands::agent::types::Session,
    ) {
        set_watch_web_restart_when_idle(saved_session_dir.path(), &session.session_id, true)
            .expect("restart-when-idle state should save");

        assert_eq!(
            watch_web_session_state(saved_session_dir.path(), &session.session_id)
                .expect("state should load"),
            Some(WatchWebSessionState {
                session_id: session.session_id,
                later_until: None,
                activity_snapshot: None,
                until_activity: false,
                blocker_later_disabled: false,
                until_done_task_id: None,
                until_done_targets: None,
                until_done_registered_at: None,
                is_today: false,
                is_compacting: false,
                compacting_started_at: None,
                compaction_estimate_seconds: None,
                restart_when_idle: true,
                primary_task_id: None,
            }),
        );
    }

    #[rstest]
    fn updating_later_state_and_revision_is_atomic(
        saved_session_dir: TempDir,
        session: crate::commands::agent::types::Session,
    ) {
        let before_revision =
            session_store_revision(saved_session_dir.path()).expect("revision should load");

        let changed = set_watch_web_later(
            saved_session_dir.path(),
            &session.session_id,
            None,
            session.updated_at,
            true,
        )
        .expect("state should update");

        assert_eq!(
            (
                changed,
                session_store_revision(saved_session_dir.path()).expect("revision should load"),
                watch_web_session_states(saved_session_dir.path()).expect("state should load"),
            ),
            (
                true,
                before_revision + 1,
                vec![WatchWebSessionState {
                    session_id: session.session_id,
                    later_until: None,
                    activity_snapshot: Some(session.updated_at),
                    until_activity: true,
                    blocker_later_disabled: false,
                    until_done_task_id: None,
                    until_done_targets: None,
                    until_done_registered_at: None,
                    is_today: false,
                    is_compacting: false,
                    compacting_started_at: None,
                    compaction_estimate_seconds: None,
                    restart_when_idle: false,
                    primary_task_id: None,
                }],
            ),
        );
    }

    #[rstest]
    fn session_start_clears_until_done_needs_action(
        saved_session_dir: TempDir,
        session: crate::commands::agent::types::Session,
    ) {
        let dir = saved_session_dir.path();
        crate::commands::agent::store::set_watch_web_until_done_needs_action_from(
            dir,
            &session.session_id,
            "task-sample",
            true,
        )
        .expect("needs-action state should be saved");
        let lock = super::super::lock_session_for_update(dir, &session.session_id)
            .expect("session lock should open");
        lock.record_watch_web_session_start(true)
            .expect("session start should be recorded");
        lock.save(&session).expect("session should save");

        assert_eq!(
            crate::commands::agent::store::watch_web_until_done_needs_action_from(
                dir,
                std::slice::from_ref(&session.session_id),
            )
            .expect("needs-action state should load"),
            Vec::<String>::new(),
        );
    }

    #[rstest]
    fn regular_later_updates_preserve_blocker_suppression(
        saved_session_dir: TempDir,
        session: crate::commands::agent::types::Session,
    ) {
        let dir = saved_session_dir.path();
        clear_watch_web_later_after_back_now(dir, &session.session_id)
            .expect("back now should suppress blocker later");
        set_watch_web_later(
            dir,
            &session.session_id,
            Some(session.updated_at + chrono::Duration::hours(1)),
            session.updated_at,
            false,
        )
        .expect("a timed later preset should preserve blocker suppression");
        let changed = clear_watch_web_later(dir, &session.session_id)
            .expect("clearing a later deadline should preserve suppression");

        assert_eq!(
            (
                changed,
                watch_web_session_states(dir).expect("state should load"),
            ),
            (
                true,
                vec![WatchWebSessionState {
                    session_id: session.session_id,
                    later_until: None,
                    activity_snapshot: None,
                    until_activity: false,
                    blocker_later_disabled: true,
                    until_done_task_id: None,
                    until_done_targets: None,
                    until_done_registered_at: None,
                    is_today: false,
                    is_compacting: false,
                    compacting_started_at: None,
                    compaction_estimate_seconds: None,
                    restart_when_idle: false,
                    primary_task_id: None,
                }],
            ),
        );
    }

    #[derive(Clone, Copy)]
    enum WaitTransition {
        AnotherLater,
        Clear,
        BackNow,
        Resolved,
    }

    #[rstest]
    #[case::another_later(WaitTransition::AnotherLater, false)]
    #[case::clear(WaitTransition::Clear, false)]
    #[case::back_now(WaitTransition::BackNow, true)]
    #[case::resolved(WaitTransition::Resolved, false)]
    fn later_transitions_release_until_done_targets(
        saved_session_dir: TempDir,
        session: crate::commands::agent::types::Session,
        #[case] transition: WaitTransition,
        #[case] blocker_later_disabled: bool,
    ) {
        let dir = saved_session_dir.path();
        let targets = vec!["https://github.com/sample-org/sample-repo/issues/18".to_string()];
        let later_until = session.updated_at + chrono::Duration::hours(1);
        set_watch_web_later_after_until_done(
            dir,
            &session.session_id,
            "task-primary",
            &targets,
            session.updated_at,
            session.updated_at,
        )
        .expect("until-done wait should save");

        match transition {
            WaitTransition::AnotherLater => {
                set_watch_web_later(
                    dir,
                    &session.session_id,
                    Some(later_until),
                    session.updated_at,
                    false,
                )
                .expect("a timed later preset should replace the until-done wait");
            }
            WaitTransition::Clear => {
                clear_watch_web_later(dir, &session.session_id)
                    .expect("clearing later should clear the until-done wait");
            }
            WaitTransition::BackNow => {
                clear_watch_web_later_after_back_now(dir, &session.session_id)
                    .expect("back now should clear the until-done wait");
            }
            WaitTransition::Resolved => {
                clear_watch_web_until_done(dir, &session.session_id, "task-primary", &targets)
                    .expect("resolved blockers should clear the until-done wait");
            }
        };

        let (expected_later_until, expected_activity_snapshot) = match transition {
            WaitTransition::AnotherLater => (Some(later_until), Some(session.updated_at)),
            WaitTransition::Resolved => (None, Some(session.updated_at)),
            WaitTransition::Clear | WaitTransition::BackNow => (None, None),
        };
        assert_eq!(
            watch_web_session_states(dir).expect("state should load"),
            vec![WatchWebSessionState {
                session_id: session.session_id,
                later_until: expected_later_until,
                activity_snapshot: expected_activity_snapshot,
                until_activity: false,
                blocker_later_disabled,
                until_done_task_id: None,
                until_done_targets: None,
                until_done_registered_at: None,
                is_today: false,
                is_compacting: false,
                compacting_started_at: None,
                compaction_estimate_seconds: None,
                restart_when_idle: false,
                primary_task_id: None,
            }],
        );
    }

    #[rstest]
    fn stale_resolution_does_not_clear_a_newer_until_done_wait(
        saved_session_dir: TempDir,
        session: crate::commands::agent::types::Session,
    ) {
        let dir = saved_session_dir.path();
        let old_targets = vec!["https://github.com/sample-org/sample-repo/issues/18".to_string()];
        let new_targets = vec!["https://github.com/sample-org/sample-repo/pull/27".to_string()];
        set_watch_web_later_after_until_done(
            dir,
            &session.session_id,
            "task-old",
            &old_targets,
            session.updated_at,
            session.updated_at,
        )
        .expect("initial until-done wait should save");
        set_watch_web_later_after_until_done(
            dir,
            &session.session_id,
            "task-new",
            &new_targets,
            session.updated_at,
            session.updated_at + chrono::Duration::minutes(1),
        )
        .expect("newer until-done wait should replace the old wait");

        clear_watch_web_until_done(dir, &session.session_id, "task-old", &old_targets)
            .expect("stale blocker resolution should be ignored");

        assert_eq!(
            watch_web_session_states(dir).expect("state should load"),
            vec![WatchWebSessionState {
                session_id: session.session_id,
                later_until: None,
                activity_snapshot: Some(session.updated_at),
                until_activity: false,
                blocker_later_disabled: false,
                until_done_task_id: Some("task-new".to_string()),
                until_done_targets: Some(new_targets),
                until_done_registered_at: Some(session.updated_at + chrono::Duration::minutes(1)),
                is_today: false,
                is_compacting: false,
                compacting_started_at: None,
                compaction_estimate_seconds: None,
                restart_when_idle: false,
                primary_task_id: None,
            }],
        );
    }

    #[rstest]
    fn completion_keeps_a_replaced_until_done_wait(
        saved_session_dir: TempDir,
        session: crate::commands::agent::types::Session,
    ) {
        let dir = saved_session_dir.path();
        let old_targets = vec!["https://github.com/sample-org/sample-repo/issues/18".to_string()];
        let new_targets = vec!["https://github.com/sample-org/sample-repo/pull/27".to_string()];
        set_watch_web_later_after_until_done(
            dir,
            &session.session_id,
            "task-old",
            &old_targets,
            session.updated_at,
            session.updated_at,
        )
        .expect("initial until-done wait should save");
        set_watch_web_later_after_until_done(
            dir,
            &session.session_id,
            "task-new",
            &new_targets,
            session.updated_at,
            session.updated_at,
        )
        .expect("newer until-done wait should replace the old wait");

        assert_eq!(
            (
                crate::commands::agent::store::finish_watch_web_until_done_from(
                    dir,
                    &session.session_id,
                    "task-old",
                    Some(&old_targets),
                    None,
                    false,
                )
                .expect("completion should check the saved wait"),
                watch_web_session_states(dir)
                    .expect("state should load")
                    .into_iter()
                    .map(|state| (
                        state.later_until,
                        state.activity_snapshot,
                        state.until_done_task_id,
                        state.until_done_targets,
                    ))
                    .collect::<Vec<_>>(),
            ),
            (
                false,
                vec![(
                    None,
                    Some(session.updated_at),
                    Some("task-new".to_owned()),
                    Some(new_targets),
                )],
            ),
        );
    }

    #[rstest]
    fn repeated_compacting_state_refreshes_and_clearing_removes_start_time(
        saved_session_dir: TempDir,
        session: crate::commands::agent::types::Session,
    ) {
        let before_revision =
            session_store_revision(saved_session_dir.path()).expect("revision should load");

        let first = set_watch_web_compacting(saved_session_dir.path(), &session.session_id, true)
            .expect("compacting state should update");
        let repeated =
            set_watch_web_compacting(saved_session_dir.path(), &session.session_id, true)
                .expect("repeated compacting state should succeed");
        let has_start_after_repeat =
            watch_web_session_state(saved_session_dir.path(), &session.session_id)
                .expect("state should load")
                .is_some_and(|state| state.compacting_started_at.is_some());
        let cleared =
            set_watch_web_compacting(saved_session_dir.path(), &session.session_id, false)
                .expect("compacting state should clear");

        assert_eq!(
            (
                first,
                repeated,
                has_start_after_repeat,
                cleared,
                session_store_revision(saved_session_dir.path()).expect("revision should load"),
                watch_web_session_states(saved_session_dir.path())
                    .expect("state should load")
                    .first()
                    .map(|state| (state.is_compacting, state.compacting_started_at.is_some())),
            ),
            (
                true,
                true,
                true,
                true,
                before_revision + 3,
                Some((false, false))
            ),
        );
    }

    #[rstest]
    fn state_update_does_not_create_orphan_rows(temp_dir: TempDir) {
        let changed = set_watch_web_today(temp_dir.path(), "missing-session", true)
            .expect("missing session should be ignored");

        assert_eq!(
            (
                changed,
                watch_web_session_states(temp_dir.path()).expect("state should load")
            ),
            (false, Vec::new()),
        );
    }

    #[rstest]
    fn user_markers_are_stable_and_unique_per_session(
        saved_session_dir: TempDir,
        session: crate::commands::agent::types::Session,
    ) {
        let first = super::super::super::lock_session_for_update(
            saved_session_dir.path(),
            &session.session_id,
        )
        .expect("session lock should open")
        .ensure_watch_web_user_marker()
        .expect("marker should be created");
        let repeated = super::super::super::lock_session_for_update(
            saved_session_dir.path(),
            &session.session_id,
        )
        .expect("session lock should open")
        .ensure_watch_web_user_marker()
        .expect("marker should be reused");
        let mut other_session = session.clone();
        other_session.session_id = "other-state-session".to_string();
        save_session(saved_session_dir.path(), &other_session).expect("second session should save");
        let other = super::super::super::lock_session_for_update(
            saved_session_dir.path(),
            &other_session.session_id,
        )
        .expect("session lock should open")
        .ensure_watch_web_user_marker()
        .expect("second marker should be created");

        assert_eq!(
            (
                repeated,
                watch_web_user_marker(saved_session_dir.path(), &session.session_id)
                    .expect("first marker should load"),
                first != other,
                watch_web_user_marker(saved_session_dir.path(), &other_session.session_id)
                    .expect("second marker should load"),
            ),
            (first.clone(), Some(first), true, Some(other)),
        );
    }

    #[rstest]
    fn user_marker_can_be_committed_before_session_row_exists(temp_dir: TempDir) {
        let session_id = "fixture-session-id";
        let marker = super::super::lock_session_for_update(temp_dir.path(), session_id)
            .expect("session lock should open")
            .ensure_watch_web_user_marker()
            .expect("marker should be created");

        assert_eq!(
            (
                watch_web_user_marker(temp_dir.path(), session_id).expect("marker should load"),
                super::super::load_session(temp_dir.path(), session_id)
                    .expect("session lookup should succeed")
                    .map(|session| session.session_id),
            ),
            (Some(marker), None),
        );
    }
}

#[cfg(test)]
pub(super) mod test_support {
    use crate::commands::agent::types::{Engine, Session, SessionStatus};
    use chrono::{TimeZone, Utc};
    use rstest::fixture;
    use std::path::PathBuf;
    use tempfile::TempDir;

    #[fixture]
    pub(in crate::commands::agent::store::database) fn temp_dir() -> TempDir {
        TempDir::new().expect("temporary directory should be created")
    }

    #[fixture]
    pub(in crate::commands::agent::store::database) fn session() -> Session {
        Session {
            launch_id: None,
            session_id: "state-session".to_string(),
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/workspace/project"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: SessionStatus::Running,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc.timestamp_opt(1_000, 0).unwrap(),
            updated_at: Utc.timestamp_opt(1_000, 0).unwrap(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: None,
            vibe_enabled: false,
            launched_with_vibe: false,
            work_type_pinned: false,
            child_launch: Default::default(),
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: Default::default(),
            pending_agent_task_ids: Default::default(),
            pending_permission_agent_ids: Default::default(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }
}
