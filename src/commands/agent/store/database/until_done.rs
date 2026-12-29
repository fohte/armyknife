use std::path::Path;

use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::shared::file_lock::LockedFile;

use super::{increment_revision, open_connection};

mod completion;
pub(crate) use completion::{
    finish_watch_web_until_done, set_watch_web_until_done_needs_action,
    watch_web_latest_until_done_results, watch_web_until_done_needs_action,
    watch_web_until_done_results,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WatchWebUntilDoneOutcome {
    Resumed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WatchWebUntilDoneTarget {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) reference: String,
    pub(crate) title: String,
    pub(crate) url: Option<String>,
    pub(crate) state: String,
    /// Only for pull requests. Targets saved without it waited for a merge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) condition: Option<super::WatchWebTargetCondition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WatchWebUntilDoneResult {
    pub(crate) outcome: WatchWebUntilDoneOutcome,
    pub(crate) task_id: String,
    pub(crate) targets: Vec<WatchWebUntilDoneTarget>,
    pub(crate) occurred_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WatchWebUntilDoneWait {
    pub(crate) session_id: String,
    pub(crate) task_id: String,
    pub(crate) targets: Vec<String>,
    /// `None` on a wait saved before this was recorded.
    pub(crate) registered_at: Option<DateTime<Utc>>,
}

pub(crate) fn lock_watch_web_until_done_delivery(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<LockedFile> {
    super::validate_session_id(session_id)?;
    super::resolution_lock::lock_resolution_file(
        sessions_dir,
        "watch-web-until-done-delivery-locks",
        session_id,
    )
}

pub(crate) fn lock_watch_web_until_done_task(
    sessions_dir: &Path,
    task_id: &str,
) -> Result<LockedFile> {
    super::resolution_lock::lock_resolution_file(
        sessions_dir,
        "watch-web-until-done-task-locks",
        task_id,
    )
}

pub(crate) fn watch_web_until_done_wait_matches(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    targets: &[String],
) -> Result<bool> {
    super::validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(false);
    }
    let targets = serde_json::to_string(targets)?;
    let connection = open_connection(sessions_dir)?;
    connection
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM watch_web_session_state
                WHERE session_id = ?1 AND until_done_task_id = ?2 AND until_done_targets = ?3
            )",
            params![session_id, task_id, targets],
            |row| row.get(0),
        )
        .map_err(Into::into)
}

pub(crate) fn clear_watch_web_until_done_wait(
    sessions_dir: &Path,
    session_id: &str,
) -> Result<bool> {
    super::validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(false);
    }
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let changed = clear_watch_web_until_done_wait_in_transaction(&transaction, session_id, None)?;
    let cleared_needs_action = transaction.execute(
        "DELETE FROM watch_web_until_done_needs_action WHERE session_id = ?1",
        [session_id],
    )?;
    if changed + cleared_needs_action > 0 {
        let revision = increment_revision(&transaction)?;
        let updated = transaction.execute(
            "UPDATE sessions SET rev = ?1 WHERE session_id = ?2",
            params![revision, session_id],
        )?;
        if updated != 1 {
            anyhow::bail!("session {session_id} disappeared while clearing its until-done wait");
        }
    }
    transaction.commit()?;
    Ok(changed + cleared_needs_action > 0)
}

pub(super) fn clear_watch_web_until_done_wait_in_transaction(
    transaction: &Transaction<'_>,
    session_id: &str,
    expected: Option<(&str, &[String])>,
) -> Result<usize> {
    let (task_id, targets) = match expected {
        Some((task_id, targets)) => (Some(task_id), Some(serde_json::to_string(targets)?)),
        None => (None, None),
    };
    transaction
        .execute(
            "UPDATE watch_web_session_state
         SET later_until = NULL, activity_snapshot = NULL, until_activity = 0,
             until_done_task_id = NULL, until_done_targets = NULL,
             until_done_registered_at = NULL,
             until_done_message_id = NULL, until_done_message_sent_at = NULL
         WHERE session_id = ?1
           AND (?2 IS NULL OR until_done_task_id = ?2)
           AND (?3 IS NULL OR until_done_targets = ?3)
           AND (?4 = 0 OR until_done_task_id IS NOT NULL OR until_done_targets IS NOT NULL)",
            params![session_id, task_id, targets, expected.is_none()],
        )
        .map_err(Into::into)
}

