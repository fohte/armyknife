//! tq CLI client.
//!
//! Shells out to the `tq` binary rather than speaking to the tq API
//! directly: `tq` already resolves its own base URL and Cloudflare Access
//! credentials (see the dotfiles `tq` wrapper), so this module never touches
//! either.

use std::collections::HashSet;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::error::{Result, TqError};
use super::events::TqEventSubscription;
use crate::infra::external_tool::ExternalTool;
use crate::infra::process;

mod blockers;
mod checklist;
mod session_task;
mod task_query;

pub use blockers::{TqGithubBlocker, TqGithubBlockerRef, TqTaskBlocker};
pub use checklist::{TqChecklist, TqChecklistItem, TqGithubLink, TqTaskState};
pub use session_task::TqCreatedTask;

const PROJECT_LIST_ARGS: &[&str] = &["project", "list", "--context", "all", "--status", "all"];
const SESSION_ARCHIVE_ARGS: &[&str] = &["session", "archive"];
const TASK_CREATE_ARGS: &[&str] = &["task", "create"];
const ARMYKNIFE_TASK_AUTHOR: &str = "armyknife";
const ALERT_TASK_TEMPLATE: &str = "メイン";

/// Claude Code's provider identifier in tq's agent-session schema. Always
/// this literal value for sessions armyknife manages.
const CLAUDE_CODE_PROVIDER: &str = "claude_code";

/// Upper bound on how long a single `tq` invocation may run. `tq` talks to a
/// Cloudflare-Access-gated backend over the network, so an unresponsive
/// backend must not leak a blocking-pool thread and child process on every
/// session-creation-triggered refetch.
pub(crate) const TQ_COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

/// A tq task's open/closed state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TqTaskStatus {
    #[default]
    Todo,
    Completed,
    /// Any status value this binary doesn't recognize yet (e.g.
    /// `in_progress`, or a future status `tq` adds) -- treated as open, not
    /// a parse failure. `#[serde(default)]` on `TqTask::status` only covers
    /// the key being *absent*; this covers the key being present with an
    /// unrecognized value.
    #[serde(other)]
    Other,
}

/// One tq task linked to an agent session.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TqTask {
    pub id: String,
    pub number: u32,
    pub title: String,
    /// When this task was linked to the session. Older `tq` binaries omit it.
    #[serde(default)]
    pub linked_at: Option<DateTime<Utc>>,
    /// The id of this task's direct parent, if any. Absent on older `tq`
    /// binaries that predate this field, so it must default to `None`
    /// rather than fail deserialization.
    #[serde(default)]
    pub parent_id: Option<String>,
    /// Defaults to `Todo` (open) on older `tq` binaries that predate this
    /// field, so a task with unknown status renders the same as an open one
    /// rather than failing deserialization.
    #[serde(default)]
    pub status: TqTaskStatus,
}

/// The tq tasks linked to a single agent session, as returned by
/// `tq session list`. A session with no linked tasks still appears, with an
/// empty `tasks` list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTasks {
    pub session_id: String,
    /// The parent session whose task links were copied when this session was
    /// created. Older `tq` responses omit this field.
    #[serde(default)]
    pub parent_session_id: Option<String>,
    pub tasks: Vec<TqTask>,
}

/// Minimal task metadata needed by task-scoped integrations.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TqTaskDetails {
    pub id: String,
    pub number: u32,
    #[serde(default)]
    pub blocked_by: Vec<TqTaskBlocker>,
    #[serde(default)]
    pub blocked_by_github_refs: Vec<TqGithubBlockerRef>,
    #[serde(default)]
    pub github_blockers: Vec<TqGithubBlocker>,
    #[serde(default)]
    pub github_links: Vec<TqGithubLink>,
    #[serde(default)]
    pub subtasks: Vec<TqSubtask>,
}

/// A nested task summary returned with `tq task get`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TqSubtask {
    pub id: String,
    pub number: u32,
    pub title: String,
    #[serde(default)]
    pub status: String,
}

/// A task returned by `tq task search`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TqTaskSearchResult {
    pub id: String,
    pub number: u32,
    pub title: String,
    #[serde(default)]
    pub status: String,
}

/// A task returned when resolving a GitHub URL through tq.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TqGithubResolvedTask {
    pub number: u32,
    pub title: String,
    pub status: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// Result of resolving a GitHub URL to a tq task.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TqGithubResolve {
    pub linked: bool,
    #[serde(default)]
    pub task: Option<TqGithubResolvedTask>,
}

