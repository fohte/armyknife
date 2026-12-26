use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::commands::agent::proposal::{ProposalAnswer, ProposalOption};
use crate::commands::agent::store::{
    PermissionDeniedResolution, ProposalResolution, TodoResolution,
};

use super::questions::QuestionPrompt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FileAttachmentOrigin {
    Transcript,
    Stored,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum ChatItem {
    User {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        text: String,
        #[serde(rename = "rewindId", skip_serializing_if = "Option::is_none")]
        rewind_id: Option<String>,
        #[serde(rename = "queuedPromptId", skip_serializing_if = "Option::is_none")]
        queued_prompt_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        from: Option<String>,
    },
    QueuedUser {
        content: Vec<UserContentPart>,
        #[serde(rename = "queuedPromptId", skip_serializing_if = "Option::is_none")]
        queued_prompt_id: Option<String>,
        #[serde(skip_serializing_if = "is_false")]
        undelivered: bool,
        /// Still with the server, which sends it once the turn has ended.
        #[serde(rename = "whenIdle", skip_serializing_if = "is_false")]
        when_idle: bool,
        /// Kept back because the turn failed, until the next one finishes.
        #[serde(rename = "turnFailed", skip_serializing_if = "is_false")]
        turn_failed: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        from: Option<String>,
    },
    UserWithContent {
        content: Vec<UserContentPart>,
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(rename = "rewindId", skip_serializing_if = "Option::is_none")]
        rewind_id: Option<String>,
        #[serde(rename = "queuedPromptId", skip_serializing_if = "Option::is_none")]
        queued_prompt_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        from: Option<String>,
    },
    Peer {
        direction: PeerDirection,
        session_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        session_title: Option<String>,
        content: Vec<UserContentPart>,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
        #[serde(skip_serializing_if = "is_false")]
        failed: bool,
    },
    SubagentReport {
        agent_id: String,
        agent_name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
    },
    Event {
        kind: EventKind,
        text: String,
        failed: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
    },
    #[serde(rename = "event")]
    UntilDoneResultEvent {
        kind: EventKind,
        text: String,
        failed: bool,
        timestamp: Option<String>,
        #[serde(rename = "untilDoneResult")]
        result: crate::commands::agent::store::WatchWebUntilDoneResult,
    },
    #[serde(rename = "event")]
    LaterUntilDoneEvent {
        kind: EventKind,
        text: String,
        failed: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
        targets: Vec<crate::commands::agent::store::WatchWebWaitTarget>,
        #[serde(rename = "setAt")]
        set_at: String,
    },
    #[serde(rename = "event")]
    TodoResolutionEvent {
        kind: EventKind,
        text: String,
        failed: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
        todo: crate::commands::agent::store::WatchWebTodoEventData,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
    },
    FileAttachment {
        files: Vec<super::super::file_attachments::ChatFile>,
        caption: Option<String>,
        #[serde(skip)]
        origin: FileAttachmentOrigin,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
    },
    Assistant {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
    },
    Narration {
        text: String,
        #[serde(rename = "thinkingDurationMs", skip_serializing_if = "Option::is_none")]
        thinking_duration_ms: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
    },
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "retained for watch-web responses that use standalone thought items"
        )
    )]
    Thinking {
        text: String,
        #[serde(rename = "thinkingDurationMs", skip_serializing_if = "Option::is_none")]
        thinking_duration_ms: Option<u64>,
    },
    ToolSummary {
        summary: String,
        operations: Vec<ToolOperation>,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
    },
    #[serde(rename = "tool_summary")]
    ToolSummaryWithThinking {
        summary: String,
        operations: Vec<ToolOperation>,
        items: Vec<ToolGroupItem>,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
    },
    ToolInProgress {
        tool: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        target: Option<String>,
    },
    #[serde(rename = "tool_in_progress")]
    ToolInProgressWithThinking {
        tool: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        target: Option<String>,
        items: Vec<ToolGroupItem>,
    },
    #[serde(rename = "tool_in_progress")]
    ToolInProgressResting {
        tool: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        target: Option<String>,
        rest: Rest,
    },
    Question {
        #[serde(rename = "requestId", skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        #[serde(skip_serializing_if = "is_false")]
        cancelled: bool,
        questions: Vec<QuestionPrompt>,
        #[serde(skip_serializing_if = "Option::is_none")]
        timestamp: Option<String>,
    },
    Proposal {
        seq: i64,
        title: String,
        summary: Option<String>,
        options: Vec<ProposalOption>,
        answer: Option<ProposalAnswer>,
        resolved: bool,
        resolution: Option<ProposalResolution>,
        #[serde(rename = "sessionEndedAt", skip_serializing_if = "Option::is_none")]
        session_ended_at: Option<String>,
        comment: Option<String>,
    },
    Todo {
        seq: i64,
        title: String,
        detail: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        folded: bool,
        #[serde(rename = "addedFolded", default, skip_serializing_if = "is_false")]
        added_folded: bool,
        completed: bool,
        resolution: Option<TodoResolution>,
        #[serde(rename = "sessionEndedAt", skip_serializing_if = "Option::is_none")]
        session_ended_at: Option<String>,
        comment: Option<String>,
    },
    Permission {
        #[serde(rename = "requestId", skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        tool: String,
        description: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        command: Option<String>,
    },
    #[serde(rename = "permission")]
    PermissionWithThinking {
        #[serde(rename = "requestId", skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        tool: String,
        description: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        command: Option<String>,
        items: Vec<ToolGroupItem>,
    },
    PermissionDenied {
        seq: i64,
        #[serde(rename = "toolUseId", skip_serializing_if = "Option::is_none")]
        tool_use_id: Option<String>,
        tool: String,
        #[serde(rename = "inputSummary")]
        input_summary: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        command: Option<String>,
        reason: Option<String>,
        retryable: bool,
        resolved: bool,
        resolution: Option<PermissionDeniedResolution>,
    },
}

