use std::collections::{HashMap, HashSet};
use std::future::Future;

use crate::commands::agent::tq_session_tasks::{
    build_all_tasks_by_session, fetch_session_tasks_with_parents, order_tasks_by_priority,
    task_priority_metadata,
};
use crate::infra::tq::{
    TqChangeEvent, TqChangeResource, TqClient, TqGithubLink, TqProjectSummary, TqTaskSummary,
};

use super::SessionTaskMetadata;
use super::task_projects::{fetch_project_names, fetch_task_projects};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct TqRefreshPlan {
    pub(super) refresh_all: bool,
    pub(super) refresh_session_links: bool,
    pub(super) refresh_projects: bool,
    pub(super) restrict_task_ids: bool,
    pub(super) refresh_requested_session_links: bool,
    pub(super) session_ids: HashSet<String>,
    pub(super) task_ids: HashSet<String>,
}

impl TqRefreshPlan {
    pub(super) fn full() -> Self {
        Self {
            refresh_all: true,
            ..Self::default()
        }
    }

    pub(super) fn include_event(&mut self, event: &TqChangeEvent) {
        match event.resource {
            TqChangeResource::AgentSession | TqChangeResource::Task | TqChangeResource::Github => {
                let task_ids = task_ids_from_tq_event(event);
                if task_ids.is_empty() {
                    if matches!(
                        event.resource,
                        TqChangeResource::Task | TqChangeResource::Github
                    ) && event.provider_session_ids.is_none()
                    {
                        self.refresh_all = true;
                    }
                } else {
                    self.refresh_session_links = true;
                    self.task_ids.extend(task_ids);
                }
                if event
                    .provider_session_ids
                    .as_ref()
                    .is_some_and(|session_ids| !session_ids.is_empty())
                {
                    self.refresh_session_links = true;
                }
            }
            TqChangeResource::Project => self.refresh_projects = true,
            TqChangeResource::Unknown => self.refresh_all = true,
            _ => {}
        }
    }

    pub(super) fn include_plan(&mut self, other: Self) {
        self.refresh_all |= other.refresh_all;
        self.refresh_session_links |= other.refresh_session_links;
        self.refresh_projects |= other.refresh_projects;
        self.restrict_task_ids &= other.restrict_task_ids;
        self.refresh_requested_session_links |= other.refresh_requested_session_links;
        self.session_ids.extend(other.session_ids);
        self.task_ids.extend(other.task_ids);
    }

    pub(super) fn is_full(&self) -> bool {
        self.refresh_all
    }
}

pub(super) fn task_ids_from_tq_event(event: &TqChangeEvent) -> HashSet<String> {
    let task_ids = event.task_ids.iter().flatten();
    let task_ids = if event.resource == TqChangeResource::AgentSession {
        task_ids.collect::<Vec<_>>()
    } else {
        event.id.iter().chain(task_ids).collect::<Vec<_>>()
    };
    task_ids
        .into_iter()
        .filter(|task_id| !task_id.is_empty())
        .cloned()
        .collect()
}