/// Task fields used by the agent watch session list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TqTaskSummary {
    pub id: String,
    pub number: u32,
    pub title: String,
    #[serde(default)]
    pub status: Option<String>,
    /// Why a completed task was closed.
    #[serde(default)]
    pub status_reason: Option<String>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub priority: Option<i32>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub github_links: Vec<TqGithubLink>,
}

/// Minimal project metadata used to label tasks in agent watch.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TqProjectSummary {
    pub id: String,
    pub title: String,
}

pub struct TqClient;

/// Which open tasks [`TqClient::list_open_tasks`] asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TqOpenTasks {
    All,
    /// Passed to `tq task list --q`, which also interprets search syntax; an
    /// `is:completed` term overrides the open-only filter.
    Matching(String),
    Numbered(u32),
}

impl TqClient {
    /// Returns `None` when the `tq` binary isn't on `PATH` -- the tq
    /// integration is then simply skipped, not treated as an error.
    pub fn detect() -> Option<Self> {
        ExternalTool::Tq.is_available().then_some(Self)
    }

    /// Subscribes to changes streamed by `tq events`.
    pub fn subscribe_events(&self) -> TqEventSubscription {
        super::events::start_subscription()
    }

    /// Lists the tq-linked tasks for the given `session_ids`; only those
    /// sessions come back.
    pub async fn list_session_tasks(
        &self,
        session_ids: &HashSet<String>,
    ) -> Result<Vec<SessionTasks>> {
        if session_ids.is_empty() {
            return Ok(Vec::new());
        }

        let mut ids: Vec<String> = session_ids.iter().cloned().collect();
        ids.sort_unstable();
        let args = task_query::build_session_list_args(&ids);
        let join_result =
            tokio::task::spawn_blocking(move || task_query::run_session_list(&ids)).await;
        match join_result {
            Ok(result) => result,
            Err(e) => Err(TqError::command_failed(
                &args,
                format!("task panicked: {e}"),
                None,
            )),
        }
    }

    /// Lists details for the specified task IDs, including their priorities.
    pub async fn list_tasks(&self, task_ids: &HashSet<String>) -> Result<Vec<TqTaskSummary>> {
        if task_ids.is_empty() {
            return Ok(Vec::new());
        }

        let mut ids = task_ids.iter().cloned().collect::<Vec<_>>();
        ids.sort_unstable();
        let args = task_query::build_task_list_args(&ids);
        let join_result =
            tokio::task::spawn_blocking(move || task_query::run_task_list(&ids)).await;
        match join_result {
            Ok(result) => result,
            Err(e) => Err(TqError::command_failed(
                &args,
                format!("task panicked: {e}"),
                None,
            )),
        }
    }

    /// Lists up to 50 open tasks across contexts, most recently updated first.
    pub async fn list_open_tasks(&self, filter: &TqOpenTasks) -> Result<Vec<TqTaskSummary>> {
        let args = task_query::build_open_task_list_args(filter);
        let command_args = args.clone();
        let join_result =
            tokio::task::spawn_blocking(move || task_query::run_open_task_list(&command_args))
                .await;
        match join_result {
            Ok(result) => result,
            Err(error) => Err(TqError::command_failed(
                &args,
                format!("task panicked: {error}"),
                None,
            )),
        }
    }

    /// Lists the IDs of the agent sessions linked to a task. Fails for a task that does not
    /// exist.
    pub async fn list_task_session_ids(&self, number: u32) -> Result<Vec<String>> {
        let args = task_query::build_task_sessions_args(number);
        let command_args = args.clone();
        let join_result =
            tokio::task::spawn_blocking(move || task_query::run_task_sessions(&command_args)).await;
        match join_result {
            Ok(result) => result,
            Err(error) => Err(TqError::command_failed(
                &args,
                format!("task panicked: {error}"),
                None,
            )),
        }
    }

    /// Searches up to 50 open tasks across contexts, most recently updated first,
    /// for watch-web wait candidates.
    pub async fn search_tasks(&self, query: &str) -> Result<Vec<TqTaskSearchResult>> {
        let query = query.to_string();
        let args = task_query::build_task_search_args(&query);
        let command_args = args.clone();
        let join_result =
            tokio::task::spawn_blocking(move || task_query::run_task_search(&command_args)).await;
        match join_result {
            Ok(result) => result,
            Err(error) => Err(TqError::command_failed(
                &args,
                format!("task panicked: {error}"),
                None,
            )),
        }
    }

    /// Lists projects across contexts so linked tasks can be labeled consistently.
    pub async fn list_projects(&self) -> Result<Vec<TqProjectSummary>> {
        let args = PROJECT_LIST_ARGS;
        let join_result = tokio::task::spawn_blocking(run_project_list).await;
        match join_result {
            Ok(result) => result,
            Err(e) => Err(TqError::command_failed(
                args,
                format!("task panicked: {e}"),
                None,
            )),
        }
    }

