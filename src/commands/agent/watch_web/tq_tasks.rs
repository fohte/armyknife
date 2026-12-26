use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::infra::tq::{TqClient, TqOpenTasks, TqProjectSummary, TqTaskSummary};

const MAX_TASKS: usize = 50;

type LookupFuture<T> = Pin<Box<dyn Future<Output = anyhow::Result<Vec<T>>> + Send>>;
type TaskLookup = Arc<dyn Fn(TqOpenTasks) -> LookupFuture<TqTaskSummary> + Send + Sync>;
type ProjectLookup = Arc<dyn Fn() -> LookupFuture<TqProjectSummary> + Send + Sync>;

pub(super) fn router() -> Router {
    router_with_lookups(
        Arc::new(|filter| Box::pin(async move { Ok(TqClient.list_open_tasks(&filter).await?) })),
        Arc::new(|| Box::pin(async { Ok(TqClient.list_projects().await?) })),
    )
}

fn router_with_lookups(tasks: TaskLookup, projects: ProjectLookup) -> Router {
    Router::new()
        .route("/tq-tasks", get(tq_tasks))
        .with_state(TqTasksState { tasks, projects })
}

#[derive(Clone)]
struct TqTasksState {
    tasks: TaskLookup,
    projects: ProjectLookup,
}

#[derive(Deserialize)]
struct TqTasksQuery {
    q: Option<String>,
}

#[derive(Serialize)]
struct TqTasksResponse {
    tasks: Vec<OpenTask>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenTask {
    id: String,
    number: u32,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    priority: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    updated_at: Option<DateTime<Utc>>,
}

async fn tq_tasks(
    State(state): State<TqTasksState>,
    Query(query): Query<TqTasksQuery>,
) -> Result<Json<TqTasksResponse>, StatusCode> {
    let text = query.q.as_deref().map(str::trim).filter(|q| !q.is_empty());
    let number = text.and_then(task_number);
    // tq does not match `tq-12` against task numbers, only digits with an optional `#`.
    let filter = match (number, text) {
        (Some(number), _) => TqOpenTasks::Matching(number.to_string()),
        (None, Some(text)) => TqOpenTasks::Matching(text.to_string()),
        (None, None) => TqOpenTasks::All,
    };

    // The list is ordered by update time and capped, so the task with that
    // number is fetched separately to lead it.
    let numbered = async {
        match number {
            Some(number) => (state.tasks)(TqOpenTasks::Numbered(number)).await,
            None => Ok(Vec::new()),
        }
    };
    let (numbered, listed, projects) =
        tokio::join!(numbered, (state.tasks)(filter), (state.projects)());
    let bad_gateway = |error: anyhow::Error| {
        tracing::warn!(%error, "failed to list open tq tasks");
        StatusCode::BAD_GATEWAY
    };
    let numbered = numbered.map_err(bad_gateway)?;
    let listed = listed.map_err(bad_gateway)?;
    let projects: HashMap<String, String> = projects
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "failed to list tq projects for open tasks");
            Vec::new()
        })
        .into_iter()
        .map(|project| (project.id, project.title))
        .collect();

    let mut seen = HashSet::new();
    let tasks = numbered
        .into_iter()
        .chain(listed)
        // Search syntax in `q` can ask tq for completed tasks.
        .filter(|task| task.status.as_deref() != Some("completed"))
        .filter(|task| seen.insert(task.id.clone()))
        .take(MAX_TASKS)
        .map(|task| OpenTask {
            project: task.project_id.and_then(|id| projects.get(&id).cloned()),
            id: task.id,
            number: task.number,
            title: task.title,
            priority: task.priority,
            updated_at: task.updated_at,
        })
        .collect();

    Ok(Json(TqTasksResponse { tasks }))
}

