//! tq tasks referred to as `tq-<number>`, or by the UUID in their URL.

use std::collections::{HashMap, HashSet};

use lazy_regex::regex_is_match;
use serde::Serialize;

use super::super::session_enrichment::detected_tq_client;
use crate::infra::tq::TqTaskSummary;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct TaskReference {
    number: u32,
    title: String,
    state: TaskState,
    priority: Option<i32>,
    labels: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum TaskState {
    Todo,
    Completed,
    NotPlanned,
    Duplicate,
}

impl From<TqTaskSummary> for TaskReference {
    fn from(task: TqTaskSummary) -> Self {
        let state = match (task.status.as_deref(), task.status_reason.as_deref()) {
            (Some("completed"), Some("not_planned")) => TaskState::NotPlanned,
            (Some("completed"), Some("duplicate")) => TaskState::Duplicate,
            (Some("completed"), _) => TaskState::Completed,
            _ => TaskState::Todo,
        };
        Self {
            number: task.number,
            title: task.title,
            state,
            priority: task.priority,
            labels: task.labels,
        }
    }
}

/// A task that does not exist maps to `None`. Nothing is returned when tq cannot answer.
pub(super) async fn fetch(numbers: Vec<u32>) -> HashMap<u32, Option<TaskReference>> {
    let Ok(Some(client)) = detected_tq_client().await else {
        return HashMap::new();
    };
    let ids = numbers.iter().map(u32::to_string).collect::<HashSet<_>>();
    match client.list_tasks(&ids).await {
        Ok(tasks) => answers(&numbers, tasks),
        Err(error) => {
            tracing::warn!(%error, "failed to look up referenced tq tasks");
            HashMap::new()
        }
    }
}

fn answers(numbers: &[u32], tasks: Vec<TqTaskSummary>) -> HashMap<u32, Option<TaskReference>> {
    let mut answers = numbers
        .iter()
        .map(|&number| (number, None))
        .collect::<HashMap<_, _>>();
    answers.extend(
        tasks
            .into_iter()
            .map(|task| (task.number, Some(TaskReference::from(task)))),
    );
    answers
}

/// The number of the task that has a UUID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct TaskNumber {
    /// The UUID as it was asked for.
    id: String,
    number: u32,
}

/// A UUID of no task maps to `None`, as does one that tq would reject. Nothing else is
/// returned when tq cannot answer.
pub(super) async fn fetch_numbers(ids: Vec<String>) -> HashMap<String, Option<TaskNumber>> {
    // One malformed ID fails the whole `tq task list --ids` run.
    let (valid, invalid): (Vec<_>, Vec<_>) = ids.into_iter().partition(|id| is_task_id(id));
    let mut answers = invalid
        .into_iter()
        .map(|id| (id, None))
        .collect::<HashMap<_, _>>();
    if valid.is_empty() {
        return answers;
    }
    let Ok(Some(client)) = detected_tq_client().await else {
        return answers;
    };
    let lowercased = valid.iter().map(|id| id.to_ascii_lowercase()).collect();
    match client.list_tasks(&lowercased).await {
        Ok(tasks) => answers.extend(numbers_by_id(valid, &tasks)),
        Err(error) => tracing::warn!(%error, "failed to look up referenced tq task IDs"),
    }
    answers
}

/// The format of the IDs that `tq task list --ids` accepts.
fn is_task_id(id: &str) -> bool {
    regex_is_match!(
        r"^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$"i,
        id
    )
}

fn numbers_by_id(ids: Vec<String>, tasks: &[TqTaskSummary]) -> HashMap<String, Option<TaskNumber>> {
    ids.into_iter()
        .map(|id| {
            let answer = tasks
                .iter()
                .find(|task| task.id.eq_ignore_ascii_case(&id))
                .map(|task| TaskNumber {
                    id: id.clone(),
                    number: task.number,
                });
            (id, answer)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn task(number: u32, status: &str, status_reason: Option<&str>) -> TqTaskSummary {
        TqTaskSummary {
            id: format!("task-{number}"),
            number,
            title: format!("Sample task {number}"),
            status: Some(status.to_string()),
            status_reason: status_reason.map(str::to_string),
            updated_at: None,
            priority: Some(2),
            labels: vec!["sample".to_string()],
            project_id: None,
            github_links: Vec::new(),
        }
    }

    fn reference(number: u32, state: &str) -> serde_json::Value {
        json!({
            "number": number,
            "title": format!("Sample task {number}"),
            "state": state,
            "priority": 2,
            "labels": ["sample"],
        })
    }

    #[test]
    fn answers_each_requested_number_with_its_state() {
        let tasks = vec![
            task(1, "todo", None),
            task(2, "completed", Some("completed")),
            task(3, "completed", Some("not_planned")),
            task(4, "completed", Some("duplicate")),
        ];

        assert_eq!(
            serde_json::to_value(answers(&[1, 2, 3, 4, 5], tasks)).unwrap(),
            json!({
                "1": reference(1, "todo"),
                "2": reference(2, "completed"),
                "3": reference(3, "not_planned"),
                "4": reference(4, "duplicate"),
                "5": null,
            }),
        );
    }

    const TASK_ID: &str = "0198c0de-0000-7000-8000-00000000000a";
    const UNKNOWN_ID: &str = "0198c0de-0000-7000-8000-00000000000b";

    #[test]
    fn answers_each_requested_id_with_its_number() {
        let requested = TASK_ID.to_ascii_uppercase();
        let found = TqTaskSummary {
            id: TASK_ID.to_string(),
            ..task(1, "todo", None)
        };
        let ids = vec![requested.clone(), UNKNOWN_ID.to_string()];

        assert_eq!(
            serde_json::to_value(numbers_by_id(ids, &[found])).unwrap(),
            json!({
                requested.clone(): { "id": requested, "number": 1 },
                UNKNOWN_ID: null,
            }),
        );
    }

    #[rstest]
    #[case::lowercase(TASK_ID, true)]
    #[case::uppercase("0198C0DE-0000-7000-8000-00000000000A", true)]
    #[case::version_zero("0198c0de-0000-0000-8000-000000000001", false)]
    #[case::unknown_variant("0198c0de-0000-7000-c000-000000000001", false)]
    #[case::short("0198c0de-0000-7000-8000-00000000001", false)]
    #[case::number("12", false)]
    fn accepts_only_the_ids_that_tq_accepts(#[case] id: &str, #[case] expected: bool) {
        assert_eq!(is_task_id(id), expected);
    }

    #[tokio::test]
    async fn answers_a_malformed_id_as_missing_without_asking_tq() {
        assert_eq!(
            fetch_numbers(vec!["not-a-uuid".to_string()]).await,
            HashMap::from([("not-a-uuid".to_string(), None)]),
        );
    }
}
