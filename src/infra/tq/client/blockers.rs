use serde::Deserialize;
use tokio::sync::Mutex;

use super::{Result, TqClient, TqError, TqTaskDetails, TqTaskStatus, run_tq_command};

// `--blocked-by` replaces the full list, so serialize read-merge-write updates.
static TASK_BLOCKER_UPDATE_LOCK: Mutex<()> = Mutex::const_new(());

/// A tq task that blocks another task.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TqTaskBlocker {
    pub id: String,
    pub number: u32,
    pub title: String,
    #[serde(default)]
    pub status: TqTaskStatus,
}

/// A GitHub issue or pull request that blocks a tq task.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TqGithubBlocker {
    pub url: String,
    pub state: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

/// A GitHub reference attached to the task as a blocker.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TqGithubBlockerRef {
    pub owner: String,
    pub repo: String,
    pub number: u64,
    pub url: String,
}

impl TqClient {
    /// Adds a task number, task ID, or GitHub URL as a blocker without
    /// replacing blockers that are already attached to the task.
    pub async fn add_task_blocker(&self, task_id: &str, blocker: &str) -> Result<()> {
        self.add_task_blockers(task_id, &[blocker.to_string()])
            .await
    }

    /// Adds multiple task numbers, task IDs, or GitHub URLs in one update.
    pub async fn add_task_blockers(&self, task_id: &str, blockers: &[String]) -> Result<()> {
        self.add_task_blockers_with_new(task_id, blockers)
            .await
            .map(|_| ())
    }

    /// Adds blockers and returns only references that were newly attached.
    pub async fn add_task_blockers_with_new(
        &self,
        task_id: &str,
        blockers: &[String],
    ) -> Result<Vec<String>> {
        let _guard = TASK_BLOCKER_UPDATE_LOCK.lock().await;
        let details = self.task_details(task_id).await?;
        let added = blockers_to_add(&details, blockers);
        self.write_task_blockers(task_id, blockers_after_adding(&details, blockers))
            .await?;
        Ok(added)
    }

    /// Removes a task number, task ID, or GitHub URL while preserving the
    /// task's other blockers.
    pub async fn remove_task_blocker(&self, task_id: &str, blocker: &str) -> Result<()> {
        let _guard = TASK_BLOCKER_UPDATE_LOCK.lock().await;
        let details = self.task_details(task_id).await?;
        self.write_task_blockers(task_id, blockers_after_removing(&details, blocker))
            .await
    }

    /// Removes multiple task numbers, task IDs, or GitHub URLs in one update.
    pub async fn remove_task_blockers(&self, task_id: &str, blockers: &[String]) -> Result<()> {
        if blockers.is_empty() {
            return Ok(());
        }
        let _guard = TASK_BLOCKER_UPDATE_LOCK.lock().await;
        let details = self.task_details(task_id).await?;
        self.write_task_blockers(task_id, blockers_after_removing_many(&details, blockers))
            .await
    }

    async fn write_task_blockers(&self, task_id: &str, blockers: Vec<String>) -> Result<()> {
        let args = build_task_blocker_update_args(task_id, &blockers);
        let command_args = args.clone();
        let join_result = tokio::task::spawn_blocking(move || run_tq_command(&command_args)).await;
        match join_result {
            Ok(result) => result.map(|_| ()),
            Err(error) => Err(TqError::command_failed(
                &args,
                format!("task panicked: {error}"),
                None,
            )),
        }
    }
}

fn blockers_after_adding(details: &TqTaskDetails, targets: &[String]) -> Vec<String> {
    let mut references = blocker_references(details);
    references.extend(blockers_to_add(details, targets));
    references
}

fn blockers_to_add(details: &TqTaskDetails, targets: &[String]) -> Vec<String> {
    let mut references = blocker_references(details);
    let mut added = Vec::new();
    for target in targets {
        if !contains_blocker(details, &references, target) {
            references.push(target.clone());
            added.push(target.clone());
        }
    }
    added
}

