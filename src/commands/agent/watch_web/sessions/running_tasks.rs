use serde::Serialize;

use crate::commands::agent::types::{BG_RUN_PENDING_TASK_MARKER, Session};

/// What closing the session would stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RunningTaskCounts {
    background_tasks: usize,
    subagents: usize,
}

impl RunningTaskCounts {
    pub(super) fn new(session: &Session, registry_task_count: usize) -> Option<Self> {
        let background_tasks = session
            .pending_bg_task_ids
            .iter()
            .filter(|id| *id != BG_RUN_PENDING_TASK_MARKER)
            .count()
            + registry_task_count;
        let subagents = session.pending_agent_task_ids.len();
        (background_tasks + subagents > 0).then_some(Self {
            background_tasks,
            subagents,
        })
    }
}
