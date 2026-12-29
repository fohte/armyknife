use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::{SessionSnapshot, SessionSource, task_selection};
use crate::commands::agent::tq_session_tasks::SessionTask;
use crate::commands::agent::types::Session;
use crate::infra::github::PrCiState;
use crate::infra::tq::{TqGithubLink, TqSubtask, TqTaskDetails, TqTaskSearchResult, TqTaskSummary};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(super) struct WaitCandidatesQuery {
    q: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum WaitCandidateKind {
    Task,
    Issue,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    number: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    priority: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_task_number: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    repository: Option<String>,
    #[serde(skip_serializing)]
    owner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ci_state: Option<PrCiState>,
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
    let child_task_ids = child_tasks
        .iter()
        .map(|task| task.task_id.clone())
        .collect::<HashSet<_>>();
    let search_results = match query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|query| !query.is_empty())
    {
        Some(query) => source.search_wait_tasks(query).await.map_err(|error| {
            tracing::warn!(%error, "failed to search wait candidate tasks");
            StatusCode::INTERNAL_SERVER_ERROR
        })?,
        None => Vec::new(),
    };
    let mut task_ids = child_task_ids;
    if let Some(details) = &details {
        task_ids.extend(details.subtasks.iter().map(|task| task.id.clone()));
    }
    task_ids.extend(search_results.iter().map(|candidate| candidate.id.clone()));
    let task_summaries = match source.fetch_wait_task_summaries(&task_ids).await {
        Ok(summaries) => summaries,
        Err(error) => {
            tracing::warn!(%error, "failed to load wait candidate task metadata");
            Vec::new()
        }
    };
    let task_summaries_by_id = task_summaries
        .iter()
        .map(|task| (task.id.as_str(), task))
        .collect::<HashMap<_, _>>();
    let task_numbers = task_metadata
        .links
        .values()
        .flatten()
        .map(|task| (task.task_id.as_str(), task.task_number))
        .chain(details.iter().map(|task| (task.id.as_str(), task.number)))
        .chain(
            task_summaries
                .iter()
                .map(|task| (task.id.as_str(), task.number)),
        )
        .collect::<HashMap<_, _>>();
    let mut related = related_candidates(
        details.as_ref(),
        &child_tasks,
        &task_summaries_by_id,
        &task_numbers,
    );
    let pull_requests = source
        .fetch_pull_requests(&related_sessions, &task_metadata)
        .await;
    attach_pull_request_ci_state(&mut related, &pull_requests);
    let search = search_candidates(&search_results, &current_task_ids, &task_summaries_by_id);

    Ok(Json(WaitCandidatesResponse { related, search }))
}

fn related_sessions(snapshot: &SessionSnapshot, session: &Arc<Session>) -> Vec<Session> {
    let available_ids = snapshot
        .all_sessions
        .iter()
        .map(|session| session.session_id.as_str())
        .collect::<HashSet<_>>();
    let parent_ids = super::tree::session_parent_ids(&snapshot.all_sessions, &available_ids);
    let mut related_sessions = vec![session.as_ref().clone()];
    related_sessions.extend(
        snapshot
            .all_sessions
            .iter()
            .filter(|child| {
                parent_ids.get(&child.session_id).and_then(Option::as_deref)
                    == Some(session.session_id.as_str())
            })
            .map(|child| child.as_ref().clone()),
    );
    related_sessions
}

fn related_candidates(
    details: Option<&TqTaskDetails>,
    child_tasks: &[SessionTask],
    task_summaries: &HashMap<&str, &TqTaskSummary>,
    task_numbers: &HashMap<&str, u32>,
) -> Vec<WaitCandidate> {
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();

    if let Some(details) = details {
        for subtask in &details.subtasks {
            push_task_candidate(
                &mut candidates,
                &mut seen,
                subtask,
                Some(details.number),
                task_summaries,
            );
        }
        for link in &details.github_links {
            push_github_candidate(&mut candidates, &mut seen, link);
        }
    }
    for task in child_tasks {
        let summary = task_summaries.get(task.task_id.as_str()).copied();
        let fallback_state = if task.is_closed { "completed" } else { "todo" };
        let state = summary
            .and_then(|summary| summary.status.as_deref())
            .filter(|state| !state.is_empty())
            .unwrap_or(fallback_state);
        push_candidate(
            &mut candidates,
            &mut seen,
            task_candidate_with_metadata(
                &task.task_id,
                &task.task_title,
                state,
                Some(task.task_number),
                summary.and_then(|summary| summary.priority),
                task.parent_task_id
                    .as_deref()
                    .and_then(|parent| task_numbers.get(parent).copied()),
            ),
        );
    }
    candidates
}

fn search_candidates(
    results: &[TqTaskSearchResult],
    current_task_ids: &HashSet<&str>,
    task_summaries: &HashMap<&str, &TqTaskSummary>,
) -> Vec<WaitCandidate> {
    results
        .iter()
        .filter(|result| !current_task_ids.contains(result.id.as_str()))
        .map(|result| {
            task_candidate_with_metadata(
                &result.id,
                &result.title,
                &result.status,
                Some(result.number),
                task_summaries
                    .get(result.id.as_str())
                    .and_then(|summary| summary.priority),
                None,
            )
        })
        .collect()
}

fn push_task_candidate(
    candidates: &mut Vec<WaitCandidate>,
    seen: &mut HashSet<String>,
    task: &TqSubtask,
    parent_task_number: Option<u32>,
    task_summaries: &HashMap<&str, &TqTaskSummary>,
) {
    push_candidate(
        candidates,
        seen,
        task_candidate_with_metadata(
            &task.id,
            &task.title,
            &task.status,
            Some(task.number),
            task_summaries
                .get(task.id.as_str())
                .and_then(|summary| summary.priority),
            parent_task_number,
        ),
    );
}