fn blockers_after_removing(details: &TqTaskDetails, blocker: &str) -> Vec<String> {
    blockers_after_removing_many(details, &[blocker.to_string()])
}

fn blockers_after_removing_many(details: &TqTaskDetails, blockers: &[String]) -> Vec<String> {
    blocker_references(details)
        .into_iter()
        .filter(|reference| {
            !blockers
                .iter()
                .any(|blocker| matches_blocker(details, reference, blocker))
        })
        .collect()
}

fn blocker_references(details: &TqTaskDetails) -> Vec<String> {
    let mut references = Vec::new();
    for reference in details
        .blocked_by
        .iter()
        .map(|blocker| blocker.id.clone())
        .chain(
            details
                .blocked_by_github_refs
                .iter()
                .map(|blocker| blocker.url.clone()),
        )
        .chain(
            details
                .github_blockers
                .iter()
                .map(|blocker| blocker.url.clone()),
        )
    {
        if !references.contains(&reference) {
            references.push(reference);
        }
    }
    references
}

fn contains_blocker(details: &TqTaskDetails, references: &[String], blocker: &str) -> bool {
    references
        .iter()
        .any(|reference| matches_blocker(details, reference, blocker))
}

fn matches_blocker(details: &TqTaskDetails, reference: &str, blocker: &str) -> bool {
    reference == blocker
        || details.blocked_by.iter().any(|task| {
            (reference == task.id || reference == task.number.to_string())
                && (blocker == task.id || blocker == task.number.to_string())
        })
}

