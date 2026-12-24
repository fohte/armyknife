use serde::{Deserialize, Serialize};

use super::{Result, TQ_COMMAND_TIMEOUT, TqClient, TqError, process};
use crate::infra::external_tool::ExternalTool;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
/// A tq checklist with its top-level items.
pub struct TqChecklist {
    /// Stable checklist identifier.
    pub id: String,
    /// Checklist name shown in tq.
    pub name: String,
    #[serde(default)]
    /// Top-level checklist items.
    pub items: Vec<TqChecklistItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
/// One checklist item and its nested children.
pub struct TqChecklistItem {
    /// Stable item identifier.
    pub id: String,
    /// Item text.
    pub content: String,
    #[serde(default)]
    /// Timestamp set when the item was checked.
    pub checked_at: Option<String>,
    #[serde(default)]
    /// Linked GitHub record identifier, if one exists.
    pub github_link_id: Option<String>,
    #[serde(default)]
    /// Child checklist items.
    pub children: Vec<TqChecklistItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
/// GitHub metadata linked from a tq task.
pub struct TqGithubLink {
    /// Stable link identifier.
    pub id: String,
    #[serde(default)]
    /// Link kind, such as pull_request.
    pub kind: Option<String>,
    #[serde(default)]
    /// GitHub repository owner.
    pub owner: Option<String>,
    #[serde(default)]
    /// GitHub repository name.
    pub repo: Option<String>,
    #[serde(default)]
    /// Pull request or issue number.
    pub number: Option<u64>,
    #[serde(default)]
    /// Linked GitHub title.
    pub title: Option<String>,
    #[serde(default)]
    /// Linked GitHub URL.
    pub url: Option<String>,
    #[serde(default)]
    /// Last synchronized GitHub state.
    pub state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
/// What a wait on a task needs to know of it.
pub struct TqTaskState {
    /// Stable task identifier.
    pub id: String,
    /// Task title.
    pub title: String,
    /// Task status, such as completed.
    pub status: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TaskGithubLinks {
    #[serde(default)]
    github_links: Vec<TqGithubLink>,
}

impl TqClient {
    /// Resolves a GitHub URL to its linked tq task, if one exists.
    pub async fn resolve_github_url(&self, github_url: &str) -> Result<super::TqGithubResolve> {
        let args = build_github_resolve_args(github_url);
        let github_url = github_url.to_string();
        let join_result =
            tokio::task::spawn_blocking(move || run_github_resolve(&github_url)).await;
        match join_result {
            Ok(result) => result,
            Err(error) => Err(TqError::command_failed(
                &args,
                format!("task panicked: {error}"),
                None,
            )),
        }
    }

    /// Lists all checklists attached to a task.
    pub async fn list_checklists(&self, task_id: &str) -> Result<Vec<TqChecklist>> {
        let args = build_checklist_list_args(task_id);
        let task_id = task_id.to_string();
        let join_result = tokio::task::spawn_blocking(move || run_checklist_list(&task_id)).await;
        match join_result {
            Ok(result) => result,
            Err(error) => Err(TqError::command_failed(
                &args,
                format!("task panicked: {error}"),
                None,
            )),
        }
    }

    /// Links a pull request URL to a checklist item.
    pub async fn link_checklist_item(&self, item_id: &str, github_url: &str) -> Result<()> {
        let args = build_checklist_item_update_args(item_id, github_url);
        let command_args = args.clone();
        let join_result = tokio::task::spawn_blocking(move || run_tq_command(&command_args)).await;
        match join_result {
            Ok(result) => result,
            Err(error) => Err(TqError::command_failed(
                &args,
                format!("task panicked: {error}"),
                None,
            )),
        }
    }

    /// Lists GitHub links attached to a task.
    pub async fn task_github_links(&self, task_id: &str) -> Result<Vec<TqGithubLink>> {
        let args = build_task_get_args(task_id);
        let task_id = task_id.to_string();
        let join_result =
            tokio::task::spawn_blocking(move || run_task_github_links(&task_id)).await;
        match join_result {
            Ok(result) => result,
            Err(error) => Err(TqError::command_failed(
                &args,
                format!("task panicked: {error}"),
                None,
            )),
        }
    }

    /// The state of the task numbered `number`, or `None` when tq has no such task.
    pub async fn task_state(&self, number: u64) -> Result<Option<TqTaskState>> {
        let args = build_task_get_args(&number.to_string());
        let command_args = args.clone();
        let join_result =
            tokio::task::spawn_blocking(move || run_tq_json::<TqTaskState>(&command_args)).await;
        match join_result {
            Ok(result) => found_task(result),
            Err(error) => Err(TqError::command_failed(
                &args,
                format!("task panicked: {error}"),
                None,
            )),
        }
    }