fn task_candidate_with_metadata(
    reference: &str,
    title: &str,
    state: &str,
    number: Option<u32>,
    priority: Option<i32>,
    parent_task_number: Option<u32>,
) -> WaitCandidate {
    let state = if state.is_empty() { "unknown" } else { state };
    WaitCandidate {
        kind: WaitCandidateKind::Task,
        reference: reference.to_string(),
        title: title.to_string(),
        state: state.to_string(),
        is_resolved: is_task_resolved(state),
        number: number.map(u64::from),
        priority,
        parent_task_number,
        repository: None,
        owner: None,
        ci_state: None,
    }
}

fn push_github_candidate(
    candidates: &mut Vec<WaitCandidate>,
    seen: &mut HashSet<String>,
    link: &TqGithubLink,
) {
    let (kind, path, label) = match link.kind.as_deref() {
        Some("issue") => (WaitCandidateKind::Issue, "issues", "Issue"),
        Some("pull_request") => (WaitCandidateKind::PullRequest, "pull", "Pull request"),
        _ => return,
    };
    let reference = link.url.clone().or_else(|| {
        Some(format!(
            "https://github.com/{}/{}/{}/{}",
            link.owner.as_deref()?,
            link.repo.as_deref()?,
            path,
            link.number?,
        ))
    });
    let Some(reference) = reference else {
        return;
    };
    let state = link.state.as_deref().unwrap_or("unknown");
    let title = link.title.clone().unwrap_or_else(|| {
        link.number
            .map(|number| format!("{label} #{number}"))
            .unwrap_or_else(|| label.to_string())
    });
    push_candidate(
        candidates,
        seen,
        WaitCandidate {
            kind,
            reference,
            title,
            state: state.to_string(),
            is_resolved: is_github_resolved(state),
            number: link.number,
            priority: None,
            parent_task_number: None,
            repository: link.repo.clone(),
            owner: link.owner.clone(),
            ci_state: None,
        },
    );
}

fn attach_pull_request_ci_state(
    candidates: &mut [WaitCandidate],
    pull_requests: &HashMap<String, Vec<super::SessionPullRequestInfo>>,
) {
    let pull_request_info = pull_requests.values().flatten().collect::<Vec<_>>();
    for candidate in candidates {
        if candidate.kind != WaitCandidateKind::PullRequest {
            continue;
        }
        candidate.ci_state = pull_request_info
            .iter()
            .find(|info| {
                Some(info.owner.as_str()) == candidate.owner.as_deref()
                    && Some(info.repo.as_str()) == candidate.repository.as_deref()
                    && Some(info.progress.pull_request.number) == candidate.number
            })
            .map(|info| info.progress.ci_state);
    }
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
    fn related_candidates_include_subtasks_linked_github_items_and_child_session_tasks() {
        let details = TqTaskDetails {
            id: "task-parent".to_string(),
            number: 17,
            blocked_by: Vec::new(),
            blocked_by_github_refs: Vec::new(),
            github_blockers: Vec::new(),
            github_links: vec![
                TqGithubLink {
                    id: "link-1".to_string(),
                    kind: Some("pull_request".to_string()),
                    owner: Some("fictional-team".to_string()),
                    repo: Some("paper-boat".to_string()),
                    number: Some(82),
                    title: Some("Ship an imaginary release".to_string()),
                    url: Some("https://github.com/fictional-team/paper-boat/pull/82".to_string()),
                    state: Some("open".to_string()),
                },
                TqGithubLink {
                    id: "link-2".to_string(),
                    kind: Some("issue".to_string()),
                    owner: Some("example-owner".to_string()),
                    repo: Some("sample-repository".to_string()),
                    number: Some(31),
                    title: Some("Track a sample concern".to_string()),
                    url: Some(
                        "https://github.com/example-owner/sample-repository/issues/31".to_string(),
                    ),
                    state: Some("open".to_string()),
                },
            ],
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
                &HashMap::new(),
                &HashMap::new(),
            ),
            vec![
                WaitCandidate {
                    kind: WaitCandidateKind::Task,
                    reference: "task-subtask".to_string(),
                    title: "Complete a sample step".to_string(),
                    state: "todo".to_string(),
                    is_resolved: false,
                    number: Some(18),
                    priority: None,
                    parent_task_number: Some(17),
                    repository: None,
                    owner: None,
                    ci_state: None,
                },
                WaitCandidate {
                    kind: WaitCandidateKind::PullRequest,
                    reference: "https://github.com/fictional-team/paper-boat/pull/82".to_string(),
                    title: "Ship an imaginary release".to_string(),
                    state: "open".to_string(),
                    is_resolved: false,
                    number: Some(82),
                    priority: None,
                    parent_task_number: None,
                    repository: Some("paper-boat".to_string()),
                    owner: Some("fictional-team".to_string()),
                    ci_state: None,
                },
                WaitCandidate {
                    kind: WaitCandidateKind::Issue,
                    reference: "https://github.com/example-owner/sample-repository/issues/31"
                        .to_string(),
                    title: "Track a sample concern".to_string(),
                    state: "open".to_string(),
                    is_resolved: false,
                    number: Some(31),
                    priority: None,
                    parent_task_number: None,
                    repository: Some("sample-repository".to_string()),
                    owner: Some("example-owner".to_string()),
                    ci_state: None,
                },
                WaitCandidate {
                    kind: WaitCandidateKind::Task,
                    reference: "task-child".to_string(),
                    title: "Review a sample result".to_string(),
                    state: "completed".to_string(),
                    is_resolved: true,
                    number: Some(19),
                    priority: None,
                    parent_task_number: None,
                    repository: None,
                    owner: None,
                    ci_state: None,
                },
            ],
        );
    }
}
