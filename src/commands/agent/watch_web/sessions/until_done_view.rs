use std::collections::HashMap;

use serde::Serialize;

use crate::commands::agent::store;
use crate::commands::agent::watch_web::blockers::SessionBlockerView;

use super::blocker_summary::until_done_targets_for_session;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UntilDoneView {
    waiting: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    task_id: Option<String>,
    targets: Vec<store::WatchWebUntilDoneTarget>,
}

pub(super) fn until_done_view(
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
        targets: crate::commands::agent::watch_web::until_done::target_views(blockers, targets),
    }
}
