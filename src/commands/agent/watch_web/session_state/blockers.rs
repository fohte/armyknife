use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;

use crate::commands::agent::store;
use crate::commands::agent::tq_session_tasks::{
    SessionTask, build_all_tasks_by_session, fetch_session_tasks_with_parents,
    order_tasks_by_priority, task_priority_metadata,
};
use crate::infra::tq::TqClient;

pub(super) type TqOperation<T> = Pin<Box<dyn Future<Output = anyhow::Result<T>> + Send + 'static>>;

pub(super) trait TqBlockerOperations: Send + Sync {
    fn find_task_for_session(
        &self,
        session_id: String,
        primary_task_id: Option<String>,
    ) -> TqOperation<Option<LinkedTqTask>>;
    fn add_blockers(&self, task_id: String, targets: Vec<String>) -> TqOperation<Vec<String>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LinkedTqTask {
    pub(super) id: String,
    pub(super) number: u32,
}

#[derive(Clone)]
pub(super) struct LiveTqBlockerOperations;

impl TqBlockerOperations for LiveTqBlockerOperations {
    fn find_task_for_session(
        &self,
        session_id: String,
        primary_task_id: Option<String>,
    ) -> TqOperation<Option<LinkedTqTask>> {
        Box::pin(async move {
            let client =
                TqClient::detect().ok_or_else(|| anyhow::anyhow!("tq CLI is unavailable"))?;
            let session_ids = std::collections::HashSet::from([session_id.clone()]);
            let sessions = fetch_session_tasks_with_parents(&client, &session_ids)
                .await
                .map_err(anyhow::Error::msg)?;
            let mut tasks_by_session = build_all_tasks_by_session(sessions, &session_ids);
            let task_ids = tasks_by_session
                .values()
                .flatten()
                .map(|task| task.task_id.clone())
                .collect::<std::collections::HashSet<_>>();
            if !task_ids.is_empty() {
                let summaries = client
                    .list_tasks(&task_ids)
                    .await
                    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
                let (_, priority_order) = task_priority_metadata(summaries);
                order_tasks_by_priority(&mut tasks_by_session, &priority_order);
            }
            Ok(select_primary_task(
                &session_id,
                primary_task_id.as_deref(),
                &tasks_by_session,
            ))
        })
    }

