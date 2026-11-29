use serde::{Deserialize, Deserializer};
use tokio::sync::Mutex;

use super::{Result, TqClient, TqError, TqTaskDetails, run_tq_command};

// `--blocked-by` replaces the full list, so serialize read-merge-write updates.
static TASK_BLOCKER_UPDATE_LOCK: Mutex<()> = Mutex::const_new(());

/// A tq task that blocks another task.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TqTaskBlocker {
    pub id: String,
    pub number: u32,
    pub title: String,
    pub status: String,
}

/// A GitHub issue or pull request that blocks a tq task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TqGithubBlocker {
    pub url: String,
    pub state: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum GithubBlockerValue {
    Url(String),
    Details(GithubBlockerDetails),
}

#[derive(Deserialize)]
struct GithubBlockerDetails {
    #[serde(alias = "ref", alias = "githubUrl")]
    url: String,
    #[serde(default)]
    state: Option<String>,
}

impl<'de> Deserialize<'de> for TqGithubBlocker {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        match GithubBlockerValue::deserialize(deserializer)? {
            GithubBlockerValue::Url(url) => Ok(Self { url, state: None }),
            GithubBlockerValue::Details(details) => Ok(Self {
                url: details.url,
                state: details.state,
            }),
        }
    }
}

impl TqClient {
    /// Adds a task number, task ID, or GitHub URL as a blocker without
    /// replacing blockers that are already attached to the task.
    pub async fn add_task_blocker(&self, task_id: &str, blocker: &str) -> Result<()> {
        let _guard = TASK_BLOCKER_UPDATE_LOCK.lock().await;
        let details = self.task_details(task_id).await?;
        let mut blockers = blocker_references(&details);
        if !contains_blocker(&details, &blockers, blocker) {
            blockers.push(blocker.to_string());
        }
        self.write_task_blockers(task_id, blockers).await
    }

    /// Removes a task number, task ID, or GitHub URL while preserving the
    /// task's other blockers.
    pub async fn remove_task_blocker(&self, task_id: &str, blocker: &str) -> Result<()> {
        let _guard = TASK_BLOCKER_UPDATE_LOCK.lock().await;
        let details = self.task_details(task_id).await?;
        let blockers = blocker_references(&details)
            .into_iter()
            .filter(|reference| !matches_blocker(&details, reference, blocker))
            .collect();
        self.write_task_blockers(task_id, blockers).await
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

fn blocker_references(details: &TqTaskDetails) -> Vec<String> {
    let mut references = Vec::new();
    for reference in details
        .blocked_by
        .iter()
        .map(|blocker| blocker.id.clone())
        .chain(details.blocked_by_github_refs.iter().cloned())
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
              "blockedByGithubRefs": ["https://github.com/example/project/issues/17"],
              "githubBlockers": [
                { "url": "https://github.com/example/project/issues/17", "state": "open" },
                { "url": "https://github.com/example/project/pull/23" }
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
                    status: "todo".to_string(),
                }],
                blocked_by_github_refs: vec![
                    "https://github.com/example/project/issues/17".to_string(),
                ],
                github_blockers: vec![
                    TqGithubBlocker {
                        url: "https://github.com/example/project/issues/17".to_string(),
                        state: Some("open".to_string()),
                    },
                    TqGithubBlocker {
                        url: "https://github.com/example/project/pull/23".to_string(),
                        state: None,
                    },
                ],
                github_links: Vec::new(),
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
        let mut blockers = blocker_references(&details);
        if !contains_blocker(
            &details,
            &blockers,
            "https://github.com/example/project/pull/23",
        ) {
            blockers.push("https://github.com/example/project/pull/23".to_string());
        }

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
        let blockers = blocker_references(&details)
            .into_iter()
            .filter(|reference| {
                !matches_blocker(
                    &details,
                    reference,
                    "https://github.com/example/project/issues/17",
                )
            })
            .collect::<Vec<_>>();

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
        let mut blockers = blocker_references(&details);
        if !contains_blocker(&details, &blockers, blocker) {
            blockers.push(blocker.to_string());
        }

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
        let blockers = blocker_references(&details)
            .into_iter()
            .filter(|reference| !matches_blocker(&details, reference, blocker))
            .collect::<Vec<_>>();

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
}
