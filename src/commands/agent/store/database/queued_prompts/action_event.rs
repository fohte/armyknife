//! The notification an action leaves in the conversation, stored with its queued prompt.

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WatchWebActionEventKind {
    VibeModeOn,
    VibeModeOff,
    TodoCompleted,
    TodoRejected,
    DecisionChange,
    UntilDoneContinue,
    LaterUntilDone,
}

impl WatchWebActionEventKind {
    pub(super) fn as_db_value(self) -> &'static str {
        match self {
            Self::VibeModeOn => "vibe_mode_on",
            Self::VibeModeOff => "vibe_mode_off",
            Self::TodoCompleted => "todo_completed",
            Self::TodoRejected => "todo_rejected",
            Self::DecisionChange => "decision_change",
            Self::UntilDoneContinue => "until_done_continue",
            Self::LaterUntilDone => "later_until_done",
        }
    }

    pub(super) fn from_db_value(value: Option<String>) -> Result<Option<Self>> {
        let Some(value) = value else {
            return Ok(None);
        };
        match value.as_str() {
            "vibe_mode_on" => Ok(Some(Self::VibeModeOn)),
            "vibe_mode_off" => Ok(Some(Self::VibeModeOff)),
            "todo_completed" => Ok(Some(Self::TodoCompleted)),
            "todo_rejected" => Ok(Some(Self::TodoRejected)),
            "decision_change" => Ok(Some(Self::DecisionChange)),
            "until_done_continue" => Ok(Some(Self::UntilDoneContinue)),
            "later_until_done" => Ok(Some(Self::LaterUntilDone)),
            _ => anyhow::bail!("unknown watch-web action event kind: {value}"),
        }
    }
}
