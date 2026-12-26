use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::super::TodoResolution;

/// The `action_event_data` column; which shape it has follows the event kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum WatchWebPromptEventData {
    LaterUntilDone(WatchWebActionEventData),
    Todo(WatchWebTodoEventData),
}

/// The to-do a user resolved, also returned as is in the conversation API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WatchWebTodoEventData {
    pub(crate) seq: i64,
    pub(crate) title: String,
    pub(crate) resolution: TodoResolution,
    pub(crate) comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WatchWebActionEventData {
    pub(crate) targets: Vec<WatchWebWaitTarget>,
    pub(crate) set_at: DateTime<Utc>,
    #[serde(default)]
    pub(crate) attempted_question_request_ids: Vec<String>,
    #[serde(default)]
    pub(crate) sent_question_request_ids: Vec<String>,
    #[serde(default)]
    pub(crate) recorded_without_delivery: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WatchWebWaitTarget {
    pub(crate) id: String,
    pub(crate) kind: WatchWebWaitTargetKind,
    pub(crate) reference: String,
    pub(crate) title: String,
    pub(crate) url: Option<String>,
    pub(crate) state: String,
    /// Only for pull requests. Targets saved without it waited for a merge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) condition: Option<WatchWebTargetCondition>,
}

/// What a pull request is waited on for, or in a result, what happened to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WatchWebTargetCondition {
    Approved,
    Merged,
    /// Never requested: reports that requested changes end the wait.
    ChangesRequested,
    /// Never requested: reports a pull request that does not exist.
    NotFound,
}

impl WatchWebTargetCondition {
    /// The condition of a target that is not waited on for approval.
    pub(crate) fn for_merge_wait(is_pull_request: bool) -> Option<Self> {
        is_pull_request.then_some(Self::Merged)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WatchWebWaitTargetKind {
    #[serde(rename = "tq_task")]
    TqTask,
    #[serde(rename = "github_issue")]
    GithubIssue,
    #[serde(rename = "github_pull_request")]
    GithubPullRequest,
}
