//! tq tasks referred to as `tq-<number>`.

use std::collections::{HashMap, HashSet};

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

#[cfg(test)]
mod tests {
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
}
