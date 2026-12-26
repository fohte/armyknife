use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::to_bytes;
use axum::http::StatusCode;
use rstest::rstest;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::super::session_task::{SessionTaskOperations, SessionTaskState};
use super::{ActionContext, action_context, post, session};
use crate::commands::agent::store;
use crate::commands::agent::tq_session_tasks::SessionTask;
use crate::commands::agent::types::Engine;
use crate::commands::agent::watch_web::session_enrichment::SessionEnrichmentCache;
use crate::commands::agent::watch_web::session_state::{LinkedTqTask, TqOperation};
use crate::infra::tq::TqSessionProvider;

#[derive(Default)]
struct FakeSessionTasks {
    existing: Option<LinkedTqTask>,
    link_fails: bool,
    // Fails the cache's refetch after a link, not a tq call of this fake.
    refresh_fails: bool,
    calls: Mutex<Vec<Value>>,
}

impl SessionTaskOperations for FakeSessionTasks {
    fn find(
        &self,
        session_id: String,
        primary_task_id: Option<String>,
    ) -> TqOperation<Option<LinkedTqTask>> {
        if let Some(primary_task_id) = primary_task_id {
            self.calls
                .lock()
                .unwrap()
                .push(json!({ "find": { "primaryTaskId": primary_task_id } }));
        }
        // A task is found once this fake has linked one.
        let linked = !self.link_fails
            && self
                .calls
                .lock()
                .unwrap()
                .iter()
                .any(|call| call["link"]["sessionId"] == session_id.as_str());
        let task = self.existing.clone().or_else(|| linked.then(sample_task));
        Box::pin(async move { Ok(task) })
    }

    fn create(&self, title: String, label: Option<String>) -> TqOperation<LinkedTqTask> {
        self.calls
            .lock()
            .unwrap()
            .push(json!({ "create": { "title": title, "label": label } }));
        Box::pin(async {
            // The paused clock advances only once a concurrent request is waiting.
            tokio::time::sleep(Duration::from_secs(1)).await;
            Ok(sample_task())
        })
    }

    fn link(
        &self,
        provider: TqSessionProvider,
        session_id: String,
        task_id: String,
    ) -> TqOperation<()> {
        self.calls.lock().unwrap().push(json!({ "link": {
            "provider": format!("{provider:?}"),
            "sessionId": session_id,
            "taskId": task_id,
        } }));
        let link_fails = self.link_fails;
        Box::pin(async move {
            anyhow::ensure!(!link_fails, "fixture link failure");
            Ok(())
        })
    }
}

fn sample_task() -> LinkedTqTask {
    LinkedTqTask {
        id: "sample-task-id".to_owned(),
        number: 7,
    }
}

fn cached_task() -> SessionTask {
    SessionTask {
        task_id: "sample-task-id".to_owned(),
        task_number: 7,
        task_title: "Sample title".to_owned(),
        parent_task_id: None,
        is_closed: false,
    }
}

/// Sends the requests concurrently and returns each response, the tq calls, and the cached links.
async fn send(
    mut context: ActionContext,
    engine: Engine,
    fake: FakeSessionTasks,
    requests: Vec<Value>,
) -> (Vec<(StatusCode, Value)>, Vec<Value>, Vec<SessionTask>) {
    let mut sample_session = session("sample-session");
    sample_session.engine = engine;
    context.save_session(&sample_session);
    let failed_link_ids = fake
        .refresh_fails
        .then(|| "sample-session".to_owned())
        .into_iter()
        .collect();
    let fake = Arc::new(fake);
    context.session_tasks = SessionTaskState::new(fake.clone());
    let cache = SessionEnrichmentCache::with_session_tasks(
        context.resume_updates.clone(),
        HashMap::from([("sample-session".to_owned(), vec![cached_task()])]),
        HashSet::new(),
        failed_link_ids,
    );
    let router = context.router_with_pull_request_cache(cache.clone());
    let responses = futures_util::future::join_all(requests.into_iter().map(|request| {
        let router = router.clone();
        async move {
            let response = router
                .oneshot(post("/sessions/sample-session/task", request))
                .await
                .unwrap();
            let status = response.status();
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            (status, serde_json::from_slice(&body).unwrap())
        }
    }))
    .await;
    let links = cache
        .cached_task_metadata()
        .await
        .links
        .remove("sample-session")
        .unwrap_or_default();
    let calls = fake.calls.lock().unwrap().clone();
    (responses, calls, links)
}

fn create_request() -> Value {
    json!({ "type": "create", "title": " Sample title " })
}

fn create_call(label: Option<&str>) -> Value {
    json!({ "create": { "title": " Sample title ", "label": label } })
}

fn link_call(provider: &str, task_id: &str) -> Value {
    json!({ "link": {
        "provider": provider,
        "sessionId": "sample-session",
        "taskId": task_id,
    } })
}

fn created() -> (StatusCode, Value) {
    (
        StatusCode::OK,
        json!({ "taskId": "sample-task-id", "taskNumber": 7 }),
    )
}