    /// Fetches the stable ID and GitHub links for a task.
    pub async fn task_details(&self, task_id: &str) -> Result<super::TqTaskDetails> {
        let args = build_task_get_args(task_id);
        let task_id = task_id.to_string();
        let join_result = tokio::task::spawn_blocking(move || run_task_details(&task_id)).await;
        match join_result {
            Ok(result) => result,
            Err(error) => Err(TqError::command_failed(
                &args,
                format!("task panicked: {error}"),
                None,
            )),
        }
    }
}

fn build_checklist_list_args(task_id: &str) -> Vec<String> {
    vec![
        "checklist".to_string(),
        "list".to_string(),
        task_id.to_string(),
    ]
}

fn build_github_resolve_args(github_url: &str) -> Vec<String> {
    vec![
        "github".to_string(),
        "resolve".to_string(),
        github_url.to_string(),
    ]
}

fn build_checklist_item_update_args(item_id: &str, github_url: &str) -> Vec<String> {
    vec![
        "checklist".to_string(),
        "item".to_string(),
        "update".to_string(),
        item_id.to_string(),
        "--github".to_string(),
        github_url.to_string(),
    ]
}

fn build_task_get_args(task_id: &str) -> Vec<String> {
    vec!["task".to_string(), "get".to_string(), task_id.to_string()]
}

fn run_checklist_list(task_id: &str) -> Result<Vec<TqChecklist>> {
    run_tq_json(&build_checklist_list_args(task_id))
}

fn run_github_resolve(github_url: &str) -> Result<super::TqGithubResolve> {
    run_tq_json(&build_github_resolve_args(github_url))
}

fn run_task_github_links(task_id: &str) -> Result<Vec<TqGithubLink>> {
    let task: TaskGithubLinks = run_tq_json(&build_task_get_args(task_id))?;
    Ok(task.github_links)
}

fn run_task_details(task_id: &str) -> Result<super::TqTaskDetails> {
    run_tq_json(&build_task_get_args(task_id))
}

fn found_task(task: Result<TqTaskState>) -> Result<Option<TqTaskState>> {
    match task {
        Ok(task) => Ok(Some(task)),
        // tq exits with the same status for every failure.
        Err(TqError::CommandFailed(failed))
            if failed
                .stderr
                .as_deref()
                .is_some_and(|stderr| stderr.contains("Task not found (HTTP 404)")) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn run_tq_json<T: serde::de::DeserializeOwned>(args: &[String]) -> Result<T> {
    let output = run_tq_output(args)?;
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn run_tq_command(args: &[String]) -> Result<()> {
    run_tq_output(args).map(|_| ())
}

fn run_tq_output(args: &[String]) -> Result<std::process::Output> {
    let mut command = ExternalTool::Tq.command();
    command.args(args);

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

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::found(Ok("completed"), Ok(Some("completed")))]
    #[case::no_such_task(Err("Error: Task not found (HTTP 404)"), Ok(None))]
    #[case::other_failure(
        Err("Error: Unauthorized (HTTP 401)"),
        Err("tq task get 1 failed: command exited with non-zero status")
    )]
    fn tells_a_missing_task_from_a_failed_lookup(
        #[case] output: std::result::Result<&str, &str>,
        #[case] expected: std::result::Result<Option<&str>, &str>,
    ) {
        let output = output
            .map(|status| TqTaskState {
                id: "sample-task-id".to_string(),
                title: "Sample task".to_string(),
                status: status.to_string(),
            })
            .map_err(|stderr| {
                TqError::command_failed(
                    &build_task_get_args("1"),
                    "command exited with non-zero status",
                    Some(stderr.to_string()),
                )
            });

        let actual = found_task(output).map_err(|error| {
            error
                .to_string()
                .lines()
                .next()
                .map(str::to_string)
                .unwrap_or_default()
        });

        assert_eq!(
            actual.map(|task| task.map(|task| task.status)),
            expected
                .map(|status| status.map(str::to_string))
                .map_err(str::to_string),
        );
    }

    #[rstest]
    #[case::pull_request_url(
        "https://github.com/example/project/pull/17",
        vec![
            "github".to_string(),
            "resolve".to_string(),
            "https://github.com/example/project/pull/17".to_string(),
        ],
    )]
    fn builds_github_resolve_args(#[case] url: &str, #[case] expected: Vec<String>) {
        assert_eq!(build_github_resolve_args(url), expected);
    }

