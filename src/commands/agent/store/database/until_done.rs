use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use super::{increment_revision, open_connection};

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

pub(crate) fn finish_watch_web_until_done(
    sessions_dir: &Path,
    session_id: &str,
    task_id: &str,
    expected_targets: Option<&[String]>,
    result: Option<&WatchWebUntilDoneResult>,
    needs_action: bool,
) -> Result<bool> {
    super::validate_session_id(session_id)?;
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
            let targets = serde_json::to_string(targets)?;
            transaction.execute(
                "UPDATE watch_web_session_state
                 SET later_until = NULL, activity_snapshot = NULL, until_activity = 0,
                     until_done_task_id = NULL, until_done_targets = NULL
                 WHERE session_id = ?1 AND until_done_task_id = ?2 AND until_done_targets = ?3",
                params![session_id, task_id, targets],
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
                     SET later_until = NULL, activity_snapshot = NULL, until_activity = 0
                     WHERE session_id = ?1",
                    [session_id],
                )?;
                true
            }
        }
    };
    if !cleared {
        transaction.rollback()?;
        return Ok(false);
    }

    if let (Some(result), Some(targets)) = (result, result_targets) {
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

pub(crate) fn watch_web_until_done_results(
    sessions_dir: &Path,
    session_ids: &[String],
) -> Result<Vec<(String, WatchWebUntilDoneResult)>> {
    if session_ids.is_empty() || !sessions_dir.exists() {
        return Ok(Vec::new());
    }
    let connection = open_connection(sessions_dir)?;
    let mut statement = connection.prepare(
        "SELECT session_id, task_id, outcome, targets, occurred_at, reason
         FROM watch_web_until_done_result
         ORDER BY id",
    )?;
    let rows = statement
        .query_map([], |row| {
            let session_id = row.get::<_, String>(0)?;
            let task_id = row.get::<_, String>(1)?;
            let outcome = row.get::<_, String>(2)?;
            let targets = row.get::<_, String>(3)?;
            let occurred_at = row.get::<_, String>(4)?;
            let reason = row.get::<_, Option<String>>(5)?;
            Ok((session_id, task_id, outcome, targets, occurred_at, reason))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let session_ids = session_ids
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    rows.into_iter()
        .filter(|(session_id, _, _, _, _, _)| session_ids.contains(session_id.as_str()))
        .map(
            |(session_id, task_id, outcome, targets, occurred_at, reason)| {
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
    increment_revision(&transaction)?;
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
    let mut statement = connection.prepare(
        "SELECT session_id FROM watch_web_until_done_needs_action
         ORDER BY session_id",
    )?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let session_ids = session_ids
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    rows.filter_map(|row| match row {
        Ok(session_id) if session_ids.contains(session_id.as_str()) => Some(Ok(session_id)),
        Ok(_) => None,
        Err(error) => Some(Err(error)),
    })
    .collect::<rusqlite::Result<Vec<_>>>()
    .map_err(Into::into)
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
                    is_today: false,
                    is_compacting: false,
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
                    is_today: false,
                    is_compacting: false,
                    primary_task_id: None,
                }],
            ),
        );
    }

    use test_support::{session, temp_dir};
}
