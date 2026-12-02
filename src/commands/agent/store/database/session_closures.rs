use std::path::Path;

use anyhow::Result;
use rusqlite::TransactionBehavior;

use super::{open_connection, validate_session_id};

pub(crate) fn mark_session_closed(sessions_dir: &Path, session_id: &str) -> Result<()> {
    validate_session_id(session_id)?;
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let inserted = transaction.execute(
        "INSERT OR IGNORE INTO agent_session_close (session_id) VALUES (?1)",
        [session_id],
    )?;
    let cleared_wait = transaction.execute(
        "UPDATE watch_web_session_state
         SET later_until = NULL, activity_snapshot = NULL, until_activity = 0,
             until_done_task_id = NULL, until_done_targets = NULL,
             until_done_message_id = NULL, until_done_message_sent_at = NULL
         WHERE session_id = ?1
           AND (until_done_task_id IS NOT NULL OR until_done_targets IS NOT NULL)",
        [session_id],
    )?;
    let cleared_needs_action = transaction.execute(
        "DELETE FROM watch_web_until_done_needs_action WHERE session_id = ?1",
        [session_id],
    )?;
    if inserted + cleared_wait + cleared_needs_action > 0 {
        let revision = super::increment_revision(&transaction)?;
        transaction.execute(
            "UPDATE sessions SET rev = ?1 WHERE session_id = ?2",
            rusqlite::params![revision, session_id],
        )?;
    }
    transaction.commit()?;
    Ok(())
}

pub(crate) fn clear_session_closed(sessions_dir: &Path, session_id: &str) -> Result<()> {
    validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(());
    }

    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let removed = transaction.execute(
        "DELETE FROM agent_session_close WHERE session_id = ?1",
        [session_id],
    )?;
    if removed > 0 {
        super::increment_revision(&transaction)?;
    }
    transaction.commit()?;
    Ok(())
}

pub(crate) fn is_session_closed(sessions_dir: &Path, session_id: &str) -> Result<bool> {
    validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(false);
    }
    let connection = open_connection(sessions_dir)?;
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM agent_session_close WHERE session_id = ?1)",
            [session_id],
            |row| row.get(0),
        )
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use tempfile::TempDir;

    use super::mark_session_closed;
    use crate::commands::agent::store::WatchWebReadStore;
    use crate::commands::agent::store::database::web_state::test_support::{session, temp_dir};
    use crate::commands::agent::store::database::{
        open_connection, save_session, set_watch_web_later_after_until_done,
        set_watch_web_until_done_needs_action, watch_web_until_done_needs_action,
    };

    #[test]
    fn closed_session_ids_are_persisted() {
        let sessions_dir = TempDir::new().expect("create session directory");
        let session_id = "fixture-session";

        mark_session_closed(sessions_dir.path(), session_id).expect("mark close");
        let revision_after_close = super::super::session_store_revision(sessions_dir.path())
            .expect("read revision after close");
        mark_session_closed(sessions_dir.path(), session_id).expect("repeat close marker");

        assert_eq!(
            (
                WatchWebReadStore::open(sessions_dir.path())
                    .closed_session_ids()
                    .expect("load close markers"),
                revision_after_close,
                super::super::session_store_revision(sessions_dir.path())
                    .expect("read revision after repeated close marker"),
            ),
            (HashSet::from([session_id.to_string()]), 1, 1),
        );
    }

    #[test]
    fn deleting_a_session_removes_its_close_marker() {
        let sessions_dir = TempDir::new().expect("create session directory");
        let session_id = "fixture-session";
        let connection = open_connection(sessions_dir.path()).expect("open session database");
        connection
            .execute(
                "INSERT INTO sessions (session_id, data, rev) VALUES (?1, '{}', 0)",
                [session_id],
            )
            .expect("insert session row");
        drop(connection);

        mark_session_closed(sessions_dir.path(), session_id).expect("mark close");
        let connection = open_connection(sessions_dir.path()).expect("reopen session database");
        connection
            .execute("DELETE FROM sessions WHERE session_id = ?1", [session_id])
            .expect("delete session row");

        assert_eq!(
            WatchWebReadStore::open(sessions_dir.path())
                .closed_session_ids()
                .expect("load close markers"),
            HashSet::new(),
        );
    }

    #[test]
    fn closing_a_session_clears_its_until_done_state() {
        let sessions_dir = temp_dir();
        let session = session();
        let targets = vec!["https://github.com/sample-org/sample-repo/pull/23".to_owned()];
        save_session(sessions_dir.path(), &session).expect("session should save");
        set_watch_web_later_after_until_done(
            sessions_dir.path(),
            &session.session_id,
            "sample-task",
            &targets,
            session.updated_at,
        )
        .expect("until-done wait should save");
        set_watch_web_until_done_needs_action(
            sessions_dir.path(),
            &session.session_id,
            "sample-task",
            true,
        )
        .expect("needs-action state should save");

        mark_session_closed(sessions_dir.path(), &session.session_id)
            .expect("session should close");

        assert_eq!(
            (
                WatchWebReadStore::open(sessions_dir.path())
                    .watch_web_until_done_waits()
                    .expect("waits should load"),
                watch_web_until_done_needs_action(
                    sessions_dir.path(),
                    std::slice::from_ref(&session.session_id),
                )
                .expect("needs-action state should load"),
            ),
            (Vec::new(), Vec::new()),
        );
    }
}