    fn add_blockers(&self, task_id: String, targets: Vec<String>) -> TqOperation<Vec<String>> {
        Box::pin(async move {
            let client =
                TqClient::detect().ok_or_else(|| anyhow::anyhow!("tq CLI is unavailable"))?;
            let mut canonical_ids = HashMap::new();
            for target in &targets {
                if !is_canonical_github_blocker_url(target) {
                    let task = client
                        .task_details(target)
                        .await
                        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
                    canonical_ids.insert(target.clone(), task.id);
                }
            }
            let targets = canonical_target_references(&targets, &canonical_ids);
            client
                .add_task_blockers(&task_id, &targets)
                .await
                .map_err(Into::into)
                .map(|()| targets)
        })
    }
}

fn canonical_target_references(
    targets: &[String],
    canonical_ids: &HashMap<String, String>,
) -> Vec<String> {
    targets
        .iter()
        .map(|target| canonical_ids.get(target).unwrap_or(target).clone())
        .collect()
}

fn select_primary_task(
    session_id: &str,
    saved_task_id: Option<&str>,
    tasks_by_session: &std::collections::HashMap<String, Vec<SessionTask>>,
) -> Option<LinkedTqTask> {
    let tasks = tasks_by_session.get(session_id)?;
    let selected_task_id = super::super::sessions::primary_task_id(
        saved_task_id,
        tasks.iter().map(|task| task.task_id.as_str()),
    )?;
    tasks
        .iter()
        .find(|task| task.task_id == selected_task_id)
        .map(|task| LinkedTqTask {
            id: task.task_id.clone(),
            number: task.task_number,
        })
}

pub(super) fn is_until_done_target(target: &str) -> bool {
    !target.is_empty()
        && !target.contains(',')
        && (is_tq_task_number(target)
            || uuid::Uuid::parse_str(target).is_ok_and(|id| id.to_string() == target)
            || is_canonical_github_blocker_url(target))
}

fn is_tq_task_number(target: &str) -> bool {
    target
        .parse::<u32>()
        .is_ok_and(|number| number > 0 && target.bytes().all(|byte| byte.is_ascii_digit()))
}

fn is_canonical_github_blocker_url(target: &str) -> bool {
    let Some(path) = target.strip_prefix("https://github.com/") else {
        return false;
    };
    let segments = path.split('/').collect::<Vec<_>>();
    if segments.len() != 4 {
        return false;
    }
    let [owner, repository, kind, number] = segments.as_slice() else {
        return false;
    };
    let valid_owner = !owner.is_empty()
        && owner
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    let valid_repository = !repository.is_empty()
        && repository
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    let valid_kind = matches!(*kind, "issues" | "pull");
    let valid_number = number
        .parse::<u32>()
        .is_ok_and(|value| value > 0 && value.to_string() == *number);
    valid_owner && valid_repository && valid_kind && valid_number
}

pub(super) fn targets_contain_task(targets: &[String], task: &LinkedTqTask) -> bool {
    targets.iter().any(|target| {
        target == &task.id
            || uuid::Uuid::parse_str(target)
                .is_ok_and(|id| uuid::Uuid::parse_str(&task.id).is_ok_and(|task_id| id == task_id))
            || target
                .parse::<u32>()
                .is_ok_and(|number| number == task.number)
    })
}

pub(super) fn load_primary_task_id(
    state: &super::SessionStateStore,
    id: &str,
) -> Result<Option<String>, axum::http::StatusCode> {
    let sessions_dir = match &state.sessions_dir {
        Some(dir) => dir.clone(),
        None => store::sessions_dir().map_err(|error| {
            tracing::error!(%error, session_id = %id, "failed to resolve session storage");
            axum::http::StatusCode::INTERNAL_SERVER_ERROR
        })?,
    };
    store::watch_web_session_states_from(&sessions_dir)
        .map_err(|error| {
            tracing::error!(%error, session_id = %id, "failed to read session task state");
            axum::http::StatusCode::INTERNAL_SERVER_ERROR
        })
        .map(|states| {
            states
                .into_iter()
                .find(|session_state| session_state.session_id == id)
                .and_then(|session_state| session_state.primary_task_id)
        })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::commands::agent::tq_session_tasks::{SessionTask, order_tasks_by_priority};
    use rstest::rstest;

    use super::{LinkedTqTask, canonical_target_references, select_primary_task};

    #[test]
    fn canonicalizes_tq_numbers_and_keeps_github_urls_as_references() {
        assert_eq!(
            canonical_target_references(
                &[
                    "42".to_owned(),
                    "https://github.com/sample-org/demo-repo/issues/18".to_owned(),
                ],
                &HashMap::from([("42".to_owned(), "canonical-task-id".to_owned())]),
            ),
            vec![
                "canonical-task-id".to_owned(),
                "https://github.com/sample-org/demo-repo/issues/18".to_owned(),
            ],
        );
    }

    #[rstest]
    #[case::primary_uses_priority_order(None, "task-high", 11)]
    #[case::saved_primary_wins(Some("task-low"), "task-low", 12)]
    fn selects_the_same_task_from_priority_ordered_session_links(
        #[case] saved_task_id: Option<&str>,
        #[case] expected_task_id: &str,
        #[case] expected_task_number: u32,
    ) {
        let mut tasks_by_session = HashMap::from([(
            "session-a".to_string(),
            vec![
                SessionTask {
                    task_id: "task-low".to_string(),
                    task_number: 12,
                    task_title: "Lower priority task".to_string(),
                    parent_task_id: None,
                    is_closed: false,
                },
                SessionTask {
                    task_id: "task-high".to_string(),
                    task_number: 11,
                    task_title: "Higher priority task".to_string(),
                    parent_task_id: None,
                    is_closed: false,
                },
            ],
        )]);
        order_tasks_by_priority(
            &mut tasks_by_session,
            &HashMap::from([("task-high".to_string(), 0), ("task-low".to_string(), 1)]),
        );

        assert_eq!(
            select_primary_task("session-a", saved_task_id, &tasks_by_session),
            Some(LinkedTqTask {
                id: expected_task_id.to_string(),
                number: expected_task_number,
            }),
        );
    }
}
