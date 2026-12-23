use std::collections::{HashMap, HashSet};

use anyhow::Result;
use serde::Serialize;

use crate::commands::agent::store;
use crate::commands::agent::store::WatchWebTargetCondition;
use crate::commands::agent::watch_web::blockers::SessionBlockerView;

use super::blocker_summary::until_done_targets_for_session;
use super::category::SessionCategory;

#[derive(Debug, Clone, Default)]
pub(super) struct UntilDoneState {
    pub(super) results: HashMap<String, store::WatchWebUntilDoneResult>,
    pub(super) needs_action: HashSet<String>,
}

pub(super) struct SessionUntilDoneState {
    pub(super) result: Option<store::WatchWebUntilDoneResult>,
    pub(super) needs_action: bool,
}

impl UntilDoneState {
    pub(super) fn for_session(&self, session_id: &str) -> SessionUntilDoneState {
        SessionUntilDoneState {
            result: self.results.get(session_id).cloned(),
            needs_action: self.needs_action.contains(session_id),
        }
    }
}

pub(super) async fn load_state_or_default<S: super::SessionSource>(
    source: &S,
    sessions: &[crate::commands::agent::types::Session],
) -> UntilDoneState {
    let session_ids = sessions
        .iter()
        .map(|session| session.session_id.clone())
        .collect::<Vec<_>>();
    match source.until_done_state(&session_ids).await {
        Ok(state) => state,
        Err(error) => {
            tracing::warn!(%error, "failed to load until-done session state");
            UntilDoneState::default()
        }
    }
}

pub(super) async fn load_state(session_ids: &[String]) -> Result<UntilDoneState> {
    let sessions_dir = store::sessions_dir()?;
    let session_ids = session_ids.to_vec();
    tokio::task::spawn_blocking(move || {
        let results = store::watch_web_latest_until_done_results_from(&sessions_dir, &session_ids)?;
        let results = results.into_iter().collect();
        let needs_action =
            store::watch_web_until_done_needs_action_from(&sessions_dir, &session_ids)?
                .into_iter()
                .collect();
        Ok(UntilDoneState {
            results,
            needs_action,
        })
    })
    .await?
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UntilDoneView {
    waiting: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    task_id: Option<String>,
    targets: Vec<store::WatchWebUntilDoneTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SessionUntilDoneView {
    until_done: UntilDoneView,
    #[serde(skip_serializing_if = "Option::is_none")]
    until_done_result: Option<store::WatchWebUntilDoneResult>,
}

impl SessionUntilDoneView {
    pub(super) fn new(
        state: Option<&store::WatchWebSessionState>,
        blockers_by_task: &HashMap<String, Vec<SessionBlockerView>>,
        result: Option<store::WatchWebUntilDoneResult>,
    ) -> Self {
        Self {
            until_done: until_done_view(state, blockers_by_task),
            until_done_result: result,
        }
    }
}

fn until_done_view(
    state: Option<&store::WatchWebSessionState>,
    blockers_by_task: &HashMap<String, Vec<SessionBlockerView>>,
) -> UntilDoneView {
    let empty = || UntilDoneView {
        waiting: false,
        task_id: None,
        targets: Vec::new(),
    };
    let Some(task_id) = state.and_then(|state| state.until_done_task_id.as_ref()) else {
        return empty();
    };
    let Some(targets) = until_done_targets_for_session(state, Some(task_id)) else {
        return empty();
    };
    let blockers = blockers_by_task
        .get(task_id)
        .map(Vec::as_slice)
        .unwrap_or_default();
    UntilDoneView {
        waiting: true,
        task_id: Some(task_id.clone()),
        targets: pending_target_views(blockers, targets),
    }
}

fn pending_target_views(
    blockers: &[SessionBlockerView],
    targets: &[String],
) -> Vec<store::WatchWebUntilDoneTarget> {
    let mut views = crate::commands::agent::watch_web::until_done::target_views(blockers, targets);
    // A wait still pending is shown by what it waits for, also when changes requested before
    // it was registered are in the shared approval view.
    for view in &mut views {
        if view.condition == Some(WatchWebTargetCondition::ChangesRequested) {
            view.condition = Some(WatchWebTargetCondition::Approved);
            view.state = "waiting".to_owned();
        }
    }
    views
}

pub(super) fn needs_action_categories(
    category: SessionCategory,
    category_when_not_later: SessionCategory,
    needs_action: bool,
) -> (SessionCategory, SessionCategory) {
    if needs_action {
        (SessionCategory::NeedsAction, SessionCategory::NeedsAction)
    } else {
        (category, category_when_not_later)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::commands::agent::watch_web::blockers::{SessionBlockerKind, SessionBlockerState};

    const URL: &str = "https://github.com/sample-org/demo-repo/pull/18";

    #[rstest]
    fn pending_targets_do_not_show_requested_changes() {
        let reference = format!("approved:{URL}");
        let blockers = [SessionBlockerView {
            kind: SessionBlockerKind::GithubPullRequest,
            title: "Sample change".to_owned(),
            url: Some(URL.to_owned()),
            state: SessionBlockerState::Resolved,
            condition: Some(WatchWebTargetCondition::ChangesRequested),
            references: vec![reference.clone()],
        }];

        assert_eq!(
            pending_target_views(&blockers, std::slice::from_ref(&reference)),
            vec![store::WatchWebUntilDoneTarget {
                id: URL.to_owned(),
                kind: "github_pull_request".to_owned(),
                reference,
                title: "Sample change".to_owned(),
                url: Some(URL.to_owned()),
                state: "waiting".to_owned(),
                condition: Some(WatchWebTargetCondition::Approved),
            }],
        );
    }
}
