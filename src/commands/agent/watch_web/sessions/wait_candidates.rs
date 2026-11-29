use std::collections::HashSet;
use std::future::Future;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::{SessionSnapshot, SessionSource, task_selection};
use crate::commands::agent::tq_session_tasks::SessionTask;
use crate::commands::agent::types::Session;
use crate::infra::tq::{TqGithubLink, TqSubtask, TqTaskDetails, TqTaskSearchResult};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(super) struct WaitCandidatesQuery {
    q: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum WaitCandidateKind {
    Task,
    PullRequest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct WaitCandidate {
    kind: WaitCandidateKind,
    reference: String,
    title: String,
    state: String,
    is_resolved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WaitCandidatesResponse {
    related: Vec<WaitCandidate>,
    search: Vec<WaitCandidate>,
}

pub(super) async fn wait_candidates<S: SessionSource>(
    Path(session_id): Path<String>,
    Query(query): Query<WaitCandidatesQuery>,
    State(source): State<S>,
) -> Result<Json<WaitCandidatesResponse>, StatusCode> {
    let snapshot = match source.load_snapshot().await {
        Ok(snapshot) => snapshot,
        Err(error) => {
            tracing::warn!(%error, "failed to load wait candidates session");
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };
    let Some(session) = snapshot
        .all_sessions
        .iter()
        .find(|session| session.session_id == session_id)
    else {
        return Err(StatusCode::NOT_FOUND);
    };

    let related_sessions = related_sessions(&snapshot, session);
    let task_metadata = source.fetch_task_metadata(&related_sessions).await;
    let session_tasks = task_metadata
        .links
        .get(&session_id)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let saved_task_id = snapshot
        .web_states
        .iter()
        .find(|state| state.session_id == session_id)
        .and_then(|state| state.primary_task_id.as_deref());
    let primary_task_id = task_selection::primary_task_id(
        saved_task_id,
        session_tasks.iter().map(|task| task.task_id.as_str()),
    );

    let details = if let Some(task_id) = primary_task_id {
        Some(
            source
                .fetch_wait_task_details(task_id)
                .await
                .map_err(|error| {
                    tracing::warn!(%error, task_id, "failed to load wait candidate task details");
                    StatusCode::INTERNAL_SERVER_ERROR
                })?,
        )
    } else {
        None
    };
    let current_task_ids = session_tasks
        .iter()
        .map(|task| task.task_id.as_str())
        .collect::<HashSet<_>>();
    let child_tasks = related_sessions
        .iter()
        .filter(|related_session| related_session.session_id != session_id)
        .filter_map(|related_session| task_metadata.links.get(&related_session.session_id))
        .flatten()
        .filter(|task| !current_task_ids.contains(task.task_id.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    let related = related_candidates(details.as_ref(), &child_tasks);

    let search = match query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|query| !query.is_empty())
    {
        Some(query) => {
            let query = query.to_string();
            fetch_search_candidates(query, |query| async move {
                source.search_wait_tasks(&query).await
            })
            .await
            .map(|(_, candidates)| candidates)
            .map_err(|error| {
                tracing::warn!(%error, "failed to search wait candidate tasks");
                StatusCode::INTERNAL_SERVER_ERROR
            })?
        }
        None => Vec::new(),
    };

    Ok(Json(WaitCandidatesResponse { related, search }))
}

fn related_sessions(snapshot: &SessionSnapshot, session: &Session) -> Vec<Session> {
    let available_ids = snapshot
        .all_sessions
        .iter()
        .map(|session| session.session_id.as_str())
        .collect::<HashSet<_>>();
    let parent_ids = super::tree::session_parent_ids(&snapshot.all_sessions, &available_ids);
    let mut related_sessions = vec![session.clone()];
    related_sessions.extend(
        snapshot
            .all_sessions
            .iter()
            .filter(|child| {
                parent_ids.get(&child.session_id).and_then(Option::as_deref)
                    == Some(session.session_id.as_str())
            })
            .cloned(),
    );
    related_sessions
}

fn related_candidates(
    details: Option<&TqTaskDetails>,
    child_tasks: &[SessionTask],
) -> Vec<WaitCandidate> {
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();

    if let Some(details) = details {
        for subtask in &details.subtasks {
            push_task_candidate(&mut candidates, &mut seen, subtask);
        }
        for link in &details.github_links {
            push_pull_request_candidate(&mut candidates, &mut seen, link);
        }
    }
    for task in child_tasks {
        let status = if task.is_closed { "completed" } else { "todo" };
        push_candidate(
            &mut candidates,
            &mut seen,
            WaitCandidate {
                kind: WaitCandidateKind::Task,
                reference: task.task_id.clone(),
                title: task.task_title.clone(),
                state: status.to_string(),
                is_resolved: task.is_closed,
            },
        );
    }
    candidates
}

fn search_candidates(results: &[TqTaskSearchResult]) -> Vec<WaitCandidate> {
    results
        .iter()
        .map(|result| task_candidate(&result.id, &result.title, &result.status))
        .collect()
}

async fn fetch_search_candidates<F, Fut>(
    query: String,
    search: F,
) -> anyhow::Result<(String, Vec<WaitCandidate>)>
where
    F: FnOnce(String) -> Fut + Send,
    Fut: Future<Output = anyhow::Result<Vec<TqTaskSearchResult>>> + Send,
{
    let results = search(query.clone()).await?;
    Ok((query, search_candidates(&results)))
}

fn push_task_candidate(
    candidates: &mut Vec<WaitCandidate>,
    seen: &mut HashSet<String>,
    task: &TqSubtask,
) {
    push_candidate(
        candidates,
        seen,
        task_candidate(&task.id, &task.title, &task.status),
    );
}

fn task_candidate(reference: &str, title: &str, state: &str) -> WaitCandidate {
    WaitCandidate {
        kind: WaitCandidateKind::Task,
        reference: reference.to_string(),
        title: title.to_string(),
        state: state.to_string(),
        is_resolved: is_task_resolved(state),
    }
}

fn push_pull_request_candidate(
    candidates: &mut Vec<WaitCandidate>,
    seen: &mut HashSet<String>,
    link: &TqGithubLink,
) {
    if link.kind.as_deref() != Some("pull_request") {
        return;
    }
    let reference = link.url.clone().or_else(|| {
        Some(format!(
            "https://github.com/{}/{}/pull/{}",
            link.owner.as_deref()?,
            link.repo.as_deref()?,
            link.number?,
        ))
    });
    let Some(reference) = reference else {
        return;
    };
    let state = link.state.as_deref().unwrap_or("unknown");
    let title = link.title.clone().unwrap_or_else(|| {
        link.number
            .map(|number| format!("Pull request #{number}"))
            .unwrap_or_else(|| "Pull request".to_string())
    });
    push_candidate(
        candidates,
        seen,
        WaitCandidate {
            kind: WaitCandidateKind::PullRequest,
            reference,
            title,
            state: state.to_string(),
            is_resolved: is_github_resolved(state),
        },
    );
}

fn push_candidate(
    candidates: &mut Vec<WaitCandidate>,
    seen: &mut HashSet<String>,
    candidate: WaitCandidate,
) {
    if seen.insert(candidate.reference.clone()) {
        candidates.push(candidate);
    }
}

fn is_task_resolved(state: &str) -> bool {
    state.eq_ignore_ascii_case("completed")
}

fn is_github_resolved(state: &str) -> bool {
    state.eq_ignore_ascii_case("merged") || state.eq_ignore_ascii_case("closed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    fn related_candidates_include_subtasks_linked_pull_requests_and_child_session_tasks() {
        let details = TqTaskDetails {
            id: "task-parent".to_string(),
            number: 17,
            blocked_by: Vec::new(),
            blocked_by_github_refs: Vec::new(),
            github_blockers: Vec::new(),
            github_links: vec![TqGithubLink {
                id: "link-1".to_string(),
                kind: Some("pull_request".to_string()),
                owner: Some("example-owner".to_string()),
                repo: Some("sample-repository".to_string()),
                number: Some(23),
                title: Some("Prepare a sample change".to_string()),
                url: Some("https://github.com/example-owner/sample-repository/pull/23".to_string()),
                state: Some("open".to_string()),
            }],
            subtasks: vec![TqSubtask {
                id: "task-subtask".to_string(),
                number: 18,
                title: "Complete a sample step".to_string(),
                status: "todo".to_string(),
            }],
        };

        assert_eq!(
            related_candidates(
                Some(&details),
                &[SessionTask {
                    task_id: "task-child".to_string(),
                    task_number: 19,
                    task_title: "Review a sample result".to_string(),
                    parent_task_id: None,
                    is_closed: true,
                }],
            ),
            vec![
                WaitCandidate {
                    kind: WaitCandidateKind::Task,
                    reference: "task-subtask".to_string(),
                    title: "Complete a sample step".to_string(),
                    state: "todo".to_string(),
                    is_resolved: false,
                },
                WaitCandidate {
                    kind: WaitCandidateKind::PullRequest,
                    reference: "https://github.com/example-owner/sample-repository/pull/23"
                        .to_string(),
                    title: "Prepare a sample change".to_string(),
                    state: "open".to_string(),
                    is_resolved: false,
                },
                WaitCandidate {
                    kind: WaitCandidateKind::Task,
                    reference: "task-child".to_string(),
                    title: "Review a sample result".to_string(),
                    state: "completed".to_string(),
                    is_resolved: true,
                },
            ],
        );
    }

    #[rstest]
    #[tokio::test]
    async fn search_candidates_return_task_search_results_for_the_query() {
        let received_query = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let query_recorder = std::sync::Arc::clone(&received_query);
        let (query, candidates) = fetch_search_candidates("sample query".to_string(), |query| {
            *query_recorder
                .lock()
                .expect("query recorder lock should not be poisoned") = query;
            async {
                Ok(vec![TqTaskSearchResult {
                    id: "task-search-result".to_string(),
                    number: 31,
                    title: "Find a sample issue".to_string(),
                    status: "completed".to_string(),
                }])
            }
        })
        .await
        .expect("search result is available");

        assert_eq!(
            (
                query,
                received_query
                    .lock()
                    .expect("query recorder lock should not be poisoned")
                    .clone(),
                candidates,
            ),
            (
                "sample query".to_string(),
                "sample query".to_string(),
                vec![WaitCandidate {
                    kind: WaitCandidateKind::Task,
                    reference: "task-search-result".to_string(),
                    title: "Find a sample issue".to_string(),
                    state: "completed".to_string(),
                    is_resolved: true,
                }],
            ),
        );
    }
}