pub(super) async fn fetch_task_metadata<C: TaskMetadataClient>(
    client: &C,
    session_ids: HashSet<String>,
    previous: SessionTaskMetadata,
    refresh_plan: TqRefreshPlan,
) -> Result<SessionTaskMetadata, String> {
    let refresh_all = refresh_plan.is_full();
    let missing_session_ids = session_ids
        .iter()
        .filter(|session_id| !previous.links.contains_key(*session_id))
        .cloned()
        .collect::<HashSet<_>>();
    let session_ids_to_refresh = if refresh_all || refresh_plan.refresh_session_links {
        session_ids.clone()
    } else {
        missing_session_ids.clone()
    };
    let mut links = previous.links.clone();
    if !session_ids_to_refresh.is_empty() {
        let tq_sessions = client.list_session_tasks(&session_ids_to_refresh).await?;
        let mut refreshed_links = build_all_tasks_by_session(tq_sessions, &session_ids_to_refresh);
        for session_id in &session_ids_to_refresh {
            links.insert(
                session_id.clone(),
                refreshed_links.remove(session_id).unwrap_or_default(),
            );
        }
    }

    let mut project_names = previous.project_names.clone();
    if refresh_plan.refresh_projects {
        project_names = fetch_project_names(|| client.list_projects())
            .await
            .map_err(|error| {
                tracing::warn!(%error, "Failed to fetch agent watch tq projects");
                error
            })?;
    }

    let previously_linked_task_ids = previous
        .links
        .values()
        .flatten()
        .map(|task| task.task_id.clone())
        .collect::<HashSet<_>>();
    let newly_linked_task_ids = session_ids_to_refresh
        .iter()
        .filter_map(|session_id| links.get(session_id))
        .flatten()
        .map(|task| task.task_id.clone())
        .filter(|task_id| !previously_linked_task_ids.contains(task_id))
        .collect::<HashSet<_>>();
    let task_ids = if refresh_all {
        links
            .values()
            .flatten()
            .map(|task| task.task_id.clone())
            .collect::<HashSet<_>>()
    } else if refresh_plan.restrict_task_ids {
        let linked_task_ids = session_ids_to_refresh
            .iter()
            .filter_map(|session_id| links.get(session_id))
            .filter(|tasks| {
                tasks
                    .iter()
                    .any(|task| refresh_plan.task_ids.contains(&task.task_id))
            })
            .flatten()
            .map(|task| task.task_id.clone());
        refresh_plan
            .task_ids
            .iter()
            .cloned()
            .chain(linked_task_ids)
            .collect()
    } else {
        refresh_plan
            .task_ids
            .union(&newly_linked_task_ids)
            .cloned()
            .collect()
    };
    if task_ids.is_empty() {
        let task_projects = previous
            .task_project_ids
            .iter()
            .filter_map(|(task_id, project_id)| {
                project_names
                    .get(project_id)
                    .map(|name| (task_id.clone(), name.clone()))
            })
            .collect();
        return Ok(SessionTaskMetadata {
            links,
            project_names,
            task_projects,
            blockers: HashMap::new(),
            refreshed_task_ids: Some(HashSet::new()),
            ..previous
        });
    }

    let tasks = match client.list_tasks(&task_ids).await {
        Ok(tasks) => tasks,
        Err(error) => {
            tracing::warn!(%error, "Failed to fetch agent watch tq task metadata including GitHub links");
            let task_projects = previous
                .task_project_ids
                .iter()
                .filter_map(|(task_id, project_id)| {
                    project_names
                        .get(project_id)
                        .map(|name| (task_id.clone(), name.clone()))
                })
                .collect();
            return Ok(SessionTaskMetadata {
                links,
                project_names,
                task_projects,
                blockers: HashMap::new(),
                refreshed_task_ids: Some(HashSet::new()),
                task_details_refresh_failed: true,
                ..previous
            });
        }
    };
    let updated_at = task_update_timestamps(&tasks);
    let github_links = task_github_links(&tasks);
    let (priorities, priority_order) = task_priority_metadata(tasks.clone());
    order_tasks_by_priority(&mut links, &priority_order);
    let task_project_ids = tasks
        .iter()
        .filter_map(|task| {
            task.project_id
                .as_ref()
                .map(|project_id| (task.id.clone(), project_id.clone()))
        })
        .collect::<HashMap<_, _>>();
    let (task_projects, project_names) =
        fetch_task_projects(tasks, project_names, previous.task_projects, || {
            client.list_projects()
        })
        .await;

    Ok(SessionTaskMetadata {
        links,
        updated_at,
        priorities,
        priority_order,
        task_projects,
        task_project_ids,
        project_names,
        github_links,
        blockers: HashMap::new(),
        refreshed_task_ids: Some(task_ids),
        task_details_refresh_failed: false,
    })
}

pub(super) trait TaskMetadataClient: Sync {
    fn list_session_tasks<'a>(
        &'a self,
        session_ids: &'a HashSet<String>,
    ) -> impl Future<Output = Result<Vec<crate::infra::tq::SessionTasks>, String>> + Send + 'a;

    fn list_tasks<'a>(
        &'a self,
        task_ids: &'a HashSet<String>,
    ) -> impl Future<Output = Result<Vec<TqTaskSummary>, String>> + Send + 'a;

    fn list_projects(&self) -> impl Future<Output = Result<Vec<TqProjectSummary>, String>> + Send;
}

