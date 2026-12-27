use std::path::Path;

use anyhow::Result;
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{open_connection, read_session_strict, write_session};
use crate::commands::agent::types::{MAIN_THREAD_AGENT_KEY, SessionStatus};

mod settled;

pub(crate) use settled::{RanTool, SettledPermissionRequest};
pub(super) use settled::{close_permission_request, settled_permission_requests_from_connection};
use settled::{retention_cutoff, settle_permission_request};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "behavior", rename_all = "snake_case")]
pub(crate) enum PermissionRequestDecision {
    Allow,
    Deny { message: String, interrupt: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PermissionRequestData {
    pub(crate) tool_name: Option<String>,
    pub(crate) tool_input: Value,
    pub(crate) pending: bool,
    pub(crate) requested_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PermissionRequestWait {
    Pending,
    Finished,
    Decision {
        decision: PermissionRequestDecision,
        tool_name: Option<String>,
        tool_input: Value,
        answers: Option<Value>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PermissionRequestResolution {
    Resolved,
    Missing,
    Finished,
}

pub(crate) struct PermissionRequestWaiter {
    connection: Connection,
}

impl PermissionRequestWaiter {
    pub(crate) fn open(sessions_dir: &Path) -> Result<Self> {
        Ok(Self {
            connection: open_connection(sessions_dir)?,
        })
    }

    pub(crate) fn poll(
        &mut self,
        session_id: &str,
        agent_key: &str,
        request_id: &str,
    ) -> Result<PermissionRequestWait> {
        poll_permission_request_from(&mut self.connection, session_id, agent_key, request_id)
    }

    pub(crate) fn expire_with_deny(
        &mut self,
        session_id: &str,
        agent_key: &str,
        request_id: &str,
        message: &str,
    ) -> Result<PermissionRequestWait> {
        finalize_permission_request_from(
            &mut self.connection,
            session_id,
            agent_key,
            request_id,
            Some(PermissionRequestDecision::Deny {
                message: message.to_string(),
                interrupt: false,
            }),
        )
    }
}

pub(super) fn insert_permission_request(
    connection: &Connection,
    session_id: &str,
    agent_key: &str,
    request_id: &str,
    tool_name: Option<&str>,
    tool_input: &Value,
) -> Result<()> {
    let requested_at = Utc::now().to_rfc3339_opts(SecondsFormat::AutoSi, true);
    connection.execute(
        "DELETE FROM permission_request_decision
         WHERE session_id = ?1
             AND ((agent_key = ?2 AND settled_at IS NULL) OR settled_at < ?3)",
        params![session_id, agent_key, retention_cutoff()],
    )?;
    connection.execute(
        "INSERT INTO permission_request_decision
            (request_id, session_id, agent_key, tool_name, tool_input, requested_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            request_id,
            session_id,
            agent_key,
            tool_name,
            serde_json::to_string(tool_input)?,
            requested_at,
        ],
    )?;
    Ok(())
}

pub(crate) fn permission_request_data(
    sessions_dir: &Path,
    session_id: &str,
    request_id: &str,
) -> Result<Option<PermissionRequestData>> {
    super::validate_session_id(session_id)?;
    if !sessions_dir.exists() {
        return Ok(None);
    }
    let connection = open_connection(sessions_dir)?;
    permission_request_data_from_connection(&connection, session_id, request_id)
}

pub(crate) fn permission_request_data_for_agents(
    sessions_dir: &Path,
    session_id: &str,
    requests: &[(String, String)],
) -> Result<Vec<Option<PermissionRequestData>>> {
    super::validate_session_id(session_id)?;
    if requests.is_empty() {
        return Ok(Vec::new());
    }
    if !sessions_dir.exists() {
        return Ok(vec![None; requests.len()]);
    }

    let connection = open_connection(sessions_dir)?;
    let mut statement = connection.prepare(
        "SELECT tool_name, tool_input, decision IS NULL, requested_at
         FROM permission_request_decision
         WHERE session_id = ?1 AND agent_key = ?2 AND request_id = ?3 AND settled_at IS NULL",
    )?;
    let mut data = Vec::with_capacity(requests.len());
    for (agent_key, request_id) in requests {
        let request = statement
            .query_row(params![session_id, agent_key, request_id], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })
            .optional()?
            .map(|(tool_name, tool_input, pending, requested_at)| {
                Ok::<_, anyhow::Error>(PermissionRequestData {
                    tool_name,
                    tool_input: serde_json::from_str(&tool_input)?,
                    pending,
                    requested_at: parse_requested_at(requested_at)?,
                })
            })
            .transpose()?;
        data.push(request);
    }
    Ok(data)
}

pub(crate) fn resolve_permission_requests_with_answers(
    sessions_dir: &Path,
    session_id: &str,
    requests: &[(String, String)],
    decision: &PermissionRequestDecision,
    answers: Option<&Value>,
) -> Result<()> {
    super::validate_session_id(session_id)?;
    if requests.is_empty() {
        return Ok(());
    }

    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(mut session) = read_session_strict(&transaction, session_id)? else {
        transaction.commit()?;
        return Ok(());
    };
    let decision = serde_json::to_string(decision)?;
    let answers = answers.map(serde_json::to_string).transpose()?;
    let mut resolved_any = false;
    for (agent_key, request_id) in requests {
        if !permission_request_is_current(&session, agent_key, request_id) {
            continue;
        }
        resolved_any |= transaction.execute(
            "UPDATE permission_request_decision
             SET decision = ?1, answers = ?2
             WHERE session_id = ?3 AND agent_key = ?4 AND request_id = ?5
                 AND decision IS NULL AND settled_at IS NULL",
            params![decision, answers, session_id, agent_key, request_id],
        )? == 1;
    }
    if resolved_any {
        session.updated_at = Utc::now();
        write_session(&transaction, &session)?;
    }
    transaction.commit()?;
    Ok(())
}

pub(super) fn permission_request_data_from_connection(
    connection: &Connection,
    session_id: &str,
    request_id: &str,
) -> Result<Option<PermissionRequestData>> {
    super::validate_session_id(session_id)?;
    connection
        .query_row(
            "SELECT tool_name, tool_input, decision IS NULL, requested_at
             FROM permission_request_decision
             WHERE session_id = ?1 AND request_id = ?2 AND settled_at IS NULL",
            params![session_id, request_id],
            |row| {
                let tool_name = row.get(0)?;
                let tool_input = row.get::<_, String>(1)?;
                let pending = row.get(2)?;
                let requested_at = row.get(3)?;
                Ok((tool_name, tool_input, pending, requested_at))
            },
        )
        .optional()?
        .map(|(tool_name, tool_input, pending, requested_at)| {
            Ok(PermissionRequestData {
                tool_name,
                tool_input: serde_json::from_str(&tool_input)?,
                pending,
                requested_at: parse_requested_at(requested_at)?,
            })
        })
        .transpose()
}

fn parse_requested_at(value: Option<String>) -> Result<Option<DateTime<Utc>>> {
    value
        .map(|value| DateTime::parse_from_rfc3339(&value).map(|at| at.with_timezone(&Utc)))
        .transpose()
        .map_err(Into::into)
}

pub(crate) fn resolve_permission_request(
    sessions_dir: &Path,
    session_id: &str,
    agent_key: &str,
    request_id: &str,
    decision: &PermissionRequestDecision,
) -> Result<PermissionRequestResolution> {
    resolve_permission_request_with_answers(
        sessions_dir,
        session_id,
        agent_key,
        request_id,
        decision,
        None,
    )
}

pub(crate) fn resolve_permission_request_with_answers(
    sessions_dir: &Path,
    session_id: &str,
    agent_key: &str,
    request_id: &str,
    decision: &PermissionRequestDecision,
    answers: Option<&Value>,
) -> Result<PermissionRequestResolution> {
    super::validate_session_id(session_id)?;
    let mut connection = open_connection(sessions_dir)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(mut session) = read_session_strict(&transaction, session_id)? else {
        transaction.commit()?;
        return Ok(PermissionRequestResolution::Finished);
    };
    if !permission_request_is_current(&session, agent_key, request_id) {
        transaction.commit()?;
        return Ok(PermissionRequestResolution::Finished);
    }

    let current_decision = transaction
        .query_row(
            "SELECT decision FROM permission_request_decision
             WHERE session_id = ?1 AND agent_key = ?2 AND request_id = ?3 AND settled_at IS NULL",
            params![session_id, agent_key, request_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?;
    let Some(current_decision) = current_decision else {
        transaction.commit()?;
        return Ok(PermissionRequestResolution::Missing);
    };
    if current_decision.is_some() {
        transaction.commit()?;
        return Ok(PermissionRequestResolution::Finished);
    }

    let changed = transaction.execute(
        "UPDATE permission_request_decision
         SET decision = ?1, answers = ?2
         WHERE session_id = ?3 AND agent_key = ?4 AND request_id = ?5
             AND decision IS NULL AND settled_at IS NULL",
        params![
            serde_json::to_string(decision)?,
            answers.map(serde_json::to_string).transpose()?,
            session_id,
            agent_key,
            request_id,
        ],
    )?;
    if changed != 1 {
        transaction.commit()?;
        return Ok(PermissionRequestResolution::Finished);
    }

    session.updated_at = Utc::now();
    write_session(&transaction, &session)?;
    transaction.commit()?;
    Ok(PermissionRequestResolution::Resolved)
}

fn poll_permission_request_from(
    connection: &mut Connection,
    session_id: &str,
    agent_key: &str,
    request_id: &str,
) -> Result<PermissionRequestWait> {
    super::validate_session_id(session_id)?;
    let decision = connection
        .query_row(
            "SELECT decision FROM permission_request_decision
             WHERE session_id = ?1 AND agent_key = ?2 AND request_id = ?3 AND settled_at IS NULL",
            params![session_id, agent_key, request_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?;
    let Some(decision) = decision else {
        return Ok(PermissionRequestWait::Finished);
    };
    let session = read_session_strict(connection, session_id)?;
    let is_current = session
        .as_ref()
        .is_some_and(|session| permission_request_is_current(session, agent_key, request_id));
    if is_current && decision.is_none() {
        return Ok(PermissionRequestWait::Pending);
    }

    finalize_permission_request_from(connection, session_id, agent_key, request_id, None)
}

fn finalize_permission_request_from(
    connection: &mut Connection,
    session_id: &str,
    agent_key: &str,
    request_id: &str,
    expiration_decision: Option<PermissionRequestDecision>,
) -> Result<PermissionRequestWait> {
    super::validate_session_id(session_id)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let session = read_session_strict(&transaction, session_id)?;
    let request = transaction
        .query_row(
            "SELECT decision, tool_input, answers, tool_name FROM permission_request_decision
             WHERE session_id = ?1 AND agent_key = ?2 AND request_id = ?3 AND settled_at IS NULL",
            params![session_id, agent_key, request_id],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((decision, tool_input, answers, tool_name)) = request else {
        transaction.commit()?;
        return Ok(PermissionRequestWait::Finished);
    };
    let Some(mut session) =
        session.filter(|session| permission_request_is_current(session, agent_key, request_id))
    else {
        close_permission_request(&transaction, session_id, request_id, None)?;
        transaction.commit()?;
        return Ok(PermissionRequestWait::Finished);
    };
    let saved_decision: Option<PermissionRequestDecision> = decision
        .map(|decision| serde_json::from_str(&decision))
        .transpose()?;
    let outcome = match &saved_decision {
        Some(PermissionRequestDecision::Allow) => "approved",
        Some(PermissionRequestDecision::Deny { .. }) => "rejected",
        None => "no answer",
    };
    let Some(decision) = saved_decision.or(expiration_decision) else {
        transaction.commit()?;
        return Ok(PermissionRequestWait::Pending);
    };
    settle_permission_request(&transaction, session_id, request_id, outcome)?;

    session.pending_permission_agent_ids.remove(agent_key);
    session.pending_permission_request_ids.remove(agent_key);
    session.finish_permission_wait();
    // A denied tool never runs, so no `PostToolUse` arrives to clear it. A subagent's denial leaves
    // it because it may name a main thread tool.
    if agent_key == MAIN_THREAD_AGENT_KEY
        && matches!(decision, PermissionRequestDecision::Deny { .. })
    {
        session.current_tool = None;
        session.current_tool_name = None;
    }
    session.updated_at = Utc::now();
    write_session(&transaction, &session)?;
    transaction.commit()?;
    Ok(PermissionRequestWait::Decision {
        decision,
        tool_name,
        tool_input: serde_json::from_str(&tool_input)?,
        answers: answers
            .map(|answers| serde_json::from_str(&answers))
            .transpose()?,
    })
}

fn permission_request_is_current(
    session: &crate::commands::agent::types::Session,
    agent_key: &str,
    request_id: &str,
) -> bool {
    session.pending_permission_agent_ids.contains(agent_key)
        && session
            .pending_permission_request_ids
            .get(agent_key)
            .map(String::as_str)
            == Some(request_id)
        && session.status == SessionStatus::WaitingInput
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use std::time::Duration;

    use chrono::{TimeZone, Utc};
    use rstest::fixture;
    use tempfile::TempDir;

    use super::settled::tests::{cobalt, settled};
    use super::*;
    use crate::commands::agent::types::Session;

    fn sessions_dir() -> TempDir {
        tempfile::tempdir().expect("temporary sessions directory should be created")
    }

    fn session(session_id: &str) -> Session {
        Session {
            launch_id: None,
            session_id: session_id.to_string(),
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: BTreeSet::new(),
            cwd: PathBuf::from("/tmp/example"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: SessionStatus::WaitingInput,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc.timestamp_opt(1, 0).single().unwrap(),
            updated_at: Utc.timestamp_opt(1, 0).single().unwrap(),
            last_prompted_at: None,
            last_message: None,
            current_tool: Some("Bash".to_string()),
            current_tool_name: None,
            label: None,
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::from([MAIN_THREAD_AGENT_KEY.to_string()]),
            status_after_permission: None,
            pending_permission_request_ids: BTreeMap::from([(
                MAIN_THREAD_AGENT_KEY.to_string(),
                "request-cobalt".to_string(),
            )]),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine: crate::commands::agent::types::Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[fixture]
    fn pending_bash_request() -> TempDir {
        let sessions_dir = sessions_dir();
        super::super::super::save_session_to(sessions_dir.path(), &session("session-cobalt"))
            .expect("session should be saved");
        let mut connection = open_connection(sessions_dir.path()).expect("database should open");
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .expect("transaction should begin");
        insert_permission_request(
            &transaction,
            "session-cobalt",
            MAIN_THREAD_AGENT_KEY,
            "request-cobalt",
            Some("Bash"),
            &serde_json::json!({"command": "echo fictional"}),
        )
        .expect("request should be registered");
        transaction.commit().expect("request should be committed");
        sessions_dir
    }

    #[rstest::rstest]
    fn permission_request_records_when_it_was_requested(pending_bash_request: TempDir) {
        let request = permission_request_data(
            pending_bash_request.path(),
            "session-cobalt",
            "request-cobalt",
        )
        .expect("request should load")
        .map(|mut data| {
            data.requested_at = data
                .requested_at
                .take()
                .map(|_| Utc.timestamp_opt(0, 0).single().unwrap());
            data
        });
        let epoch = Utc.timestamp_opt(0, 0).single().unwrap();

        assert_eq!(
            request,
            Some(PermissionRequestData {
                tool_name: Some("Bash".to_string()),
                tool_input: serde_json::json!({"command": "echo fictional"}),
                pending: true,
                requested_at: Some(epoch),
            }),
        );
    }

    #[rstest::rstest]
    fn permission_request_reinsertion_refreshes_requested_at(pending_bash_request: TempDir) {
        let connection =
            open_connection(pending_bash_request.path()).expect("database should open");
        connection
            .execute(
                "UPDATE permission_request_decision SET requested_at = '1970-01-01T00:00:00Z'",
                [],
            )
            .expect("old request time should be stored");
        insert_permission_request(
            &connection,
            "session-cobalt",
            MAIN_THREAD_AGENT_KEY,
            "request-cobalt",
            Some("Bash"),
            &serde_json::json!({"command": "echo fictional"}),
        )
        .expect("repeated request should replace the old row");
        let epoch = Utc.timestamp_opt(0, 0).single().unwrap();
        let request = permission_request_data(
            pending_bash_request.path(),
            "session-cobalt",
            "request-cobalt",
        )
        .expect("request should load")
        .map(|mut data| {
            data.requested_at = data
                .requested_at
                .take()
                .filter(|at| at > &epoch)
                .map(|_| epoch);
            data
        });

        assert_eq!(
            request,
            Some(PermissionRequestData {
                tool_name: Some("Bash".to_string()),
                tool_input: serde_json::json!({"command": "echo fictional"}),
                pending: true,
                requested_at: Some(epoch),
            }),
        );
    }

    #[rstest::rstest]
    fn legacy_permission_request_without_requested_at_remains_unstamped(
        pending_bash_request: TempDir,
    ) {
        let connection =
            open_connection(pending_bash_request.path()).expect("database should open");
        connection
            .execute(
                "UPDATE permission_request_decision SET requested_at = NULL",
                [],
            )
            .expect("legacy request time should be cleared");
        let request = permission_request_data(
            pending_bash_request.path(),
            "session-cobalt",
            "request-cobalt",
        )
        .expect("request should load");

        assert_eq!(
            request,
            Some(PermissionRequestData {
                tool_name: Some("Bash".to_string()),
                tool_input: serde_json::json!({"command": "echo fictional"}),
                pending: true,
                requested_at: None,
            }),
        );
    }

    fn poll_request(
        sessions_dir: &Path,
        session_id: &str,
        request_id: &str,
    ) -> PermissionRequestWait {
        PermissionRequestWaiter::open(sessions_dir)
            .expect("waiter should open")
            .poll(session_id, MAIN_THREAD_AGENT_KEY, request_id)
            .expect("request should be polled")
    }

    #[test]
    fn permission_decision_is_available_to_the_matching_hook_request() {
        let sessions_dir = sessions_dir();
        super::super::super::save_session_to(sessions_dir.path(), &session("session-cobalt"))
            .expect("session should be saved");
        let mut connection = open_connection(sessions_dir.path()).expect("database should open");
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .expect("transaction should begin");
        insert_permission_request(
            &transaction,
            "session-cobalt",
            MAIN_THREAD_AGENT_KEY,
            "request-cobalt",
            Some("Bash"),
            &serde_json::json!({"command": "echo fictional"}),
        )
        .expect("request should be registered");
        transaction.commit().expect("request should be committed");
        let decision = PermissionRequestDecision::Deny {
            message: "Rejected from watch-web.".to_string(),
            interrupt: false,
        };
        assert_eq!(
            resolve_permission_request(
                sessions_dir.path(),
                "session-cobalt",
                MAIN_THREAD_AGENT_KEY,
                "request-cobalt",
                &decision,
            )
            .expect("decision should be saved"),
            PermissionRequestResolution::Resolved,
        );

        assert_eq!(
            poll_request(sessions_dir.path(), "session-cobalt", "request-cobalt"),
            PermissionRequestWait::Decision {
                decision,
                tool_name: Some("Bash".to_string()),
                tool_input: serde_json::json!({"command": "echo fictional"}),
                answers: None,
            },
        );
    }

    #[test]
    fn answer_payload_is_returned_with_the_original_input() {
        let sessions_dir = sessions_dir();
        super::super::super::save_session_to(sessions_dir.path(), &session("session-cobalt"))
            .expect("session should be saved");
        let mut connection = open_connection(sessions_dir.path()).expect("database should open");
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .expect("transaction should begin");
        let tool_input = serde_json::json!({
            "questions": [{ "question": "Which format?" }],
        });
        insert_permission_request(
            &transaction,
            "session-cobalt",
            MAIN_THREAD_AGENT_KEY,
            "request-cobalt",
            Some("AskUserQuestion"),
            &tool_input,
        )
        .expect("request should be registered");
        transaction.commit().expect("request should be committed");
        let answers = serde_json::json!({ "Which format?": "Markdown" });

        assert_eq!(
            resolve_permission_request_with_answers(
                sessions_dir.path(),
                "session-cobalt",
                MAIN_THREAD_AGENT_KEY,
                "request-cobalt",
                &PermissionRequestDecision::Allow,
                Some(&answers),
            )
            .expect("answer should be saved"),
            PermissionRequestResolution::Resolved,
        );
        assert_eq!(
            poll_request(sessions_dir.path(), "session-cobalt", "request-cobalt"),
            PermissionRequestWait::Decision {
                decision: PermissionRequestDecision::Allow,
                tool_name: Some("AskUserQuestion".to_string()),
                tool_input,
                answers: Some(answers),
            },
        );
    }

    #[rstest::rstest]
    fn expiration_returns_a_previously_saved_watch_web_decision(pending_bash_request: TempDir) {
        let decision = PermissionRequestDecision::Allow;
        assert_eq!(
            resolve_permission_request(
                pending_bash_request.path(),
                "session-cobalt",
                MAIN_THREAD_AGENT_KEY,
                "request-cobalt",
                &decision,
            )
            .expect("watch-web decision should be saved"),
            PermissionRequestResolution::Resolved,
        );
        let mut waiter =
            PermissionRequestWaiter::open(pending_bash_request.path()).expect("waiter should open");
        let wait = waiter
            .expire_with_deny(
                "session-cobalt",
                MAIN_THREAD_AGENT_KEY,
                "request-cobalt",
                "timeout fixture",
            )
            .expect("request expiration should complete");
        let request = permission_request_data(
            pending_bash_request.path(),
            "session-cobalt",
            "request-cobalt",
        )
        .expect("request should load after expiration");

        assert_eq!(
            (wait, request),
            (
                PermissionRequestWait::Decision {
                    decision,
                    tool_name: Some("Bash".to_string()),
                    tool_input: serde_json::json!({ "command": "echo fictional" }),
                    answers: None,
                },
                None,
            )
        );
    }

    #[rstest::rstest]
    fn terminal_resolution_ends_wait_without_a_hook_decision(pending_bash_request: TempDir) {
        let connection =
            open_connection(pending_bash_request.path()).expect("database should open");
        let mut session = read_session_strict(&connection, "session-cobalt")
            .expect("session should load")
            .expect("session should exist");
        session.pending_permission_agent_ids.clear();
        session.pending_permission_request_ids.clear();
        super::super::super::save_session_to(pending_bash_request.path(), &session)
            .expect("session should be saved");
        let mut waiter =
            PermissionRequestWaiter::open(pending_bash_request.path()).expect("waiter should open");

        assert_eq!(
            waiter
                .expire_with_deny(
                    "session-cobalt",
                    MAIN_THREAD_AGENT_KEY,
                    "request-cobalt",
                    "automatic denial fixture",
                )
                .expect("request expiration should finish"),
            PermissionRequestWait::Finished,
        );
    }

    #[rstest::rstest]
    fn pending_poll_does_not_acquire_a_write_lock(pending_bash_request: TempDir) {
        let mut waiter =
            PermissionRequestWaiter::open(pending_bash_request.path()).expect("waiter should open");
        waiter
            .connection
            .busy_timeout(Duration::ZERO)
            .expect("poll should not wait for a writer");
        let mut writer =
            open_connection(pending_bash_request.path()).expect("database should open");
        let transaction = writer
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .expect("writer lock should be acquired");

        let wait = waiter
            .poll("session-cobalt", MAIN_THREAD_AGENT_KEY, "request-cobalt")
            .expect("read-only polling should work while a writer is active");
        transaction
            .commit()
            .expect("writer lock should be released");

        assert_eq!(wait, PermissionRequestWait::Pending);
    }

    #[rstest::rstest]
    fn expiring_a_pending_hook_request_returns_a_non_interrupting_deny(
        pending_bash_request: TempDir,
    ) {
        let mut waiter =
            PermissionRequestWaiter::open(pending_bash_request.path()).expect("waiter should open");
        let wait = waiter
            .expire_with_deny(
                "session-cobalt",
                MAIN_THREAD_AGENT_KEY,
                "request-cobalt",
                "timeout fixture",
            )
            .expect("request should expire with a deny");
        let request = permission_request_data(
            pending_bash_request.path(),
            "session-cobalt",
            "request-cobalt",
        )
        .expect("request should load after expiration");
        let connection =
            open_connection(pending_bash_request.path()).expect("database should open");
        let session = read_session_strict(&connection, "session-cobalt")
            .expect("session should load")
            .expect("session should exist");

        assert_eq!(
            (
                wait,
                request,
                session.pending_permission_agent_ids,
                session.pending_permission_request_ids,
                session.status,
            ),
            (
                PermissionRequestWait::Decision {
                    decision: PermissionRequestDecision::Deny {
                        message: "timeout fixture".to_string(),
                        interrupt: false,
                    },
                    tool_name: Some("Bash".to_string()),
                    tool_input: serde_json::json!({ "command": "echo fictional" }),
                    answers: None,
                },
                None,
                BTreeSet::new(),
                BTreeMap::new(),
                SessionStatus::Running,
            ),
        );
    }

    fn deny() -> PermissionRequestDecision {
        PermissionRequestDecision::Deny {
            message: "Rejected from watch-web.".to_string(),
            interrupt: false,
        }
    }

    /// A `saved_decision` of `None` lets the request expire.
    #[rstest::rstest]
    #[case::allowed(MAIN_THREAD_AGENT_KEY, Some(PermissionRequestDecision::Allow), &[], Some("Bash"))]
    #[case::denied(MAIN_THREAD_AGENT_KEY, Some(deny()), &[], None)]
    #[case::expired(MAIN_THREAD_AGENT_KEY, None, &[], None)]
    #[case::subagent_denied("agent-fixture", Some(deny()), &[], Some("Bash"))]
    #[case::subagent_expired("agent-fixture", None, &[], Some("Bash"))]
    #[case::denied_while_another_agent_waits(
        MAIN_THREAD_AGENT_KEY,
        Some(deny()),
        &["agent-other"],
        None,
    )]
    fn finishing_a_wait_removes_it_from_the_session(
        #[case] agent_key: &str,
        #[case] saved_decision: Option<PermissionRequestDecision>,
        #[case] other_agents: &[&str],
        #[case] expected_tool: Option<&str>,
    ) {
        let sessions_dir = sessions_dir();
        let waits = |agent_keys: &[&str]| {
            agent_keys
                .iter()
                .map(|key| (key.to_string(), format!("request-{key}")))
                .collect::<BTreeMap<_, _>>()
        };
        let mut session = session("session-cobalt");
        session.current_tool_name = Some("Bash".to_string());
        session.pending_permission_request_ids = waits(&[&[agent_key], other_agents].concat());
        session.pending_permission_agent_ids = session
            .pending_permission_request_ids
            .keys()
            .cloned()
            .collect();
        super::super::super::save_session_to(sessions_dir.path(), &session)
            .expect("session should be saved");
        let request_id = format!("request-{agent_key}");
        let connection = open_connection(sessions_dir.path()).expect("database should open");
        insert_permission_request(
            &connection,
            "session-cobalt",
            agent_key,
            &request_id,
            Some("Bash"),
            &serde_json::json!({"command": "echo fictional"}),
        )
        .expect("request should be registered");
        let mut waiter =
            PermissionRequestWaiter::open(sessions_dir.path()).expect("waiter should open");

        match saved_decision {
            Some(decision) => {
                resolve_permission_request(
                    sessions_dir.path(),
                    "session-cobalt",
                    agent_key,
                    &request_id,
                    &decision,
                )
                .expect("decision should be saved");
                waiter.poll("session-cobalt", agent_key, &request_id)
            }
            None => {
                waiter.expire_with_deny("session-cobalt", agent_key, &request_id, "timeout fixture")
            }
        }
        .expect("wait should finish");
        let session = read_session_strict(&connection, "session-cobalt")
            .expect("session should load")
            .expect("session should exist");

        let expected_status = if other_agents.is_empty() {
            SessionStatus::Running
        } else {
            SessionStatus::WaitingInput
        };
        assert_eq!(
            (
                session.pending_permission_agent_ids,
                session.pending_permission_request_ids,
                session.status,
                session.current_tool.as_deref(),
                session.current_tool_name.as_deref(),
            ),
            (
                other_agents.iter().map(|key| key.to_string()).collect(),
                waits(other_agents),
                expected_status,
                expected_tool,
                expected_tool,
            ),
        );
    }

    #[rstest::rstest]
    #[case::allowed(Some(PermissionRequestDecision::Allow), "approved")]
    #[case::denied(Some(deny()), "rejected")]
    #[case::expired(None, "no answer")]
    fn a_wait_that_the_hook_ends_keeps_its_outcome(
        pending_bash_request: TempDir,
        #[case] saved_decision: Option<PermissionRequestDecision>,
        #[case] expected: &str,
    ) {
        if let Some(decision) = saved_decision {
            resolve_permission_request(
                pending_bash_request.path(),
                "session-cobalt",
                MAIN_THREAD_AGENT_KEY,
                "request-cobalt",
                &decision,
            )
            .expect("decision should be saved");
        }
        PermissionRequestWaiter::open(pending_bash_request.path())
            .expect("waiter should open")
            .expire_with_deny(
                "session-cobalt",
                MAIN_THREAD_AGENT_KEY,
                "request-cobalt",
                "timeout fixture",
            )
            .expect("wait should finish");

        assert_eq!(settled(pending_bash_request.path()), [cobalt(expected)]);
    }

    // The session still names the request, so only the row itself says it ended.
    #[rstest::rstest]
    fn a_settled_request_reads_as_removed(pending_bash_request: TempDir) {
        let path = pending_bash_request.path();
        let connection = open_connection(path).expect("database should open");
        settle_permission_request(&connection, "session-cobalt", "request-cobalt", "approved")
            .expect("request should settle");
        let requests = [(
            MAIN_THREAD_AGENT_KEY.to_string(),
            "request-cobalt".to_string(),
        )];
        resolve_permission_requests_with_answers(path, "session-cobalt", &requests, &deny(), None)
            .expect("batch resolution should succeed");

        assert_eq!(
            (
                permission_request_data(path, "session-cobalt", "request-cobalt")
                    .expect("request should load"),
                permission_request_data_for_agents(path, "session-cobalt", &requests)
                    .expect("requests should load"),
                resolve_permission_request(
                    path,
                    "session-cobalt",
                    MAIN_THREAD_AGENT_KEY,
                    "request-cobalt",
                    &deny(),
                )
                .expect("resolution should succeed"),
                poll_request(path, "session-cobalt", "request-cobalt"),
                settled(path),
            ),
            (
                None,
                vec![None],
                PermissionRequestResolution::Missing,
                PermissionRequestWait::Finished,
                vec![cobalt("approved")],
            ),
        );
    }

    #[rstest::rstest]
    #[case::stopped(SessionStatus::Stopped)]
    #[case::paused(SessionStatus::Paused)]
    fn a_session_that_is_no_longer_waiting_ends_the_hook(#[case] status: SessionStatus) {
        let sessions_dir = sessions_dir();
        let mut session = session("session-cobalt");
        session.status = status;
        super::super::super::save_session_to(sessions_dir.path(), &session)
            .expect("session should be saved");

        assert_eq!(
            poll_request(sessions_dir.path(), "session-cobalt", "request-cobalt"),
            PermissionRequestWait::Finished,
        );
    }
}