pub(super) fn watch_web_until_done_waits_from_connection(
    connection: &Connection,
) -> Result<Vec<WatchWebUntilDoneWait>> {
    let mut statement = connection.prepare(
        "SELECT session_id, until_done_task_id, until_done_targets, until_done_registered_at
         FROM watch_web_session_state
         WHERE until_done_task_id IS NOT NULL AND until_done_targets IS NOT NULL",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    rows.map(|row| {
        let (session_id, task_id, targets, registered_at) = row?;
        Ok(WatchWebUntilDoneWait {
            session_id,
            task_id,
            targets: serde_json::from_str(&targets)?,
            registered_at: registered_at
                .map(|value| DateTime::parse_from_rfc3339(&value).map(|value| value.to_utc()))
                .transpose()?,
        })
    })
    .collect()
}

pub(crate) fn claim_watch_web_until_done_delivery_id(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    targets: &[String],
) -> Result<Option<String>> {
    super::validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(None);
    }
    let targets = serde_json::to_string(targets)?;
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing = transaction
        .query_row(
            "SELECT until_done_message_id FROM watch_web_session_state
             WHERE session_id = ?1 AND until_done_task_id = ?2 AND until_done_targets = ?3",
            params![session_id, task_id, targets],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?;
    let Some(existing) = existing else {
        transaction.rollback()?;
        return Ok(None);
    };
    if let Some(message_id) = existing {
        transaction.commit()?;
        return Ok(Some(message_id));
    }
    let message_id = uuid::Uuid::new_v4().to_string();
    transaction.execute(
        "UPDATE watch_web_session_state
         SET until_done_message_id = ?4, until_done_message_sent_at = NULL
         WHERE session_id = ?1 AND until_done_task_id = ?2 AND until_done_targets = ?3
           AND until_done_message_id IS NULL",
        params![session_id, task_id, targets, message_id],
    )?;
    transaction.commit()?;
    Ok(Some(message_id))
}