    #[rstest]
    #[case::linked_with_description(
        indoc! {r#"
            {
              "linked": true,
              "task": {
                "number": 42,
                "title": "Update sample settings",
                "status": "todo",
                "description": "- [ ] Add a sample setting"
              }
            }
        "#},
        crate::infra::tq::TqGithubResolve {
            linked: true,
            task: Some(crate::infra::tq::TqGithubResolvedTask {
                number: 42,
                title: "Update sample settings".to_string(),
                status: "todo".to_string(),
                description: Some("- [ ] Add a sample setting".to_string()),
            }),
        },
    )]
    fn parses_github_resolve_response(
        #[case] json: &str,
        #[case] expected: crate::infra::tq::TqGithubResolve,
    ) {
        assert_eq!(
            serde_json::from_str::<crate::infra::tq::TqGithubResolve>(json).unwrap(),
            expected
        );
    }

    #[test]
    fn builds_checklist_link_update_args() {
        assert_eq!(
            build_checklist_item_update_args(
                "sample-checklist-item",
                "https://github.com/acme/notify-api/pull/17",
            ),
            vec![
                "checklist",
                "item",
                "update",
                "sample-checklist-item",
                "--github",
                "https://github.com/acme/notify-api/pull/17",
            ],
        );
    }

    #[test]
    fn parses_nested_checklist_items_and_optional_progress_fields() {
        let json = indoc! {r#"
            [
              {
                "id": "checklist-1",
                "name": "Implementation",
                "items": [
                  {
                    "id": "batch-1",
                    "content": "Batch 1",
                    "children": [
                      {
                        "id": "item-1",
                        "content": "PR 1: Add a sample feature",
                        "checkedAt": null,
                        "githubLinkId": "link-1",
                        "children": []
                      }
                    ]
                  }
                ]
              }
            ]
        "#};

        assert_eq!(
            serde_json::from_str::<Vec<TqChecklist>>(json).unwrap(),
            vec![TqChecklist {
                id: "checklist-1".to_string(),
                name: "Implementation".to_string(),
                items: vec![TqChecklistItem {
                    id: "batch-1".to_string(),
                    content: "Batch 1".to_string(),
                    checked_at: None,
                    github_link_id: None,
                    children: vec![TqChecklistItem {
                        id: "item-1".to_string(),
                        content: "PR 1: Add a sample feature".to_string(),
                        checked_at: None,
                        github_link_id: Some("link-1".to_string()),
                        children: Vec::new(),
                    }],
                }],
            }],
        );
    }

    #[test]
    fn parses_github_links_needed_to_resolve_checklist_items() {
        let json = indoc! {r#"
            {
              "id": "task-1",
              "number": 58,
              "githubLinks": [
                {
                  "id": "link-1",
                  "kind": "pull_request",
                  "owner": "sample-org",
                  "repo": "sample-project",
                  "number": 17,
                  "title": "Add a sample feature",
                  "url": "https://github.com/sample-org/sample-project/pull/17",
                  "state": "open"
                }
              ],
              "subtasks": [
                { "id": "task-2", "number": 59, "title": "Complete a sample step", "status": "todo" }
              ]
            }
        "#};

        assert_eq!(
            serde_json::from_str::<super::super::TqTaskDetails>(json).unwrap(),
            super::super::TqTaskDetails {
                id: "task-1".to_string(),
                number: 58,
                blocked_by: Vec::new(),
                blocked_by_github_refs: Vec::new(),
                github_blockers: Vec::new(),
                github_links: vec![TqGithubLink {
                    id: "link-1".to_string(),
                    kind: Some("pull_request".to_string()),
                    owner: Some("sample-org".to_string()),
                    repo: Some("sample-project".to_string()),
                    number: Some(17),
                    title: Some("Add a sample feature".to_string()),
                    url: Some("https://github.com/sample-org/sample-project/pull/17".to_string()),
                    state: Some("open".to_string()),
                }],
                subtasks: vec![super::super::TqSubtask {
                    id: "task-2".to_string(),
                    number: 59,
                    title: "Complete a sample step".to_string(),
                    status: "todo".to_string(),
                }],
            },
        );
    }

    #[test]
    fn checklist_command_arguments_include_the_requested_task() {
        assert_eq!(
            build_checklist_list_args("task-1"),
            vec!["checklist", "list", "task-1"],
        );
    }

    #[test]
    fn task_command_arguments_include_the_requested_task() {
        assert_eq!(build_task_get_args("task-2"), vec!["task", "get", "task-2"],);
    }
}