    /// Resolves `task_id`'s web page URL via `tq task url` -- tq's own base
    /// URL stays inside `tq` (see module docs); this module only ever sees
    /// the finished URL string.
    pub async fn task_url(&self, task_id: &str) -> Result<String> {
        let id = task_id.to_string();
        let join_result = tokio::task::spawn_blocking(move || run_task_url(&id)).await;
        match join_result {
            Ok(result) => result,
            Err(e) => Err(TqError::command_failed(
                &["task", "url", task_id],
                format!("task panicked: {e}"),
                None,
            )),
        }
    }

    /// Archives tq's record of a Claude Code agent session by session_id.
    /// Best-effort: the caller (see `agent::archive_tq_session_detached`)
    /// treats any error here as non-fatal.
    pub fn archive_session(&self, session_id: &str) -> Result<()> {
        let args = build_session_archive_args(session_id);
        let mut command = ExternalTool::Tq.command();
        command.args(&args);

        let output = process::run_with_timeout(command, TQ_COMMAND_TIMEOUT)
            .map_err(|e| TqError::command_failed(&args, e.to_string(), None))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(TqError::command_failed(
                &args,
                "command exited with non-zero status",
                Some(stderr),
            ));
        }

        Ok(())
    }

    /// Creates a personal task for an automatic rollback alert.
    pub fn create_alert_task(&self, title: &str, description: &str) -> Result<()> {
        let args = build_alert_task_args(title, description);
        run_tq_command(&args)?;
        Ok(())
    }
}

fn build_session_archive_args(session_id: &str) -> Vec<String> {
    let mut args: Vec<String> = SESSION_ARCHIVE_ARGS.iter().map(|s| s.to_string()).collect();
    args.push(CLAUDE_CODE_PROVIDER.to_string());
    args.push(session_id.to_string());
    args
}

fn build_alert_task_args(title: &str, description: &str) -> Vec<String> {
    let mut args = vec!["--author".to_owned(), ARMYKNIFE_TASK_AUTHOR.to_owned()];
    args.extend(TASK_CREATE_ARGS.iter().map(|arg| arg.to_string()));
    args.extend([
        title.to_owned(),
        "--template".to_owned(),
        ALERT_TASK_TEMPLATE.to_owned(),
        "--context".to_owned(),
        "personal".to_owned(),
        "--labels".to_owned(),
        "alert/armyknife,dev/armyknife".to_owned(),
        "--description".to_owned(),
        description.to_owned(),
    ]);
    args
}

fn run_tq_command(args: &[String]) -> Result<std::process::Output> {
    let mut command = ExternalTool::Tq.command();
    command.args(args);
    run_prepared_tq_command(command, args)
}

fn run_prepared_tq_command(
    command: std::process::Command,
    args: &[String],
) -> Result<std::process::Output> {
    let output = process::run_with_timeout(command, TQ_COMMAND_TIMEOUT)
        .map_err(|error| TqError::command_failed(args, error.to_string(), None))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(TqError::command_failed(
            args,
            "command exited with non-zero status",
            Some(stderr),
        ));
    }

    Ok(output)
}

fn parse_task_list(stdout: &str) -> Result<Vec<TqTaskSummary>> {
    Ok(serde_json::from_str(stdout)?)
}

fn run_project_list() -> Result<Vec<TqProjectSummary>> {
    let args = PROJECT_LIST_ARGS
        .iter()
        .map(|arg| arg.to_string())
        .collect::<Vec<_>>();
    let output = run_tq_command(&args)?;
    parse_project_list(&String::from_utf8_lossy(&output.stdout))
}

fn parse_project_list(stdout: &str) -> Result<Vec<TqProjectSummary>> {
    Ok(serde_json::from_str(stdout)?)
}