/// Reads `12`, `#12` and `tq-12` (any case) as a task number.
fn task_number(query: &str) -> Option<u32> {
    let query = query.to_ascii_lowercase();
    let digits = query
        .strip_prefix("tq-")
        .or_else(|| query.strip_prefix('#'))
        .unwrap_or(&query);
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    // tq stores numbers as 32-bit signed integers and fails on larger ones.
    digits.parse::<i32>().ok()?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use rstest::rstest;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;

    type Calls = Arc<Mutex<Vec<TqOpenTasks>>>;

    fn task(number: u32) -> TqTaskSummary {
        TqTaskSummary {
            id: format!("task-{number}"),
            number,
            title: format!("Sample task {number}"),
            status: Some("todo".to_string()),
            status_reason: None,
            updated_at: None,
            priority: None,
            labels: Vec::new(),
            project_id: None,
            github_links: Vec::new(),
        }
    }

    fn task_json(number: u32) -> Value {
        json!({
            "id": format!("task-{number}"),
            "number": number,
            "title": format!("Sample task {number}"),
            "updatedAt": null,
        })
    }

    fn tasks_json(numbers: impl IntoIterator<Item = u32>) -> Value {
        json!({ "tasks": numbers.into_iter().map(task_json).collect::<Vec<_>>() })
    }

    /// `None` makes the lookup fail. A number lookup answers only with the
    /// task of that number in `numbered`.
    fn router_with(
        listed: Option<Vec<TqTaskSummary>>,
        numbered: Option<Vec<TqTaskSummary>>,
        projects: Option<Vec<TqProjectSummary>>,
    ) -> (Router, Calls) {
        let calls = Calls::default();
        let recorded = Arc::clone(&calls);
        let router = router_with_lookups(
            Arc::new(move |filter| {
                let recorded = Arc::clone(&recorded);
                let call = filter.clone();
                let result = match filter {
                    TqOpenTasks::Numbered(number) => numbered.clone().map(|tasks| {
                        tasks
                            .into_iter()
                            .filter(|task| task.number == number)
                            .collect()
                    }),
                    TqOpenTasks::All | TqOpenTasks::Matching(_) => listed.clone(),
                };
                // Recorded on poll, so calls appear in the order they are awaited.
                Box::pin(async move {
                    recorded.lock().unwrap().push(call);
                    result.ok_or_else(|| anyhow::anyhow!("tq failed"))
                })
            }),
            Arc::new(move || {
                let result = projects.clone();
                Box::pin(async move { result.ok_or_else(|| anyhow::anyhow!("tq failed")) })
            }),
        );
        (router, calls)
    }

    async fn get_tasks(router: Router, uri: &str) -> (StatusCode, Value) {
        let response = router
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    fn detailed_task() -> TqTaskSummary {
        TqTaskSummary {
            updated_at: Some("2026-01-02T03:04:05Z".parse().unwrap()),
            priority: Some(1),
            project_id: Some("project-a".to_string()),
            ..task(1)
        }
    }

    #[rstest]
    #[case::with_project_titles(
        Some(vec![TqProjectSummary {
            id: "project-a".to_string(),
            title: "Sample project".to_string(),
        }]),
        json!({
            "id": "task-1",
            "number": 1,
            "title": "Sample task 1",
            "priority": 1,
            "project": "Sample project",
            "updatedAt": "2026-01-02T03:04:05Z",
        }),
    )]
    #[case::project_list_fails(
        None,
        json!({
            "id": "task-1",
            "number": 1,
            "title": "Sample task 1",
            "priority": 1,
            "updatedAt": "2026-01-02T03:04:05Z",
        }),
    )]
    #[tokio::test]
    async fn returns_open_tasks_in_tq_order(
        #[case] projects: Option<Vec<TqProjectSummary>>,
        #[case] first: Value,
    ) {
        let (router, _) = router_with(Some(vec![detailed_task(), task(2)]), None, projects);

        assert_eq!(
            get_tasks(router, "/tq-tasks").await,
            (StatusCode::OK, json!({ "tasks": [first, task_json(2)] })),
        );
    }

    #[rstest]
    #[case::no_query("/tq-tasks", vec![TqOpenTasks::All])]
    #[case::blank_query("/tq-tasks?q=%20%20", vec![TqOpenTasks::All])]
    #[case::text(
        "/tq-tasks?q=%20sample%20",
        vec![TqOpenTasks::Matching("sample".to_string())],
    )]
    #[case::number_like_text(
        "/tq-tasks?q=tq-",
        vec![TqOpenTasks::Matching("tq-".to_string())],
    )]
    #[case::signed_number(
        "/tq-tasks?q=-12",
        vec![TqOpenTasks::Matching("-12".to_string())],
    )]
    #[case::too_large_number(
        "/tq-tasks?q=2147483648",
        vec![TqOpenTasks::Matching("2147483648".to_string())],
    )]
    #[case::number(
        "/tq-tasks?q=12",
        vec![TqOpenTasks::Numbered(12), TqOpenTasks::Matching("12".to_string())],
    )]
    #[case::hash_number(
        "/tq-tasks?q=%2312",
        vec![TqOpenTasks::Numbered(12), TqOpenTasks::Matching("12".to_string())],
    )]
    #[case::prefixed_number(
        "/tq-tasks?q=TQ-12",
        vec![TqOpenTasks::Numbered(12), TqOpenTasks::Matching("12".to_string())],
    )]
    #[tokio::test]
    async fn asks_tq_for_what_the_query_means(
        #[case] uri: &str,
        #[case] expected: Vec<TqOpenTasks>,
    ) {
        let (router, calls) = router_with(Some(Vec::new()), Some(Vec::new()), Some(Vec::new()));

        let response = get_tasks(router, uri).await;

        assert_eq!(
            (response, calls.lock().unwrap().clone()),
            ((StatusCode::OK, tasks_json([])), expected),
        );
    }

    #[rstest]
    #[case::listed_lower(
        (1..=3).map(task).collect(),
        vec![task(3)],
        vec![3, 1, 2],
    )]
    #[case::beyond_the_limit(
        (100..150).map(task).collect(),
        vec![task(3)],
        std::iter::once(3).chain(100..149).collect(),
    )]
    #[case::no_open_task_of_that_number(
        (1..=2).map(task).collect(),
        Vec::new(),
        vec![1, 2],
    )]
    #[tokio::test]
    async fn puts_the_task_of_the_queried_number_first(
        #[case] listed: Vec<TqTaskSummary>,
        #[case] numbered: Vec<TqTaskSummary>,
        #[case] expected: Vec<u32>,
    ) {
        let (router, _) = router_with(Some(listed), Some(numbered), Some(Vec::new()));

        assert_eq!(
            get_tasks(router, "/tq-tasks?q=3").await,
            (StatusCode::OK, tasks_json(expected)),
        );
    }

    #[tokio::test]
    async fn leaves_out_completed_tasks_requested_by_search_syntax() {
        let completed = TqTaskSummary {
            status: Some("completed".to_string()),
            ..task(1)
        };
        let (router, _) = router_with(Some(vec![completed, task(2)]), None, Some(Vec::new()));

        assert_eq!(
            get_tasks(router, "/tq-tasks?q=is%3Acompleted").await,
            (StatusCode::OK, tasks_json([2])),
        );
    }

    #[rstest]
    #[case::list_fails("/tq-tasks", None, Some(Vec::new()))]
    #[case::number_lookup_fails("/tq-tasks?q=3", Some(Vec::new()), None)]
    #[tokio::test]
    async fn returns_bad_gateway_when_tasks_cannot_be_listed(
        #[case] uri: &str,
        #[case] listed: Option<Vec<TqTaskSummary>>,
        #[case] numbered: Option<Vec<TqTaskSummary>>,
    ) {
        let (router, _) = router_with(listed, numbered, Some(Vec::new()));

        assert_eq!(
            get_tasks(router, uri).await,
            (StatusCode::BAD_GATEWAY, Value::Null),
        );
    }
}