pub(super) fn is_pending_card(item: &ChatItem) -> bool {
    match item {
        ChatItem::Proposal {
            answer,
            resolved,
            resolution,
            ..
        } => answer.is_none() && !resolved && resolution.is_none(),
        ChatItem::Todo { resolution, .. } => resolution.is_none(),
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum ToolGroupItem {
    Thinking {
        text: String,
        #[serde(rename = "thinkingDurationMs", skip_serializing_if = "Option::is_none")]
        thinking_duration_ms: Option<u64>,
    },
    #[serde(rename = "tool_use")]
    ToolUse {
        tool: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        target: Option<String>,
        failed: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        failure: Option<ToolFailure>,
    },
    Rest(RestPeriod),
}

/// A rest as one entry of the conversation's tool calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum RestPeriod {
    /// No end is recorded, which also covers a session that died while resting.
    Resting {
        since: String,
        until: String,
    },
    Completed {
        since: String,
        #[serde(rename = "endedAt")]
        ended_at: String,
    },
    Interrupted {
        since: String,
        #[serde(rename = "endedAt")]
        ended_at: String,
    },
    CutOff {
        since: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum ToolFailure {
    Failed {
        title: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        output: Option<String>,
    },
    Denied {
        title: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum PeerDirection {
    From,
    To,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum EventKind {
    Armyknife,
    CompactBoundary,
    System,
    Hook,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ConversationResponse {
    pub(super) messages: Vec<ChatItem>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) message_image_sources: BTreeMap<usize, BTreeMap<String, Option<String>>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) confirmed_queued_prompt_ids: Vec<String>,
    pub(super) background_tasks: Vec<BackgroundTask>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) skills: Vec<SkillSuggestion>,
    #[serde(skip)]
    pub(super) skill_suggestions_from_transcript: bool,
    #[serde(skip)]
    pub(super) skill_suggestions_are_fallback: bool,
    #[serde(skip)]
    pub(super) pending_cards: Vec<super::pending_cards::PendingCard>,
    pub(super) start: usize,
    pub(super) total: usize,
    pub(super) has_unanswered_proposal: bool,
    pub(super) active_question_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) stable_start: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) stable_end: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) stable_digest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) epoch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) older_cursor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) newer_count: Option<usize>,
    #[serde(skip_serializing_if = "is_false")]
    pub(super) epoch_reset: bool,
    #[serde(skip)]
    pub(super) tail_window_start: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(skip)]
    pub(super) initial_epoch: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::commands::agent::watch_web) struct SkillSuggestion {
    pub(in crate::commands::agent::watch_web) name: String,
    pub(in crate::commands::agent::watch_web) description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::commands::agent::watch_web) struct BackgroundTask {
    pub(in crate::commands::agent::watch_web) id: String,
    pub(in crate::commands::agent::watch_web) description: String,
    pub(in crate::commands::agent::watch_web) elapsed_seconds: u64,
    pub(in crate::commands::agent::watch_web) kind: BackgroundTaskKind,
    #[serde(skip)]
    pub(in crate::commands::agent::watch_web) output_path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::commands::agent::watch_web) agent_type: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::commands::agent::watch_web) enum BackgroundTaskKind {
    Subagent,
    BackgroundTask,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum UserContentPart {
    Text { text: String },
    Image { source: String, available: bool },
    File { name: String },
}

/// A timed wait the agent put itself into. `until` is only the planned end: a user message ends it
/// earlier, and it can still be reported after that time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Rest {
    pub(super) since: String,
    pub(super) until: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct ToolOperation {
    pub(super) tool: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) target: Option<String>,
    pub(super) failed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) failure: Option<ToolFailure>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct ParentSession {
    pub(super) session_id: String,
    pub(super) title: String,
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::{ChatItem, is_pending_card};
    use crate::commands::agent::proposal::ProposalAnswer;
    use crate::commands::agent::store::{ProposalResolution, TodoResolution};

    #[rstest]
    #[case::waiting_proposal(proposal(None, false, None), true)]
    #[case::answered_proposal(
        proposal(Some(ProposalAnswer { choice: Some(0), comment: None }), true, None),
        false
    )]
    #[case::withdrawn_proposal(proposal(None, true, Some(ProposalResolution::Withdrawn)), false)]
    #[case::waiting_todo(todo(None), true)]
    #[case::resolved_todo(todo(Some(TodoResolution::Completed)), false)]
    #[case::withdrawn_todo(todo(Some(TodoResolution::Withdrawn)), false)]
    fn identifies_cards_that_still_need_a_reply(#[case] item: ChatItem, #[case] expected: bool) {
        assert_eq!(is_pending_card(&item), expected);
    }

    fn proposal(
        answer: Option<ProposalAnswer>,
        resolved: bool,
        resolution: Option<ProposalResolution>,
    ) -> ChatItem {
        ChatItem::Proposal {
            seq: 1,
            title: "Choose a sample option".to_owned(),
            summary: None,
            options: Vec::new(),
            answer,
            resolved,
            resolution,
            session_ended_at: None,
            comment: None,
        }
    }

    fn todo(resolution: Option<TodoResolution>) -> ChatItem {
        ChatItem::Todo {
            seq: 1,
            title: "Review a sample result".to_owned(),
            detail: None,
            folded: false,
            added_folded: false,
            completed: resolution.is_some(),
            resolution,
            session_ended_at: None,
            comment: None,
        }
    }
}