fn build_task_blocker_update_args(task_id: &str, blockers: &[String]) -> Vec<String> {
    vec![
        "task".to_string(),
        "update".to_string(),
        task_id.to_string(),
        "--blocked-by".to_string(),
        blockers.join(","),
    ]
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::rstest;

    use super::*;

    #[test]
    fn parses_task_and_github_blockers_from_task_details() {
        let json = indoc! {r#"
            {
              "id": "task-current",
              "number": 41,
              "blockedBy": [
                { "id": "task-prerequisite", "number": 42, "title": "Prepare a component", "status": "todo" }
              ],
              "blockedByGithubRefs": [
                { "owner": "example", "repo": "project", "number": 17, "url": "https://github.com/example/project/issues/17" }
              ],
              "githubBlockers": [
                {
                  "id": "link-1", "owner": "example", "repo": "project", "number": 17,
                  "kind": "issue", "role": "blocker", "notifyEvents": [],
                  "url": "https://github.com/example/project/issues/17", "state": "open",
                  "title": "Resolve a sample issue", "lastSyncedAt": "2026-01-02T03:04:05.000Z"
                },
                {
                  "id": "link-2", "owner": "example", "repo": "project", "number": 23,
                  "kind": "pull_request", "role": "blocker", "notifyEvents": [],
                  "url": "https://github.com/example/project/pull/23", "state": "merged",
                  "title": "Merge a sample change", "lastSyncedAt": "2026-01-02T03:04:05.000Z"
                }
              ]
            }
        "#};

        assert_eq!(
            serde_json::from_str::<TqTaskDetails>(json).unwrap(),
            TqTaskDetails {
                id: "task-current".to_string(),
                number: 41,
                blocked_by: vec![TqTaskBlocker {
                    id: "task-prerequisite".to_string(),
                    number: 42,
                    title: "Prepare a component".to_string(),
                    status: TqTaskStatus::Todo,
                }],
                blocked_by_github_refs: vec![TqGithubBlockerRef {
                    owner: "example".to_string(),
                    repo: "project".to_string(),
                    number: 17,
                    url: "https://github.com/example/project/issues/17".to_string(),
                }],
                github_blockers: vec![
                    TqGithubBlocker {
                        url: "https://github.com/example/project/issues/17".to_string(),
                        state: "open".to_string(),
                        kind: Some("issue".to_string()),
                        title: Some("Resolve a sample issue".to_string()),
                    },
                    TqGithubBlocker {
                        url: "https://github.com/example/project/pull/23".to_string(),
                        state: "merged".to_string(),
                        kind: Some("pull_request".to_string()),
                        title: Some("Merge a sample change".to_string()),
                    },
                ],
                github_links: Vec::new(),
                subtasks: Vec::new(),
            },
        );
    }

    #[rstest]
    #[case::missing_status_defaults_to_todo(indoc! {r#"
        {
          "id": "task-current",
          "number": 50,
          "blockedBy": [
            { "id": "task-prerequisite", "number": 51, "title": "Complete a prerequisite" }
          ]
        }
    "#})]
    fn missing_task_blocker_status_defaults_to_todo(#[case] json: &str) {
        assert_eq!(
            serde_json::from_str::<TqTaskDetails>(json).unwrap(),
            TqTaskDetails {
                id: "task-current".to_string(),
                number: 50,
                blocked_by: vec![TqTaskBlocker {
                    id: "task-prerequisite".to_string(),
                    number: 51,
                    title: "Complete a prerequisite".to_string(),
                    status: TqTaskStatus::Todo,
                }],
                blocked_by_github_refs: Vec::new(),
                github_blockers: Vec::new(),
                github_links: Vec::new(),
                subtasks: Vec::new(),
            },
        );
    }

    #[test]
    fn adding_a_blocker_preserves_existing_blockers() {
        let details = serde_json::from_str::<TqTaskDetails>(indoc! {r#"
            {
              "id": "task-current",
              "number": 41,
              "blockedBy": [
                { "id": "task-prerequisite", "number": 42, "title": "Prepare a component", "status": "todo" }
              ],
              "githubBlockers": [
                { "url": "https://github.com/example/project/issues/17", "state": "open" }
              ]
            }
        "#})
        .unwrap();
        let blockers = blockers_after_adding(
            &details,
            &["https://github.com/example/project/pull/23".to_string()],
        );

        assert_eq!(
            build_task_blocker_update_args("task-current", &blockers),
            vec![
                "task",
                "update",
                "task-current",
                "--blocked-by",
                "task-prerequisite,https://github.com/example/project/issues/17,https://github.com/example/project/pull/23",
            ],
        );
    }

    #[test]
    fn adding_a_blocker_preserves_github_refs_from_task_details() {
        let details = serde_json::from_str::<TqTaskDetails>(indoc! {r#"
            {
              "id": "task-current",
              "number": 41,
              "blockedByGithubRefs": [
                { "owner": "example", "repo": "project", "number": 17, "url": "https://github.com/example/project/issues/17" }
              ]
            }
        "#})
        .unwrap();
        let blockers = blockers_after_adding(
            &details,
            &["https://github.com/example/project/pull/23".to_string()],
        );

        assert_eq!(
            build_task_blocker_update_args("task-current", &blockers),
            vec![
                "task",
                "update",
                "task-current",
                "--blocked-by",
                "https://github.com/example/project/issues/17,https://github.com/example/project/pull/23",
            ],
        );
    }

    #[rstest]
    #[case::task_number_and_github_url(vec![
        "53".to_string(),
        "https://github.com/sample-org/demo-repo/pull/18".to_string(),
    ])]
    fn adding_multiple_blockers_builds_one_complete_update(#[case] targets: Vec<String>) {
        let details = TqTaskDetails {
            id: "task-current".to_string(),
            number: 50,
            blocked_by: vec![TqTaskBlocker {
                id: "task-existing".to_string(),
                number: 51,
                title: "Sample prerequisite".to_string(),
                status: TqTaskStatus::Todo,
            }],
            blocked_by_github_refs: Vec::new(),
            github_blockers: Vec::new(),
            github_links: Vec::new(),
            subtasks: Vec::new(),
        };

        assert_eq!(
            build_task_blocker_update_args(
                "task-current",
                &blockers_after_adding(&details, &targets),
            ),
            vec![
                "task",
                "update",
                "task-current",
                "--blocked-by",
                "task-existing,53,https://github.com/sample-org/demo-repo/pull/18",
            ],
        );
    }

    #[test]
    fn removing_a_blocker_preserves_the_other_blockers() {
        let details = serde_json::from_str::<TqTaskDetails>(indoc! {r#"
            {
              "id": "task-current",
              "number": 41,
              "blockedBy": [
                { "id": "task-prerequisite", "number": 42, "title": "Prepare a component", "status": "todo" }
              ],
              "githubBlockers": [
                { "url": "https://github.com/example/project/issues/17", "state": "open" },
                { "url": "https://github.com/example/project/pull/23", "state": "merged" }
              ]
            }
        "#})
        .unwrap();
        let blockers =
            blockers_after_removing(&details, "https://github.com/example/project/issues/17");

        assert_eq!(
            build_task_blocker_update_args("task-current", &blockers),
            vec![
                "task",
                "update",
                "task-current",
                "--blocked-by",
                "task-prerequisite,https://github.com/example/project/pull/23",
            ],
        );
    }

    #[rstest]
    #[case::task_number("42")]
    #[case::task_id("task-prerequisite")]
    fn adding_an_existing_task_blocker_does_not_duplicate_it(#[case] blocker: &str) {
        let details = serde_json::from_str::<TqTaskDetails>(indoc! {r#"
            {
              "id": "task-current",
              "number": 41,
              "blockedBy": [
                { "id": "task-prerequisite", "number": 42, "title": "Prepare a component", "status": "todo" }
              ]
            }
        "#})
        .unwrap();
        let blockers = blockers_after_adding(&details, &[blocker.to_string()]);

        assert_eq!(
            build_task_blocker_update_args("task-current", &blockers),
            vec![
                "task",
                "update",
                "task-current",
                "--blocked-by",
                "task-prerequisite",
            ],
        );
    }

    #[rstest]
    #[case::task_number("42")]
    #[case::task_id("task-prerequisite")]
    fn removing_a_task_blocker_preserves_the_other_blockers(#[case] blocker: &str) {
        let details = serde_json::from_str::<TqTaskDetails>(indoc! {r#"
            {
              "id": "task-current",
              "number": 41,
              "blockedBy": [
                { "id": "task-prerequisite", "number": 42, "title": "Prepare a component", "status": "todo" }
              ],
              "githubBlockers": [
                { "url": "https://github.com/example/project/issues/17", "state": "open" }
              ]
            }
        "#})
        .unwrap();
        let blockers = blockers_after_removing(&details, blocker);

        assert_eq!(
            build_task_blocker_update_args("task-current", &blockers),
            vec![
                "task",
                "update",
                "task-current",
                "--blocked-by",
                "https://github.com/example/project/issues/17",
            ],
        );
    }

    #[test]
    fn adding_blockers_reports_only_references_that_were_not_already_present() {
        let details = serde_json::from_str::<TqTaskDetails>(indoc! {r#"
            {
              "id": "task-current",
              "number": 41,
              "blockedBy": [
                { "id": "task-prerequisite", "number": 42, "title": "Prepare a component", "status": "todo" }
              ]
            }
        "#})
        .unwrap();

        assert_eq!(
            blockers_to_add(
                &details,
                &[
                    "42".to_owned(),
                    "https://github.com/example/project/pull/23".to_owned(),
                ],
            ),
            vec!["https://github.com/example/project/pull/23".to_owned()],
        );
    }

    #[test]
    fn removing_the_last_blocker_passes_an_empty_value_to_clear_it() {
        let details = serde_json::from_str::<TqTaskDetails>(indoc! {r#"
            {
              "id": "task-current",
              "number": 41,
              "githubBlockers": [
                { "url": "https://github.com/example/project/issues/17", "state": "closed" }
              ]
            }
        "#})
        .unwrap();
        let blockers =
            blockers_after_removing(&details, "https://github.com/example/project/issues/17");

        assert_eq!(
            build_task_blocker_update_args("task-current", &blockers),
            vec!["task", "update", "task-current", "--blocked-by", ""],
        );
    }
}