impl TaskMetadataClient for TqClient {
    #[expect(
        clippy::manual_async_fn,
        reason = "the cache worker requires a Send future"
    )]
    fn list_session_tasks<'a>(
        &'a self,
        session_ids: &'a HashSet<String>,
    ) -> impl Future<Output = Result<Vec<crate::infra::tq::SessionTasks>, String>> + Send + 'a {
        async move { fetch_session_tasks_with_parents(self, session_ids).await }
    }

    #[expect(
        clippy::manual_async_fn,
        reason = "the cache worker requires a Send future"
    )]
    fn list_tasks<'a>(
        &'a self,
        task_ids: &'a HashSet<String>,
    ) -> impl Future<Output = Result<Vec<TqTaskSummary>, String>> + Send + 'a {
        async move {
            TqClient::list_tasks(self, task_ids)
                .await
                .map_err(|error| error.to_string())
        }
    }

    #[expect(
        clippy::manual_async_fn,
        reason = "the cache worker requires a Send future"
    )]
    fn list_projects(&self) -> impl Future<Output = Result<Vec<TqProjectSummary>, String>> + Send {
        async move {
            TqClient::list_projects(self)
                .await
                .map_err(|error| error.to_string())
        }
    }
}

fn task_github_links(tasks: &[TqTaskSummary]) -> HashMap<String, Vec<TqGithubLink>> {
    tasks
        .iter()
        .map(|task| (task.id.clone(), task.github_links.clone()))
        .collect()
}

fn task_update_timestamps(
    tasks: &[TqTaskSummary],
) -> HashMap<String, chrono::DateTime<chrono::Utc>> {
    tasks
        .iter()
        .filter_map(|task| {
            task.updated_at
                .map(|updated_at| (task.id.clone(), updated_at))
        })
        .collect()
}