pub(crate) fn watch_web_until_done_delivery_sent_at(
    sessions_dir: &Path,
    session_id: &str,
    message_id: &str,
) -> Result<Option<DateTime<Utc>>> {
    super::validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(None);
    }
    let connection = open_connection(sessions_dir)?;
    let sent_at = connection
        .query_row(
            "SELECT until_done_message_sent_at FROM watch_web_session_state
             WHERE session_id = ?1 AND until_done_message_id = ?2",
            params![session_id, message_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?;
    let Some(Some(sent_at)) = sent_at else {
        return Ok(None);
    };
    Ok(Some(
        DateTime::parse_from_rfc3339(&sent_at)?.with_timezone(&Utc),
    ))
}

pub(crate) fn mark_watch_web_until_done_delivery_sent(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    targets: &[String],
    message_id: &str,
    sent_at: DateTime<Utc>,
) -> Result<bool> {
    super::validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(false);
    }
    let targets = serde_json::to_string(targets)?;
    let connection = open_connection(sessions_dir)?;
    let updated = connection.execute(
        "UPDATE watch_web_session_state
         SET until_done_message_sent_at = ?5
         WHERE session_id = ?1 AND until_done_task_id = ?2 AND until_done_targets = ?3
           AND until_done_message_id = ?4",
        params![
            session_id,
            task_id,
            targets,
            message_id,
            sent_at.to_rfc3339()
        ],
    )?;
    Ok(updated > 0)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::store::database::web_state::test_support;
    use crate::commands::agent::types::Session;

    #[fixture]
    fn saved_session_dir(temp_dir: TempDir, session: Session) -> TempDir {
        crate::commands::agent::store::save_session_to(temp_dir.path(), &session)
            .expect("session should save");
        temp_dir
    }

    #[rstest]
    fn until_done_waits_load_the_saved_targets(saved_session_dir: TempDir, session: Session) {
        let targets = vec!["sample-blocker-reference".to_owned()];
        crate::commands::agent::store::set_watch_web_later_after_until_done_in(
            saved_session_dir.path(),
            &session.session_id,
            "task-fixture",
            &targets,
            session.updated_at,
            session.updated_at,
        )
        .expect("until-done wait should save");

        assert_eq!(
            crate::commands::agent::store::WatchWebReadStore::open(saved_session_dir.path())
                .watch_web_until_done_waits()
                .expect("until-done waits should load"),
            vec![WatchWebUntilDoneWait {
                session_id: session.session_id,
                task_id: "task-fixture".to_owned(),
                targets,
                registered_at: Some(session.updated_at),
            }],
        );
    }

    #[rstest]
    #[case::restored(true)]
    #[case::cleared(false)]
    fn registration_time_follows_the_wait(
        saved_session_dir: TempDir,
        session: Session,
        #[case] restore: bool,
    ) {
        use crate::commands::agent::store;

        let dir = saved_session_dir.path();
        let targets = vec!["sample-blocker-reference".to_owned()];
        let registered_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        store::set_watch_web_later_after_until_done_in(
            dir,
            &session.session_id,
            "task-fixture",
            &targets,
            session.updated_at,
            registered_at,
        )
        .expect("until-done wait should save");
        let saved = store::watch_web_session_state_from(dir, &session.session_id)
            .expect("state should load");
        clear_watch_web_until_done_wait(dir, &session.session_id).expect("wait should clear");
        if restore {
            store::restore_watch_web_later_in(dir, &session.session_id, saved.as_ref())
                .expect("wait should restore");
        }

        assert_eq!(
            store::watch_web_session_state_from(dir, &session.session_id)
                .expect("state should load"),
            Some(store::WatchWebSessionState {
                session_id: session.session_id,
                later_until: None,
                activity_snapshot: restore.then_some(session.updated_at),
                until_activity: false,
                blocker_later_disabled: false,
                until_done_task_id: restore.then(|| "task-fixture".to_owned()),
                until_done_targets: restore.then_some(targets),
                until_done_registered_at: restore.then_some(registered_at),
                is_today: false,
                is_compacting: false,
                compacting_started_at: None,
                compaction_estimate_seconds: None,
                restart_when_idle: false,
                primary_task_id: None,
            }),
        );
    }

    #[rstest]
    fn queued_prompt_does_not_count_as_sent_until_delivery_is_marked(
        saved_session_dir: TempDir,
        session: Session,
    ) {
        let targets = vec!["sample-blocker-reference".to_owned()];
        crate::commands::agent::store::set_watch_web_later_after_until_done_in(
            saved_session_dir.path(),
            &session.session_id,
            "task-fixture",
            &targets,
            session.updated_at,
            session.updated_at,
        )
        .expect("until-done wait should save");
        let first = claim_watch_web_until_done_delivery_id(
            saved_session_dir.path(),
            &session.session_id,
            "task-fixture",
            &targets,
        )
        .expect("delivery should be claimed");
        let second = claim_watch_web_until_done_delivery_id(
            saved_session_dir.path(),
            &session.session_id,
            "task-fixture",
            &targets,
        )
        .expect("delivery claim should be reusable");
        let message_id = first.clone().expect("delivery claim should have an ID");
        let sent_at = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        crate::commands::agent::store::database::insert_watch_web_queued_prompt(
            saved_session_dir.path(),
            &session.session_id,
            &message_id,
            "",
            &[],
            None,
            sent_at,
        )
        .expect("queued prompt should save");
        let before_mark = watch_web_until_done_delivery_sent_at(
            saved_session_dir.path(),
            &session.session_id,
            &message_id,
        )
        .expect("delivery timestamp should load");
        let marked = mark_watch_web_until_done_delivery_sent(
            saved_session_dir.path(),
            &session.session_id,
            "task-fixture",
            &targets,
            &message_id,
            sent_at,
        )
        .expect("delivery timestamp should persist");

        assert_eq!(
            (
                first,
                second,
                before_mark,
                marked,
                watch_web_until_done_delivery_sent_at(
                    saved_session_dir.path(),
                    &session.session_id,
                    &message_id,
                )
                .expect("delivery timestamp should load"),
            ),
            (
                Some(message_id.clone()),
                Some(message_id),
                None,
                true,
                Some(sent_at),
            ),
        );
    }

    #[rstest]
    fn latest_until_done_results_returns_only_the_newest_result(
        saved_session_dir: TempDir,
        session: Session,
    ) {
        let targets = vec!["sample-blocker-reference".to_owned()];
        let first = WatchWebUntilDoneResult {
            outcome: WatchWebUntilDoneOutcome::Resumed,
            task_id: "task-fixture".to_owned(),
            targets: vec![WatchWebUntilDoneTarget {
                id: "sample-target-id".to_owned(),
                kind: "tq_task".to_owned(),
                reference: "sample-blocker-reference".to_owned(),
                title: "Sample prerequisite".to_owned(),
                url: None,
                state: "resolved".to_owned(),
                condition: None,
            }],
            occurred_at: Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
            reason: None,
        };
        let second = WatchWebUntilDoneResult {
            outcome: WatchWebUntilDoneOutcome::Failed,
            task_id: "task-fixture".to_owned(),
            targets: vec![WatchWebUntilDoneTarget {
                state: "failed".to_owned(),
                ..first.targets[0].clone()
            }],
            occurred_at: Utc.timestamp_opt(1_700_000_060, 0).unwrap(),
            reason: Some(
                "Waiting target failure: Sample prerequisite was not completed".to_owned(),
            ),
        };

        crate::commands::agent::store::set_watch_web_later_after_until_done_in(
            saved_session_dir.path(),
            &session.session_id,
            "task-fixture",
            &targets,
            session.updated_at,
            session.updated_at,
        )
        .expect("first wait should save");
        finish_watch_web_until_done(
            saved_session_dir.path(),
            &session.session_id,
            "task-fixture",
            Some(&targets),
            Some(&first),
            false,
        )
        .expect("first result should save");
        crate::commands::agent::store::set_watch_web_later_after_until_done_in(
            saved_session_dir.path(),
            &session.session_id,
            "task-fixture",
            &targets,
            session.updated_at,
            session.updated_at,
        )
        .expect("second wait should save");
        finish_watch_web_until_done(
            saved_session_dir.path(),
            &session.session_id,
            "task-fixture",
            Some(&targets),
            Some(&second),
            true,
        )
        .expect("second result should save");

        assert_eq!(
            (
                watch_web_until_done_results(
                    saved_session_dir.path(),
                    std::slice::from_ref(&session.session_id),
                )
                .expect("all results should load"),
                watch_web_latest_until_done_results(
                    saved_session_dir.path(),
                    std::slice::from_ref(&session.session_id),
                )
                .expect("latest result should load"),
            ),
            (
                vec![
                    (session.session_id.clone(), first),
                    (session.session_id.clone(), second.clone()),
                ],
                vec![(session.session_id, second)],
            ),
        );
    }

    #[rstest]
    #[case::resumed(WatchWebUntilDoneOutcome::Resumed, false, None)]
    #[case::failed(
        WatchWebUntilDoneOutcome::Failed,
        true,
        Some("Sample change was closed without merging")
    )]
    fn persisted_until_done_results_update_action_state_atomically(
        saved_session_dir: TempDir,
        session: Session,
        #[case] outcome: WatchWebUntilDoneOutcome,
        #[case] needs_action: bool,
        #[case] reason: Option<&str>,
    ) {
        let expected_targets = vec!["sample-blocker-reference".to_owned()];
        crate::commands::agent::store::set_watch_web_later_after_until_done_in(
            saved_session_dir.path(),
            &session.session_id,
            "task-fixture",
            &expected_targets,
            session.updated_at,
            session.updated_at,
        )
        .expect("until-done wait should save");
        let result = WatchWebUntilDoneResult {
            outcome,
            task_id: "task-fixture".to_owned(),
            targets: vec![WatchWebUntilDoneTarget {
                id: "https://github.com/sample/project/pull/9".to_owned(),
                kind: "github_pull_request".to_owned(),
                reference: "https://github.com/sample/project/pull/9".to_owned(),
                title: "Sample change".to_owned(),
                url: Some("https://github.com/sample/project/pull/9".to_owned()),
                state: match outcome {
                    WatchWebUntilDoneOutcome::Resumed => "resolved",
                    WatchWebUntilDoneOutcome::Failed => "failed",
                }
                .to_owned(),
                condition: None,
            }],
            occurred_at: Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
            reason: reason.map(str::to_owned),
        };

        assert_eq!(
            (
                finish_watch_web_until_done(
                    saved_session_dir.path(),
                    &session.session_id,
                    "task-fixture",
                    Some(&expected_targets),
                    Some(&result),
                    needs_action,
                )
                .expect("wait completion should persist atomically"),
                watch_web_until_done_results(
                    saved_session_dir.path(),
                    std::slice::from_ref(&session.session_id),
                )
                .expect("result should load"),
                watch_web_until_done_needs_action(
                    saved_session_dir.path(),
                    std::slice::from_ref(&session.session_id),
                )
                .expect("needs-action state should load"),
                crate::commands::agent::store::watch_web_session_states_from(
                    saved_session_dir.path(),
                )
                .expect("session state should load"),
            ),
            (
                true,
                vec![(session.session_id.clone(), result)],
                if needs_action {
                    vec![session.session_id.clone()]
                } else {
                    Vec::new()
                },
                vec![crate::commands::agent::store::WatchWebSessionState {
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
                    restart_when_idle: false,
                    primary_task_id: None,
                }],
            ),
        );
    }

    #[rstest]
    fn group_completion_does_not_clear_a_new_until_done_wait(
        saved_session_dir: TempDir,
        session: Session,
    ) {
        let targets = vec!["https://github.com/sample-org/demo-repo/issues/18".to_owned()];
        crate::commands::agent::store::set_watch_web_later_after_until_done_in(
            saved_session_dir.path(),
            &session.session_id,
            "task-fixture",
            &targets,
            session.updated_at,
            session.updated_at,
        )
        .expect("until-done wait should save");

        assert_eq!(
            (
                finish_watch_web_until_done(
                    saved_session_dir.path(),
                    &session.session_id,
                    "task-fixture",
                    None,
                    None,
                    true,
                )
                .expect("group completion should preserve a newer wait"),
                watch_web_until_done_results(
                    saved_session_dir.path(),
                    std::slice::from_ref(&session.session_id),
                )
                .expect("results should load"),
                watch_web_until_done_needs_action(
                    saved_session_dir.path(),
                    std::slice::from_ref(&session.session_id),
                )
                .expect("needs-action state should load"),
                crate::commands::agent::store::watch_web_session_states_from(
                    saved_session_dir.path(),
                )
                .expect("session state should load"),
            ),
            (
                false,
                Vec::new(),
                Vec::new(),
                vec![crate::commands::agent::store::WatchWebSessionState {
                    session_id: session.session_id,
                    later_until: None,
                    activity_snapshot: Some(session.updated_at),
                    until_activity: false,
                    blocker_later_disabled: false,
                    until_done_task_id: Some("task-fixture".to_owned()),
                    until_done_targets: Some(targets),
                    until_done_registered_at: Some(session.updated_at),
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

    use test_support::{session, temp_dir};
}