#[rstest]
#[case::claude_in_a_repository(
    Engine::Claude,
    "ClaudeCode",
    Some(("sample-owner".to_owned(), "sample-repo".to_owned())),
    Some("dev/sample-repo"),
)]
#[case::codex_outside_a_repository(Engine::Codex, "Codex", None, None)]
#[tokio::test(start_paused = true)]
async fn creates_one_task_for_concurrent_requests(
    mut action_context: ActionContext,
    #[case] engine: Engine,
    #[case] provider: &str,
    #[case] repo_identity: Option<(String, String)>,
    #[case] label: Option<&str>,
) {
    action_context.repo_identity = repo_identity;

    let actual = send(
        action_context,
        engine,
        FakeSessionTasks::default(),
        vec![create_request(), create_request()],
    )
    .await;

    assert_eq!(
        actual,
        (
            vec![created(), created()],
            vec![create_call(label), link_call(provider, "sample-task-id")],
            vec![cached_task()],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn returns_the_task_the_session_already_has(action_context: ActionContext) {
    let fake = FakeSessionTasks {
        existing: Some(sample_task()),
        ..FakeSessionTasks::default()
    };

    let actual = send(action_context, Engine::Claude, fake, vec![create_request()]).await;

    assert_eq!(actual, (vec![created()], vec![], vec![cached_task()]));
}

#[rstest]
#[tokio::test]
async fn looks_up_the_task_with_the_saved_primary_task(action_context: ActionContext) {
    let sessions_dir = action_context.temp_dir.path().join("sessions");
    action_context.save_session(&session("sample-session"));
    store::set_watch_web_primary_task_in(&sessions_dir, "sample-session", "sample-primary-id")
        .unwrap();
    let fake = FakeSessionTasks {
        existing: Some(sample_task()),
        ..FakeSessionTasks::default()
    };

    let actual = send(action_context, Engine::Claude, fake, vec![create_request()]).await;

    assert_eq!(
        actual,
        (
            vec![created()],
            vec![json!({ "find": { "primaryTaskId": "sample-primary-id" } })],
            vec![cached_task()],
        ),
    );
}

#[rstest]
#[case::claude(Engine::Claude, "ClaudeCode")]
#[case::codex(Engine::Codex, "Codex")]
#[tokio::test]
async fn links_an_existing_task(
    action_context: ActionContext,
    #[case] engine: Engine,
    #[case] provider: &str,
) {
    let actual = send(
        action_context,
        engine,
        FakeSessionTasks::default(),
        vec![json!({ "type": "link", "taskId": "7" })],
    )
    .await;

    assert_eq!(
        actual,
        (
            vec![(StatusCode::OK, json!({ "ok": true }))],
            vec![link_call(provider, "7")],
            vec![cached_task()],
        ),
    );
}

#[rstest]
#[tokio::test(start_paused = true)]
async fn a_failed_link_names_the_created_task_without_creating_another(
    action_context: ActionContext,
) {
    let fake = FakeSessionTasks {
        link_fails: true,
        ..FakeSessionTasks::default()
    };

    let actual = send(
        action_context,
        Engine::Claude,
        fake,
        vec![create_request(), create_request()],
    )
    .await;

    let failed = (
        StatusCode::BAD_GATEWAY,
        json!({
            "error": "fixture link failure",
            "code": "task_link_failed",
            "taskId": "sample-task-id",
            "taskNumber": 7,
        }),
    );
    assert_eq!(
        actual,
        (
            vec![failed.clone(), failed],
            vec![
                create_call(None),
                link_call("ClaudeCode", "sample-task-id"),
                link_call("ClaudeCode", "sample-task-id"),
            ],
            vec![],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn a_link_succeeds_even_if_refetching_it_fails(action_context: ActionContext) {
    let fake = FakeSessionTasks {
        refresh_fails: true,
        ..FakeSessionTasks::default()
    };

    let actual = send(
        action_context,
        Engine::Claude,
        fake,
        vec![json!({ "type": "link", "taskId": "7" })],
    )
    .await;

    assert_eq!(
        actual,
        (
            vec![(StatusCode::OK, json!({ "ok": true }))],
            vec![link_call("ClaudeCode", "7")],
            vec![],
        ),
    );
}

#[rstest]
#[tokio::test]
async fn an_unknown_session_is_not_found(mut action_context: ActionContext) {
    let fake = Arc::new(FakeSessionTasks::default());
    action_context.session_tasks = SessionTaskState::new(fake.clone());

    let response = action_context
        .router()
        .oneshot(post("/sessions/missing-session/task", create_request()))
        .await
        .unwrap();

    let calls = fake.calls.lock().unwrap().clone();
    assert_eq!(
        (response.status(), calls),
        (StatusCode::NOT_FOUND, Vec::<Value>::new()),
    );
}

#[rstest]
#[case::title(json!({ "type": "create", "title": "  " }), "title cannot be empty")]
#[case::task_id(json!({ "type": "link", "taskId": "" }), "taskId cannot be empty")]
#[tokio::test]
async fn rejects_an_empty_value(
    action_context: ActionContext,
    #[case] request: Value,
    #[case] error: &str,
) {
    let actual = send(
        action_context,
        Engine::Claude,
        FakeSessionTasks::default(),
        vec![request],
    )
    .await;

    assert_eq!(
        actual,
        (
            vec![(StatusCode::BAD_REQUEST, json!({ "error": error }))],
            vec![],
            vec![],
        ),
    );
}