pub(super) async fn detected_tq_client() -> Result<Option<TqClient>, String> {
    tokio::task::spawn_blocking(TqClient::detect)
        .await
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::tq_session_tasks::SessionTask;
    use crate::infra::tq::{SessionTasks, TqTask, TqTaskStatus};
    use std::sync::Mutex;

    #[derive(Default)]
    struct RecordingClient {
        session_tasks: Vec<SessionTasks>,
        tasks: Vec<TqTaskSummary>,
        projects: Vec<TqProjectSummary>,
        task_error: Option<String>,
        session_calls: Mutex<Vec<HashSet<String>>>,
        task_calls: Mutex<Vec<HashSet<String>>>,
        project_calls: Mutex<usize>,
    }

    impl TaskMetadataClient for RecordingClient {
        #[expect(
            clippy::manual_async_fn,
            reason = "the cache worker requires a Send future"
        )]
        fn list_session_tasks<'a>(
            &'a self,
            session_ids: &'a HashSet<String>,
        ) -> impl Future<Output = Result<Vec<SessionTasks>, String>> + Send + 'a {
            async move {
                self.session_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(session_ids.clone());
                Ok(self
                    .session_tasks
                    .iter()
                    .filter(|session| session_ids.contains(&session.session_id))
                    .cloned()
                    .collect())
            }
        }

        #[expect(
            clippy::manual_async_fn,
            reason = "the cache worker requires a Send future"
        )]
        fn list_tasks<'a>(
            &'a self,
            task_ids: &'a HashSet<String>,
        ) -> impl Future<Output = Result<Vec<TqTaskSummary>, String>> + Send + 'a {
            async move {
                self.task_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(task_ids.clone());
                if let Some(error) = &self.task_error {
                    return Err(error.clone());
                }
                Ok(self
                    .tasks
                    .iter()
                    .filter(|task| task_ids.contains(&task.id))
                    .cloned()
                    .collect())
            }
        }

        #[expect(
            clippy::manual_async_fn,
            reason = "the cache worker requires a Send future"
        )]
        fn list_projects(
            &self,
        ) -> impl Future<Output = Result<Vec<TqProjectSummary>, String>> + Send {
            async move {
                let mut project_calls = self
                    .project_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *project_calls += 1;
                Ok(self.projects.clone())
            }
        }
    }

    fn session_tasks(session_id: &str, task_ids: &[&str]) -> SessionTasks {
        SessionTasks {
            session_id: session_id.to_string(),
            parent_session_id: None,
            tasks: task_ids
                .iter()
                .enumerate()
                .map(|(index, task_id)| TqTask {
                    id: (*task_id).to_string(),
                    number: index as u32 + 1,
                    linked_at: None,
                    title: format!("Task {task_id}"),
                    parent_id: None,
                    status: TqTaskStatus::Todo,
                })
                .collect(),
        }
    }

    fn task_summary(id: &str, project_id: Option<&str>) -> TqTaskSummary {
        TqTaskSummary {
            id: id.to_string(),
            number: 1,
            title: format!("Task {id}"),
            status: None,
            status_reason: None,
            updated_at: None,
            priority: None,
            labels: Vec::new(),
            project_id: project_id.map(str::to_string),
            github_links: Vec::new(),
        }
    }

    fn linked_task(id: &str) -> SessionTask {
        linked_task_with_number(id, 1)
    }

    fn linked_task_with_number(id: &str, task_number: u32) -> SessionTask {
        SessionTask {
            task_id: id.to_string(),
            task_number,
            task_title: format!("Task {id}"),
            parent_task_id: None,
            is_closed: false,
        }
    }

    fn previous_with_session(session_id: &str, task_id: &str) -> SessionTaskMetadata {
        SessionTaskMetadata {
            links: HashMap::from([(session_id.to_string(), vec![linked_task(task_id)])]),
            updated_at: HashMap::new(),
            priorities: HashMap::from([(task_id.to_string(), Some(4))]),
            priority_order: HashMap::from([(task_id.to_string(), 0)]),
            task_projects: HashMap::new(),
            task_project_ids: HashMap::new(),
            project_names: HashMap::new(),
            github_links: HashMap::new(),
            blockers: HashMap::new(),
            refreshed_task_ids: None,
            task_details_refresh_failed: false,
        }
    }

    fn ids(values: &[&str]) -> HashSet<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[rstest::rstest]
    #[case::union(
        TqRefreshPlan {
            refresh_all: false,
            refresh_session_links: true,
            refresh_projects: false,
            restrict_task_ids: false,
            refresh_requested_session_links: false,
            session_ids: ids(&["session-existing"]),
            task_ids: ids(&["task-existing"]),
        },
        TqRefreshPlan {
            refresh_all: true,
            refresh_session_links: false,
            refresh_projects: true,
            restrict_task_ids: false,
            refresh_requested_session_links: true,
            session_ids: ids(&["session-pending"]),
            task_ids: ids(&["task-pending"]),
        },
    )]
    fn include_plan_unions_task_ids_and_refresh_flags(
        #[case] mut plan: TqRefreshPlan,
        #[case] pending: TqRefreshPlan,
    ) {
        plan.include_plan(pending);

        assert_eq!(
            plan,
            TqRefreshPlan {
                refresh_all: true,
                refresh_session_links: true,
                refresh_projects: true,
                restrict_task_ids: false,
                refresh_requested_session_links: true,
                session_ids: ids(&["session-existing", "session-pending"]),
                task_ids: ids(&["task-existing", "task-pending"]),
            },
        );
    }

    #[test]
    fn maps_tq_task_timestamps_by_task_id() {
        let updated_at = chrono::DateTime::parse_from_rfc3339("2026-10-02T03:04:05Z")
            .expect("valid timestamp")
            .with_timezone(&chrono::Utc);
        let mut updated_task = task_summary("task-a", None);
        updated_task.updated_at = Some(updated_at);

        assert_eq!(
            task_update_timestamps(&[updated_task, task_summary("task-b", None)]),
            HashMap::from([("task-a".to_string(), updated_at)]),
        );
    }

    #[tokio::test]
    async fn full_refresh_fetches_all_links_and_task_details() {
        let client = RecordingClient {
            session_tasks: vec![session_tasks("session-a", &["task-new"])],
            tasks: vec![task_summary("task-new", None)],
            ..RecordingClient::default()
        };
        let plan = TqRefreshPlan::full();
        let actual = fetch_task_metadata(
            &client,
            ids(&["session-a"]),
            previous_with_session("session-a", "task-old"),
            plan,
        )
        .await
        .expect("metadata fetch succeeds");

        assert_eq!(
            (
                actual,
                client
                    .session_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                client
                    .task_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                *client
                    .project_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            ),
            (
                SessionTaskMetadata {
                    links: HashMap::from([(
                        "session-a".to_string(),
                        vec![linked_task("task-new")],
                    )]),
                    priorities: HashMap::from([("task-new".to_string(), None)]),
                    priority_order: HashMap::from([("task-new".to_string(), 0)]),
                    github_links: HashMap::from([("task-new".to_string(), Vec::new())]),
                    task_details_refresh_failed: false,
                    refreshed_task_ids: Some(ids(&["task-new"])),
                    ..SessionTaskMetadata::default()
                },
                vec![ids(&["session-a"])],
                vec![ids(&["task-new"])],
                0,
            ),
        );
    }

    #[rstest::rstest]
    #[case::task(TqChangeResource::Task, TqRefreshPlan::full())]
    #[case::github(TqChangeResource::Github, TqRefreshPlan::full())]
    #[case::agent_session(TqChangeResource::AgentSession, TqRefreshPlan::default())]
    fn event_without_task_ids_uses_fallback_plan(
        #[case] resource: TqChangeResource,
        #[case] expected: TqRefreshPlan,
    ) {
        let mut plan = TqRefreshPlan::default();
        plan.include_event(&TqChangeEvent {
            resource,
            id: None,
            origin: None,
            task_ids: None,
            provider_session_ids: None,
        });

        assert_eq!(plan, expected);
    }

    #[test]
    fn provider_session_event_without_task_ids_uses_a_targeted_plan() {
        let mut plan = TqRefreshPlan::default();
        plan.include_event(&TqChangeEvent {
            resource: TqChangeResource::Task,
            id: None,
            origin: None,
            task_ids: None,
            provider_session_ids: Some(vec![crate::infra::tq::TqProviderSessionId {
                provider: crate::infra::tq::TqSessionProvider::ClaudeCode,
                session_id: "session-placeholder".to_string(),
            }]),
        });

        assert_eq!(
            plan,
            TqRefreshPlan {
                refresh_session_links: true,
                ..TqRefreshPlan::default()
            },
        );
    }

    #[tokio::test]
    async fn agent_session_refreshes_links_and_event_tasks_plus_new_session_tasks() {
        let client = RecordingClient {
            session_tasks: vec![
                session_tasks("session-a", &["task-event"]),
                session_tasks("session-new", &["task-new"]),
            ],
            tasks: vec![
                task_summary("task-event", None),
                task_summary("task-new", None),
            ],
            ..RecordingClient::default()
        };
        let actual = fetch_task_metadata(
            &client,
            ids(&["session-a", "session-new"]),
            previous_with_session("session-a", "task-old"),
            TqRefreshPlan {
                refresh_session_links: true,
                task_ids: ids(&["task-event"]),
                ..TqRefreshPlan::default()
            },
        )
        .await
        .expect("metadata fetch succeeds");

        assert_eq!(
            (
                actual,
                client
                    .session_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                client
                    .task_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                *client
                    .project_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            ),
            (
                SessionTaskMetadata {
                    links: HashMap::from([
                        ("session-a".to_string(), vec![linked_task("task-event")]),
                        ("session-new".to_string(), vec![linked_task("task-new")]),
                    ]),
                    updated_at: HashMap::new(),
                    priorities: HashMap::from([
                        ("task-event".to_string(), None),
                        ("task-new".to_string(), None),
                    ]),
                    priority_order: HashMap::from([
                        ("task-event".to_string(), 0),
                        ("task-new".to_string(), 0),
                    ]),
                    task_projects: HashMap::new(),
                    task_project_ids: HashMap::new(),
                    project_names: HashMap::new(),
                    github_links: HashMap::from([
                        ("task-event".to_string(), Vec::new()),
                        ("task-new".to_string(), Vec::new()),
                    ]),
                    task_details_refresh_failed: false,
                    blockers: HashMap::new(),
                    refreshed_task_ids: Some(ids(&["task-event", "task-new"])),
                },
                vec![ids(&["session-a", "session-new"])],
                vec![ids(&["task-event", "task-new"])],
                0,
            ),
        );
    }

    #[tokio::test]
    async fn restricted_refresh_fetches_priorities_for_requested_and_co_linked_tasks() {
        let mut unrelated_task = task_summary("task-unrelated", None);
        unrelated_task.priority = Some(1);
        let mut target_task = task_summary("task-target", None);
        target_task.priority = Some(2);
        let client = RecordingClient {
            session_tasks: vec![
                session_tasks("session-a", &["task-target", "task-unrelated"]),
                session_tasks("session-b", &["task-target"]),
                session_tasks("session-c", &["task-not-linked-to-target"]),
            ],
            tasks: vec![unrelated_task, target_task],
            ..RecordingClient::default()
        };

        let actual = fetch_task_metadata(
            &client,
            ids(&["session-a", "session-b", "session-c"]),
            SessionTaskMetadata::default(),
            TqRefreshPlan {
                refresh_session_links: true,
                restrict_task_ids: true,
                task_ids: ids(&["task-target"]),
                ..TqRefreshPlan::default()
            },
        )
        .await
        .expect("restricted metadata fetch succeeds");

        assert_eq!(
            (
                actual.links,
                client
                    .session_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                client
                    .task_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
            ),
            (
                HashMap::from([
                    (
                        "session-a".to_owned(),
                        vec![
                            linked_task_with_number("task-unrelated", 2),
                            linked_task("task-target"),
                        ],
                    ),
                    ("session-b".to_owned(), vec![linked_task("task-target")]),
                    (
                        "session-c".to_owned(),
                        vec![linked_task("task-not-linked-to-target")],
                    ),
                ]),
                vec![ids(&["session-a", "session-b", "session-c"])],
                vec![ids(&["task-target", "task-unrelated"])],
            ),
        );
    }

    #[rstest::rstest]
    #[case::task(TqChangeResource::Task)]
    #[case::github(TqChangeResource::Github)]
    #[tokio::test]
    async fn task_and_github_refreshes_session_links_and_event_task_ids(
        #[case] resource: TqChangeResource,
    ) {
        let client = RecordingClient {
            session_tasks: vec![session_tasks("session-a", &["task-old"])],
            tasks: vec![task_summary("task-event", None)],
            ..RecordingClient::default()
        };
        let previous = previous_with_session("session-a", "task-old");
        let mut plan = TqRefreshPlan::default();
        plan.include_event(&TqChangeEvent {
            resource,
            id: Some("task-event".to_string()),
            origin: None,
            task_ids: Some(vec!["task-secondary".to_string()]),
            provider_session_ids: None,
        });
        let actual = fetch_task_metadata(&client, ids(&["session-a"]), previous, plan)
            .await
            .expect("metadata fetch succeeds");

        assert_eq!(
            (
                actual,
                client
                    .session_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                client
                    .task_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                *client
                    .project_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            ),
            (
                SessionTaskMetadata {
                    links: HashMap::from([(
                        "session-a".to_string(),
                        vec![linked_task("task-old")]
                    )]),
                    priorities: HashMap::from([("task-event".to_string(), None)]),
                    priority_order: HashMap::from([("task-event".to_string(), 0)]),
                    github_links: HashMap::from([("task-event".to_string(), Vec::new())]),
                    refreshed_task_ids: Some(ids(&["task-event", "task-secondary"])),
                    ..SessionTaskMetadata::default()
                },
                vec![ids(&["session-a"])],
                vec![ids(&["task-event", "task-secondary"])],
                0,
            ),
        );
    }

    #[rstest::rstest]
    #[case::task(TqChangeResource::Task)]
    #[case::github(TqChangeResource::Github)]
    #[tokio::test]
    async fn task_and_github_events_fetch_details_for_newly_linked_tasks(
        #[case] resource: TqChangeResource,
    ) {
        let mut new_task = task_summary("task-new", Some("project-new"));
        new_task.priority = Some(3);
        new_task.github_links = vec![TqGithubLink {
            id: "link-new".to_string(),
            kind: Some("pull_request".to_string()),
            owner: Some("example-owner".to_string()),
            repo: Some("example-repository".to_string()),
            number: Some(29),
            title: None,
            url: None,
            state: None,
        }];
        let client = RecordingClient {
            session_tasks: vec![session_tasks("session-a", &["task-new"])],
            tasks: vec![task_summary("task-event", None), new_task],
            projects: vec![TqProjectSummary {
                id: "project-new".to_string(),
                title: "New project".to_string(),
            }],
            ..RecordingClient::default()
        };
        let previous = SessionTaskMetadata {
            links: HashMap::from([("session-a".to_string(), Vec::new())]),
            ..SessionTaskMetadata::default()
        };
        let mut plan = TqRefreshPlan::default();
        plan.include_event(&TqChangeEvent {
            resource,
            id: Some("task-event".to_string()),
            origin: None,
            task_ids: None,
            provider_session_ids: None,
        });
        let actual = fetch_task_metadata(&client, ids(&["session-a"]), previous, plan)
            .await
            .expect("event refresh fetches newly linked task details");

        assert_eq!(
            (
                actual,
                client
                    .session_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                client
                    .task_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                *client
                    .project_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            ),
            (
                SessionTaskMetadata {
                    links: HashMap::from([(
                        "session-a".to_string(),
                        vec![linked_task("task-new")],
                    )]),
                    priorities: HashMap::from([
                        ("task-event".to_string(), None),
                        ("task-new".to_string(), Some(3)),
                    ]),
                    priority_order: HashMap::from([
                        ("task-event".to_string(), 0),
                        ("task-new".to_string(), 1),
                    ]),
                    task_projects: HashMap::from([(
                        "task-new".to_string(),
                        "New project".to_string(),
                    )]),
                    task_project_ids: HashMap::from([(
                        "task-new".to_string(),
                        "project-new".to_string(),
                    )]),
                    project_names: HashMap::from([(
                        "project-new".to_string(),
                        "New project".to_string(),
                    )]),
                    github_links: HashMap::from([
                        ("task-event".to_string(), Vec::new()),
                        (
                            "task-new".to_string(),
                            vec![TqGithubLink {
                                id: "link-new".to_string(),
                                kind: Some("pull_request".to_string()),
                                owner: Some("example-owner".to_string()),
                                repo: Some("example-repository".to_string()),
                                number: Some(29),
                                title: None,
                                url: None,
                                state: None,
                            }],
                        ),
                    ]),
                    refreshed_task_ids: Some(ids(&["task-event", "task-new"])),
                    ..SessionTaskMetadata::default()
                },
                vec![ids(&["session-a"])],
                vec![ids(&["task-event", "task-new"])],
                1,
            ),
        );
    }

    #[tokio::test]
    async fn project_refresh_fetches_only_project_names_and_updates_cached_task_labels() {
        let client = RecordingClient {
            projects: vec![TqProjectSummary {
                id: "project-a".to_string(),
                title: "Updated project".to_string(),
            }],
            ..RecordingClient::default()
        };
        let mut previous = previous_with_session("session-a", "task-a");
        previous.task_project_ids =
            HashMap::from([("task-a".to_string(), "project-a".to_string())]);
        previous.task_projects = HashMap::from([("task-a".to_string(), "Old project".to_string())]);
        previous.project_names =
            HashMap::from([("project-a".to_string(), "Old project".to_string())]);
        let actual = fetch_task_metadata(
            &client,
            ids(&["session-a"]),
            previous.clone(),
            TqRefreshPlan {
                refresh_projects: true,
                ..TqRefreshPlan::default()
            },
        )
        .await
        .expect("metadata fetch succeeds");

        previous.project_names =
            HashMap::from([("project-a".to_string(), "Updated project".to_string())]);
        previous.task_projects =
            HashMap::from([("task-a".to_string(), "Updated project".to_string())]);
        previous.blockers.clear();
        previous.refreshed_task_ids = Some(HashSet::new());
        assert_eq!(
            (
                actual,
                client
                    .session_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                client
                    .task_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                *client
                    .project_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            ),
            (previous, Vec::new(), Vec::new(), 1),
        );
    }

    #[tokio::test]
    async fn partial_task_refresh_resolves_an_unknown_project_id() {
        let client = RecordingClient {
            session_tasks: vec![session_tasks("session-a", &["task-old"])],
            tasks: vec![task_summary("task-event", Some("project-new"))],
            projects: vec![TqProjectSummary {
                id: "project-new".to_string(),
                title: "New project".to_string(),
            }],
            ..RecordingClient::default()
        };
        let previous = previous_with_session("session-a", "task-old");
        let mut plan = TqRefreshPlan::default();
        plan.include_event(&TqChangeEvent {
            resource: TqChangeResource::Task,
            id: Some("task-event".to_string()),
            origin: None,
            task_ids: None,
            provider_session_ids: None,
        });
        let actual = fetch_task_metadata(&client, ids(&["session-a"]), previous, plan)
            .await
            .expect("metadata fetch succeeds");

        assert_eq!(
            (
                actual,
                client
                    .session_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                client
                    .task_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                *client
                    .project_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            ),
            (
                SessionTaskMetadata {
                    links: previous_with_session("session-a", "task-old").links,
                    priorities: HashMap::from([("task-event".to_string(), None)]),
                    priority_order: HashMap::from([("task-event".to_string(), 0)]),
                    task_projects: HashMap::from([(
                        "task-event".to_string(),
                        "New project".to_string(),
                    )]),
                    task_project_ids: HashMap::from([(
                        "task-event".to_string(),
                        "project-new".to_string(),
                    )]),
                    project_names: HashMap::from([(
                        "project-new".to_string(),
                        "New project".to_string(),
                    )]),
                    github_links: HashMap::from([("task-event".to_string(), Vec::new())]),
                    refreshed_task_ids: Some(ids(&["task-event"])),
                    ..SessionTaskMetadata::default()
                },
                vec![ids(&["session-a"])],
                vec![ids(&["task-event"])],
                1,
            ),
        );
    }

    #[tokio::test]
    async fn partial_refresh_loads_links_for_a_newly_requested_session() {
        let client = RecordingClient {
            session_tasks: vec![session_tasks("session-new", &["task-new"])],
            tasks: vec![task_summary("task-new", None)],
            ..RecordingClient::default()
        };
        let actual = fetch_task_metadata(
            &client,
            ids(&["session-new"]),
            SessionTaskMetadata::default(),
            TqRefreshPlan {
                task_ids: ids(&["task-event"]),
                ..TqRefreshPlan::default()
            },
        )
        .await
        .expect("metadata fetch succeeds");

        assert_eq!(
            (
                actual,
                client
                    .session_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                client
                    .task_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
            ),
            (
                SessionTaskMetadata {
                    links: HashMap::from([(
                        "session-new".to_string(),
                        vec![linked_task("task-new")]
                    )]),
                    priorities: HashMap::from([("task-new".to_string(), None)]),
                    priority_order: HashMap::from([("task-new".to_string(), 0)]),
                    github_links: HashMap::from([("task-new".to_string(), Vec::new())]),
                    refreshed_task_ids: Some(ids(&["task-event", "task-new"])),
                    ..SessionTaskMetadata::default()
                },
                vec![ids(&["session-new"])],
                vec![ids(&["task-event", "task-new"])],
            ),
        );
    }

    #[tokio::test]
    async fn session_without_tq_links_is_only_fetched_once() {
        let client = RecordingClient::default();
        let session_ids = ids(&["session-a"]);
        let first = fetch_task_metadata(
            &client,
            session_ids.clone(),
            SessionTaskMetadata::default(),
            TqRefreshPlan::default(),
        )
        .await
        .expect("first metadata fetch succeeds");
        let actual = fetch_task_metadata(&client, session_ids, first, TqRefreshPlan::default())
            .await
            .expect("cached metadata fetch succeeds");

        assert_eq!(
            (
                actual,
                client
                    .session_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                client
                    .task_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
            ),
            (
                SessionTaskMetadata {
                    links: HashMap::from([("session-a".to_string(), Vec::new())]),
                    refreshed_task_ids: Some(HashSet::new()),
                    ..SessionTaskMetadata::default()
                },
                vec![ids(&["session-a"])],
                Vec::<HashSet<String>>::new(),
            ),
        );
    }

    #[tokio::test]
    async fn task_detail_failure_keeps_refreshed_session_links_and_cached_details() {
        let client = RecordingClient {
            session_tasks: vec![session_tasks("session-a", &["task-new"])],
            task_error: Some("task list failed".to_string()),
            ..RecordingClient::default()
        };
        let actual = fetch_task_metadata(
            &client,
            ids(&["session-a"]),
            previous_with_session("session-a", "task-old"),
            TqRefreshPlan {
                refresh_session_links: true,
                task_ids: ids(&["task-new"]),
                ..TqRefreshPlan::default()
            },
        )
        .await
        .expect("link refresh survives task detail failure");

        assert_eq!(
            (
                actual,
                client
                    .session_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
                client
                    .task_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone(),
            ),
            (
                SessionTaskMetadata {
                    links: HashMap::from([(
                        "session-a".to_string(),
                        vec![linked_task("task-new")],
                    )]),
                    priorities: HashMap::from([("task-old".to_string(), Some(4))]),
                    priority_order: HashMap::from([("task-old".to_string(), 0)]),
                    refreshed_task_ids: Some(HashSet::new()),
                    task_details_refresh_failed: true,
                    ..SessionTaskMetadata::default()
                },
                vec![ids(&["session-a"])],
                vec![ids(&["task-new"])],
            ),
        );
    }
}