/// Runs `tq task url <task_id>` to completion and returns its trimmed
/// stdout (the task's web page URL). Blocking, so callers must run it via
/// [`tokio::task::spawn_blocking`].
fn run_task_url(task_id: &str) -> Result<String> {
    let args = ["task", "url", task_id];
    let mut command = ExternalTool::Tq.command();
    command.args(args);

    let output = process::run_with_timeout(command, TQ_COMMAND_TIMEOUT)
        .map_err(|e| TqError::command_failed(&args, e.to_string(), None))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(TqError::command_failed(
            &args,
            "command exited with non-zero status",
            Some(stderr),
        ));
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Pure parse step, isolated from the process spawn so it can be unit tested
/// with literal JSON fixtures instead of invoking the real `tq` binary.
fn parse_session_list(stdout: &str) -> Result<Vec<SessionTasks>> {
    Ok(serde_json::from_str(stdout)?)
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::rstest;

    use super::*;

    #[test]
    fn builds_a_work_alert_task_command() {
        assert_eq!(
            build_alert_task_args("Rollback alert", "A release failed"),
            vec![
                "--author",
                "armyknife",
                "task",
                "create",
                "Rollback alert",
                "--template",
                "メイン",
                "--context",
                "personal",
                "--labels",
                "alert/armyknife,dev/armyknife",
                "--description",
                "A release failed",
            ],
        );
    }

    #[test]
    fn parses_sessions_with_and_without_linked_tasks() {
        let json = indoc! {r#"
            [
              {
                "sessionId": "session-1",
                "parentSessionId": "session-parent",
                "tasks": [
                  {
                    "id": "task-uuid-1",
                    "number": 42,
                    "title": "Fix the bug",
                    "linkedAt": "2026-01-02T03:04:05.000Z",
                    "parentId": "task-uuid-parent"
                  },
                  { "id": "task-uuid-2", "number": 43, "title": "Parent task" }
                ]
              },
              {
                "sessionId": "session-2",
                "tasks": []
              }
            ]
        "#};

        let result = parse_session_list(json).unwrap();

        assert_eq!(
            result,
            vec![
                SessionTasks {
                    session_id: "session-1".to_string(),
                    parent_session_id: Some("session-parent".to_string()),
                    tasks: vec![
                        TqTask {
                            id: "task-uuid-1".to_string(),
                            number: 42,
                            title: "Fix the bug".to_string(),
                            linked_at: Some(
                                DateTime::parse_from_rfc3339("2026-01-02T03:04:05.000Z")
                                    .unwrap()
                                    .with_timezone(&Utc),
                            ),
                            parent_id: Some("task-uuid-parent".to_string()),
                            status: TqTaskStatus::Todo,
                        },
                        TqTask {
                            id: "task-uuid-2".to_string(),
                            number: 43,
                            title: "Parent task".to_string(),
                            linked_at: None,
                            parent_id: None,
                            status: TqTaskStatus::Todo,
                        },
                    ],
                },
                SessionTasks {
                    session_id: "session-2".to_string(),
                    parent_session_id: None,
                    tasks: vec![],
                },
            ]
        );
    }

    #[test]
    fn parses_task_priorities_without_requiring_tq_process() {
        let json = indoc! {r#"
            [
              { "id": "task-one", "number": 1, "title": "First task", "status": "completed", "statusReason": "not_planned", "updatedAt": "2026-10-01T00:00:00Z", "priority": 0, "labels": ["sample-label"], "projectId": "project-one", "githubLinks": [{ "id": "link-one", "kind": "pull_request", "owner": "example-owner", "repo": "example-repository", "number": 29 }] },
              { "id": "task-two", "number": 2, "title": "Second task" }
            ]
        "#};

        assert_eq!(
            parse_task_list(json).unwrap(),
            vec![
                TqTaskSummary {
                    id: "task-one".to_string(),
                    number: 1,
                    title: "First task".to_string(),
                    status: Some("completed".to_string()),
                    status_reason: Some("not_planned".to_string()),
                    updated_at: Some(
                        DateTime::parse_from_rfc3339("2026-10-01T00:00:00Z")
                            .expect("valid timestamp")
                            .with_timezone(&Utc),
                    ),
                    priority: Some(0),
                    labels: vec!["sample-label".to_string()],
                    project_id: Some("project-one".to_string()),
                    github_links: vec![TqGithubLink {
                        id: "link-one".to_string(),
                        kind: Some("pull_request".to_string()),
                        owner: Some("example-owner".to_string()),
                        repo: Some("example-repository".to_string()),
                        number: Some(29),
                        title: None,
                        url: None,
                        state: None,
                    }],
                },
                TqTaskSummary {
                    id: "task-two".to_string(),
                    number: 2,
                    title: "Second task".to_string(),
                    status: None,
                    status_reason: None,
                    updated_at: None,
                    priority: None,
                    labels: Vec::new(),
                    project_id: None,
                    github_links: Vec::new(),
                },
            ]
        );
    }

    #[test]
    fn parses_project_titles_without_requiring_tq_process() {
        let json = indoc! {r#"
            [
              { "id": "project-one", "title": "Example project" }
            ]
        "#};

        assert_eq!(
            parse_project_list(json).unwrap(),
            vec![TqProjectSummary {
                id: "project-one".to_string(),
                title: "Example project".to_string(),
            }],
        );
    }

    #[rstest]
    #[case::explicit_null(indoc! {r#"
        [
          {
            "sessionId": "session-1",
            "parentSessionId": null,
            "tasks": [
              { "id": "task-uuid-1", "number": 1, "title": "Task", "parentId": null }
            ]
          }
        ]
    "#})]
    #[case::key_absent(indoc! {r#"
        [
          {
            "sessionId": "session-1",
            "tasks": [
              { "id": "task-uuid-1", "number": 1, "title": "Task" }
            ]
          }
        ]
    "#})]
    fn parent_ids_default_to_none(#[case] json: &str) {
        let result = parse_session_list(json).unwrap();

        assert_eq!(
            result,
            vec![SessionTasks {
                session_id: "session-1".to_string(),
                parent_session_id: None,
                tasks: vec![TqTask {
                    id: "task-uuid-1".to_string(),
                    number: 1,
                    title: "Task".to_string(),
                    linked_at: None,
                    parent_id: None,
                    status: TqTaskStatus::Todo,
                }],
            }]
        );
    }

    #[rstest]
    #[case::todo("todo", TqTaskStatus::Todo)]
    #[case::completed("completed", TqTaskStatus::Completed)]
    #[case::unrecognized_value_falls_back_to_other("in_progress", TqTaskStatus::Other)]
    fn status_parses_known_values(#[case] status_json: &str, #[case] expected: TqTaskStatus) {
        let template = indoc! {r#"
            [
              {
                "sessionId": "session-1",
                "tasks": [
                  { "id": "task-uuid-1", "number": 1, "title": "Task", "status": "STATUS" }
                ]
              }
            ]
        "#};
        let json = template.replace("STATUS", status_json);

        let result = parse_session_list(&json).unwrap();

        assert_eq!(
            result,
            vec![SessionTasks {
                session_id: "session-1".to_string(),
                parent_session_id: None,
                tasks: vec![TqTask {
                    id: "task-uuid-1".to_string(),
                    number: 1,
                    title: "Task".to_string(),
                    linked_at: None,
                    parent_id: None,
                    status: expected,
                }],
            }]
        );
    }

    #[test]
    fn status_defaults_to_todo_when_absent() {
        let json = indoc! {r#"
            [
              {
                "sessionId": "session-1",
                "tasks": [
                  { "id": "task-uuid-1", "number": 1, "title": "Task" }
                ]
              }
            ]
        "#};

        let result = parse_session_list(json).unwrap();

        assert_eq!(
            result,
            vec![SessionTasks {
                session_id: "session-1".to_string(),
                parent_session_id: None,
                tasks: vec![TqTask {
                    id: "task-uuid-1".to_string(),
                    number: 1,
                    title: "Task".to_string(),
                    linked_at: None,
                    parent_id: None,
                    status: TqTaskStatus::Todo,
                }],
            }]
        );
    }

    #[test]
    fn parses_parent_session_id_and_ignores_unknown_fields() {
        // Session-level fields besides `sessionId`/`parentSessionId`/`tasks`
        // and task-level fields besides `id`/`number`/`title`/`linkedAt`/
        // `parentId`/`status` are ignored.
        let json = indoc! {r#"
            [
              {
                "id": "agent-session-uuid",
                "provider": "claude_code",
                "sessionId": "session-1",
                "parentSessionId": "session-parent",
                "context": "work",
                "cwd": "/path/to/project",
                "label": "Example label",
                "lastMessage": "Example last message",
                "customLabel": null,
                "startedAt": "2026-01-01T00:00:00.000Z",
                "lastActiveAt": "2026-01-01T01:00:00.000Z",
                "endedAt": null,
                "tasks": [
                  { "id": "task-uuid-1", "number": 1, "title": "Task", "status": "completed" }
                ]
              }
            ]
        "#};

        let result = parse_session_list(json).unwrap();

        assert_eq!(
            result,
            vec![SessionTasks {
                session_id: "session-1".to_string(),
                parent_session_id: Some("session-parent".to_string()),
                tasks: vec![TqTask {
                    id: "task-uuid-1".to_string(),
                    number: 1,
                    title: "Task".to_string(),
                    linked_at: None,
                    parent_id: None,
                    status: TqTaskStatus::Completed,
                }],
            }]
        );
    }

    #[test]
    fn invalid_json_is_an_error() {
        let result = parse_session_list("not json");

        assert!(result.is_err());
    }

    #[test]
    fn build_session_archive_args_uses_claude_code_provider() {
        assert_eq!(
            build_session_archive_args("session-1"),
            vec!["session", "archive", "claude_code", "session-1"],
        );
    }
}
