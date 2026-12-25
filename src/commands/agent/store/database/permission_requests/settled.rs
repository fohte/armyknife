use anyhow::Result;
use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;

/// A wait that ended, kept so that watch-web can say how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SettledPermissionRequest {
    pub(crate) request_id: String,
    /// `approved`, `rejected`, or `no answer`.
    pub(crate) outcome: String,
    pub(crate) settled_at: String,
}

/// A tool that an agent finished running, as its `PostToolUse` reports it.
pub(crate) struct RanTool<'a> {
    pub(crate) agent_key: &'a str,
    pub(crate) tool_name: &'a str,
    pub(crate) tool_input: &'a Value,
}

const SETTLED_RETENTION: TimeDelta = TimeDelta::hours(1);

// One fixed width, so that the stored times compare as text.
fn timestamp(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Requests settled before this time are no longer kept.
pub(super) fn retention_cutoff() -> String {
    timestamp(Utc::now() - SETTLED_RETENTION)
}

pub(super) fn settle_permission_request(
    connection: &Connection,
    session_id: &str,
    request_id: &str,
    outcome: &str,
) -> rusqlite::Result<usize> {
    connection.execute(
        "UPDATE permission_request_decision
         SET outcome = ?1, settled_at = ?2
         WHERE session_id = ?3 AND request_id = ?4 AND settled_at IS NULL",
        params![outcome, timestamp(Utc::now()), session_id, request_id],
    )
}

/// Ends a wait that its hook did not end. It is kept only when `ran` shows that
/// the terminal approved it; otherwise nothing tells how it ended.
pub(crate) fn close_permission_request(
    connection: &Connection,
    session_id: &str,
    request_id: &str,
    ran: Option<&RanTool<'_>>,
) -> Result<()> {
    if let Some(ran) = ran {
        let request = connection
            .query_row(
                "SELECT tool_name, tool_input FROM permission_request_decision
                 WHERE session_id = ?1 AND agent_key = ?2 AND request_id = ?3
                     AND settled_at IS NULL",
                params![session_id, ran.agent_key, request_id],
                |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;
        if let Some((tool_name, tool_input)) = request
            && tool_name.as_deref() == Some(ran.tool_name)
        {
            let tool_input: Value = serde_json::from_str(&tool_input)?;
            // Sibling tools of the same agent also end the wait, so the input has
            // to match. Codex adds a `description` only to the request, and the
            // input of `ExitPlanMode` is not known to be the same in both events.
            if ran.tool_name == "ExitPlanMode"
                || tool_input
                    .get("command")
                    .is_some_and(|command| Some(command) == ran.tool_input.get("command"))
                || &tool_input == ran.tool_input
            {
                settle_permission_request(connection, session_id, request_id, "approved")?;
                return Ok(());
            }
        }
    }
    connection.execute(
        "DELETE FROM permission_request_decision
         WHERE session_id = ?1 AND request_id = ?2 AND settled_at IS NULL",
        params![session_id, request_id],
    )?;
    Ok(())
}

pub(crate) fn settled_permission_requests_from_connection(
    connection: &Connection,
    session_id: &str,
) -> Result<Vec<SettledPermissionRequest>> {
    super::super::validate_session_id(session_id)?;
    let mut statement = connection.prepare(
        "SELECT request_id, outcome, settled_at FROM permission_request_decision
         WHERE session_id = ?1 AND settled_at IS NOT NULL
         ORDER BY settled_at, request_id",
    )?;
    let requests = statement
        .query_map([session_id], |row| {
            Ok(SettledPermissionRequest {
                request_id: row.get(0)?,
                outcome: row.get(1)?,
                settled_at: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(requests)
}

#[cfg(test)]
pub(super) mod tests {
    use std::path::Path;

    use serde_json::json;
    use tempfile::TempDir;

    use super::super::super::open_connection;
    use super::super::{insert_permission_request, permission_request_data};
    use super::*;
    use crate::commands::agent::store::WatchWebReadStore;
    use crate::commands::agent::types::MAIN_THREAD_AGENT_KEY;

    pub(in super::super) fn settled(sessions_dir: &Path) -> Vec<(String, String)> {
        WatchWebReadStore::open(sessions_dir)
            .settled_permission_requests("session-cobalt")
            .expect("settled requests should load")
            .into_iter()
            .map(|request| (request.request_id, request.outcome))
            .collect()
    }

    pub(in super::super) fn cobalt(outcome: &str) -> (String, String) {
        ("request-cobalt".to_string(), outcome.to_string())
    }

    fn register(sessions_dir: &TempDir, tool_name: &str, tool_input: &Value) -> Connection {
        let connection = open_connection(sessions_dir.path()).expect("database should open");
        insert_permission_request(
            &connection,
            "session-cobalt",
            MAIN_THREAD_AGENT_KEY,
            "request-cobalt",
            Some(tool_name),
            tool_input,
        )
        .expect("request should be registered");
        connection
    }

    #[rstest::rstest]
    #[case::same_command(
        "Bash",
        json!({"command": "echo fictional", "description": "Why it asks"}),
        MAIN_THREAD_AGENT_KEY,
        Some(("Bash", json!({"command": "echo fictional"}))),
        true,
    )]
    #[case::same_input(
        "Write",
        json!({"file_path": "/tmp/example/a"}),
        MAIN_THREAD_AGENT_KEY,
        Some(("Write", json!({"file_path": "/tmp/example/a"}))),
        true,
    )]
    #[case::plan(
        "ExitPlanMode",
        json!({"plan": "Sample plan"}),
        MAIN_THREAD_AGENT_KEY,
        Some(("ExitPlanMode", json!({}))),
        true,
    )]
    #[case::other_command(
        "Bash",
        json!({"command": "echo fictional"}),
        MAIN_THREAD_AGENT_KEY,
        Some(("Bash", json!({"command": "echo other"}))),
        false,
    )]
    #[case::other_input(
        "Write",
        json!({"file_path": "/tmp/example/a"}),
        MAIN_THREAD_AGENT_KEY,
        Some(("Write", json!({"file_path": "/tmp/example/b"}))),
        false,
    )]
    #[case::other_tool(
        "Bash",
        json!({"command": "echo fictional"}),
        MAIN_THREAD_AGENT_KEY,
        Some(("Monitor", json!({"command": "echo fictional"}))),
        false,
    )]
    #[case::other_agent(
        "Bash",
        json!({"command": "echo fictional"}),
        "agent-fixture",
        Some(("Bash", json!({"command": "echo fictional"}))),
        false,
    )]
    #[case::no_finished_tool(
        "Bash",
        json!({"command": "echo fictional"}),
        MAIN_THREAD_AGENT_KEY,
        None,
        false,
    )]
    fn a_wait_closed_outside_the_hook_is_kept_only_when_its_tool_ran(
        #[case] requested_tool: &str,
        #[case] requested_input: Value,
        #[case] ran_agent_key: &str,
        #[case] ran: Option<(&str, Value)>,
        #[case] approved: bool,
    ) {
        let sessions_dir = tempfile::tempdir().expect("temporary directory should be created");
        let connection = register(&sessions_dir, requested_tool, &requested_input);
        let ran = ran.as_ref().map(|(tool_name, tool_input)| RanTool {
            agent_key: ran_agent_key,
            tool_name,
            tool_input,
        });

        close_permission_request(
            &connection,
            "session-cobalt",
            "request-cobalt",
            ran.as_ref(),
        )
        .expect("request should close");

        let expected = if approved {
            vec![cobalt("approved")]
        } else {
            Vec::new()
        };
        assert_eq!(
            (
                settled(sessions_dir.path()),
                permission_request_data(sessions_dir.path(), "session-cobalt", "request-cobalt")
                    .expect("request should load"),
            ),
            (expected, None),
        );
    }

    #[rstest::rstest]
    #[case::recent(TimeDelta::minutes(59), true)]
    #[case::old(TimeDelta::minutes(61), false)]
    fn the_next_request_removes_only_old_settled_requests(
        #[case] age: TimeDelta,
        #[case] kept: bool,
    ) {
        let sessions_dir = tempfile::tempdir().expect("temporary directory should be created");
        let connection = register(&sessions_dir, "Bash", &json!({"command": "echo fictional"}));
        settle_permission_request(&connection, "session-cobalt", "request-cobalt", "approved")
            .expect("request should settle");
        connection
            .execute(
                "UPDATE permission_request_decision SET settled_at = ?1",
                [timestamp(Utc::now() - age)],
            )
            .expect("request should be aged");

        insert_permission_request(
            &connection,
            "session-cobalt",
            MAIN_THREAD_AGENT_KEY,
            "request-next",
            Some("Bash"),
            &json!({"command": "echo next"}),
        )
        .expect("next request should be registered");

        let expected = if kept {
            vec![cobalt("approved")]
        } else {
            Vec::new()
        };
        assert_eq!(settled(sessions_dir.path()), expected);
    }
}
