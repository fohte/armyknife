use super::{DisplayStatus, Engine, Session, SessionStatus, StatusColor};
use crate::shared::human_in_the_loop::is_displayable_review_marker;
use chrono::Utc;

impl Session {
    pub(crate) fn is_living(&self) -> bool {
        self.archived_at.is_none() && self.status != SessionStatus::Ended
    }

    pub(crate) fn is_direct_child_of(&self, parent_id: &str) -> bool {
        self.ancestor_session_ids.last().map(String::as_str) == Some(parent_id)
    }

    /// A `Stopped` session is unread while `read_at` is unset. Drives the `✱` glyph.
    pub fn is_unread_stopped(&self) -> bool {
        self.status == SessionStatus::Stopped && self.read_at.is_none()
    }

    /// True if this session has pending background task or Task-tool subagent
    /// IDs. `pending_bg_task_ids` includes Claude Code task IDs and
    /// `a agent bg run`'s runtime marker.
    pub fn has_pending_bg_tasks(&self) -> bool {
        !self.pending_bg_task_ids.is_empty() || !self.pending_agent_task_ids.is_empty()
    }

    pub(crate) fn is_turn_running(&self) -> bool {
        self.status == SessionStatus::Running
    }

    /// Background tasks and subagents may outlive the turn.
    pub(crate) fn has_turn_ended(&self) -> bool {
        matches!(self.status, SessionStatus::Stopped | SessionStatus::Paused)
    }

    pub(crate) fn has_active_work(&self, status: SessionStatus) -> bool {
        matches!(status, SessionStatus::Running | SessionStatus::WaitingInput)
            || self.has_pending_bg_tasks()
    }

    /// True if any agent (main thread or subagent) in this session is
    /// currently blocked on a permission prompt. See
    /// `pending_permission_agent_ids` for what forces this to clear.
    pub fn has_pending_permission_requests(&self) -> bool {
        !self.pending_permission_agent_ids.is_empty()
    }

    /// The status apart from any permission wait.
    pub(crate) fn status_behind_permission_wait(&self) -> SessionStatus {
        if self.status == SessionStatus::WaitingInput {
            self.status_after_permission
                .unwrap_or(SessionStatus::Running)
        } else {
            self.status
        }
    }

    /// Enters `WaitingInput`, to return to `status_after_permission` afterwards.
    pub(crate) fn wait_for_input(&mut self, status_after_permission: SessionStatus) {
        self.status = SessionStatus::WaitingInput;
        self.status_after_permission = Some(match status_after_permission {
            // A process that asks for permission is no longer paused.
            SessionStatus::Paused => SessionStatus::Stopped,
            status => status,
        });
    }

    /// Records the main turn's status. A pending permission request keeps the
    /// session at `WaitingInput` until it is resolved.
    pub(crate) fn set_turn_status(&mut self, status: SessionStatus) {
        if self.has_pending_permission_requests() {
            self.wait_for_input(status);
        } else {
            self.status = status;
            self.status_after_permission = None;
        }
    }

    /// Leaves `WaitingInput` once no permission request is pending. A status
    /// written directly during the wait, such as `Ended`, is kept.
    pub(crate) fn finish_permission_wait(&mut self) {
        if self.status != SessionStatus::WaitingInput || self.has_pending_permission_requests() {
            return;
        }
        self.status = self.status_behind_permission_wait();
        self.status_after_permission = None;
    }

    /// The main turn ran to its end, leaving a result to read.
    pub(crate) fn complete_turn(&mut self) {
        self.set_turn_status(SessionStatus::Stopped);
        self.read_at = None;
    }

    /// The main turn was cut off, leaving nothing new to read.
    pub(crate) fn interrupt_turn(&mut self) {
        self.set_turn_status(SessionStatus::Stopped);
        self.read_at.get_or_insert_with(Utc::now);
    }

    /// Status implied by the latest Codex turn. Codex fires no `Stop` hook for
    /// a failed or interrupted turn, so the stored status stays `Running`.
    pub(crate) fn status_after_codex_turn(&self, turn_status: &str) -> Option<SessionStatus> {
        match turn_status {
            "failed" => Some(SessionStatus::Failed),
            "interrupted" if self.has_pending_permission_requests() => {
                Some(SessionStatus::WaitingInput)
            }
            "interrupted" => Some(SessionStatus::Stopped),
            _ => None,
        }
    }

    /// Presentation status for this session. A stopped main loop with pending
    /// background work is `WaitingInput` when the Crit client is waiting for a
    /// review or a Human-in-the-Loop review is still live with its document in
    /// place, and `Background` otherwise. Codex hooks do not report background
    /// task IDs, so its review markers also qualify for this display state.
    /// Notifications, `auto_pause`, `auto_compact`, and `sweep` read persisted
    /// status or `has_pending_bg_tasks` directly and must not switch to this.
    pub fn display_status(&self) -> DisplayStatus {
        // Checking a marker inspects a process, a lock file, and the document,
        // and the TUI calls this for every session on each redraw.
        if self.status == SessionStatus::Stopped
            && (self.has_pending_bg_tasks() || self.engine == Engine::Codex)
        {
            if self.is_waiting_for_crit_review()
                || self
                    .pending_human_review_ids
                    .iter()
                    .any(|id| is_displayable_review_marker(id))
            {
                return DisplayStatus::WaitingInput;
            }
            if self.has_pending_bg_tasks() {
                return DisplayStatus::Background;
            }
        }
        if self.is_unread_stopped() {
            return DisplayStatus::UnreadStopped;
        }
        match self.status {
            SessionStatus::Running => DisplayStatus::Running,
            SessionStatus::WaitingInput => DisplayStatus::WaitingInput,
            SessionStatus::Stopped => DisplayStatus::Stopped,
            SessionStatus::Failed => DisplayStatus::Failed,
            SessionStatus::Paused => DisplayStatus::Paused,
            SessionStatus::Ended => DisplayStatus::Ended,
        }
    }

    /// Status symbol that also reflects unread state and in-flight
    /// background tasks. See `display_status`.
    pub fn display_symbol(&self) -> &'static str {
        self.display_status().display_symbol()
    }
}

impl SessionStatus {
    pub(crate) fn initial_watch_web_launch(has_initial_prompt: Option<bool>) -> Self {
        if has_initial_prompt == Some(false) {
            Self::Stopped
        } else {
            Self::Running
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::WaitingInput => "waiting",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
            Self::Paused => "paused",
            Self::Ended => "ended",
        }
    }
}

impl DisplayStatus {
    pub fn display_symbol(&self) -> &'static str {
        match self {
            Self::Running => "●",
            Self::WaitingInput => "◐",
            Self::Stopped | Self::Ended => "○",
            Self::Failed => "✗",
            Self::UnreadStopped => "✱",
            Self::Paused => "⏸",
            Self::Background => "◎",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Background => "bg",
            Self::WaitingInput => "waiting",
            Self::Stopped | Self::UnreadStopped => "stopped",
            Self::Failed => "failed",
            Self::Paused => "paused",
            Self::Ended => "ended",
        }
    }

    pub fn color(&self) -> StatusColor {
        match self {
            Self::Running => StatusColor::Green,
            Self::WaitingInput => StatusColor::Yellow,
            Self::Background => StatusColor::Cyan,
            Self::Failed => StatusColor::Red,
            Self::Paused => StatusColor::Dim,
            Self::Stopped | Self::UnreadStopped | Self::Ended => StatusColor::Gray,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Engine;
    use super::*;
    use chrono::{DateTime, Utc};
    use rstest::rstest;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    fn session(status: SessionStatus, read_at: Option<DateTime<Utc>>) -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: "s".to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/tmp/test"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[rstest]
    #[case::running_unread(SessionStatus::Running, None, false, false, "\u{25cf}")]
    #[case::running_read(SessionStatus::Running, Some(()), false, false, "\u{25cf}")]
    // A session actually running is `Running` regardless of a bg task -- only
    // an idle main loop with a pending bg task and no crit link renders as
    // `Background`.
    #[case::running_with_bg_task(SessionStatus::Running, None, true, false, "\u{25cf}")]
    #[case::stopped_with_bg_task(SessionStatus::Stopped, None, true, false, "\u{25ce}")]
    #[case::crit_review_waiting(SessionStatus::Stopped, Some(()), true, true, "\u{25d0}")]
    #[case::running_with_crit_review(SessionStatus::Running, None, true, true, "\u{25cf}")]
    #[case::crit_without_pending_task(SessionStatus::Stopped, Some(()), false, true, "\u{25cb}")]
    #[case::waiting_unread(SessionStatus::WaitingInput, None, false, false, "\u{25d0}")]
    #[case::stopped_unread(SessionStatus::Stopped, None, false, false, "\u{2731}")]
    #[case::stopped_read(SessionStatus::Stopped, Some(()), false, false, "\u{25cb}")]
    #[case::failed(SessionStatus::Failed, None, false, false, "\u{2717}")]
    #[case::paused_unread(SessionStatus::Paused, None, false, false, "\u{23f8}")]
    #[case::paused_read(SessionStatus::Paused, Some(()), false, false, "\u{23f8}")]
    #[case::ended_unread(SessionStatus::Ended, None, false, false, "\u{25cb}")]
    #[case::ended_read(SessionStatus::Ended, Some(()), false, false, "\u{25cb}")]
    fn session_display_symbol_table(
        #[case] status: SessionStatus,
        #[case] read_marker: Option<()>,
        #[case] has_bg_task: bool,
        #[case] has_crit_link: bool,
        #[case] expected: &str,
    ) {
        let read_at = read_marker.map(|()| Utc::now());
        let mut s = session(status, read_at);
        if has_bg_task {
            s.pending_bg_task_ids.insert("bg-1".to_string());
        }
        if has_crit_link {
            s.crit_urls
                .push("https://crit.example/review/1".to_string());
        }
        assert_eq!(s.display_symbol(), expected);
    }

    #[rstest]
    #[case::claude_crit_requires_background_task(
        Engine::Claude,
        SessionStatus::Stopped,
        false,
        true,
        false,
        false,
        DisplayStatus::Stopped
    )]
    #[case::claude_review_requires_background_task(
        Engine::Claude,
        SessionStatus::Stopped,
        false,
        false,
        true,
        false,
        DisplayStatus::Stopped
    )]
    #[case::claude_crit_with_background_task(
        Engine::Claude,
        SessionStatus::Stopped,
        true,
        true,
        false,
        true,
        DisplayStatus::WaitingInput
    )]
    #[case::codex_crit_wait(
        Engine::Codex,
        SessionStatus::Stopped,
        false,
        true,
        false,
        false,
        DisplayStatus::WaitingInput
    )]
    #[case::codex_pr_review_wait(
        Engine::Codex,
        SessionStatus::Stopped,
        false,
        false,
        true,
        false,
        DisplayStatus::WaitingInput
    )]
    #[case::codex_without_review(
        Engine::Codex,
        SessionStatus::Stopped,
        false,
        false,
        false,
        false,
        DisplayStatus::Stopped
    )]
    #[case::failed_status_is_not_promoted_by_background_markers(
        Engine::Claude,
        SessionStatus::Failed,
        true,
        true,
        true,
        true,
        DisplayStatus::Failed
    )]
    #[case::codex_other_background_task(
        Engine::Codex,
        SessionStatus::Stopped,
        true,
        false,
        false,
        true,
        DisplayStatus::Background
    )]
    #[case::running_codex_review(
        Engine::Codex,
        SessionStatus::Running,
        false,
        true,
        false,
        false,
        DisplayStatus::Running
    )]
    fn review_markers_affect_display_status_without_changing_pending_background_work(
        #[case] engine: Engine,
        #[case] status: SessionStatus,
        #[case] has_background_task: bool,
        #[case] has_crit_link: bool,
        #[case] has_human_review: bool,
        #[case] expected_pending: bool,
        #[case] expected_status: DisplayStatus,
    ) {
        let mut session = session(status, Some(Utc::now()));
        session.engine = engine;
        if has_background_task {
            session.pending_bg_task_ids.insert("task-1".to_string());
        }
        if has_crit_link {
            session
                .crit_urls
                .push("https://crit.example/review/1".to_string());
        }
        if has_human_review {
            session
                .pending_human_review_ids
                .insert("review-id".to_string());
        }
        assert_eq!(
            (session.has_pending_bg_tasks(), session.display_status()),
            (expected_pending, expected_status)
        );
    }

    #[rstest]
    #[case::codex_stopped(Engine::Codex, false, DisplayStatus::Stopped)]
    #[case::claude_background(Engine::Claude, true, DisplayStatus::Background)]
    fn finished_crit_review_does_not_keep_a_stopped_session_waiting(
        #[case] engine: Engine,
        #[case] has_background_task: bool,
        #[case] expected_status: DisplayStatus,
    ) {
        let mut session = session(SessionStatus::Stopped, Some(Utc::now()));
        session.engine = engine;
        let url = "https://example.test/review";
        session.crit_urls.push(url.to_string());
        session.crit_not_waiting_urls.insert(url.to_string());
        if has_background_task {
            session
                .pending_bg_task_ids
                .insert("fixture-task".to_string());
        }

        assert_eq!(session.display_status(), expected_status);
    }

    enum Editor {
        Gone,
        OwnerRunning,
        HoldingLock,
    }

    enum Draft {
        Written,
        Deleted,
    }

    #[rstest]
    #[case::codex_gone(
        Engine::Codex,
        false,
        Some(()),
        Editor::Gone,
        Draft::Written,
        DisplayStatus::Stopped
    )]
    #[case::codex_gone_unread(
        Engine::Codex,
        false,
        None,
        Editor::Gone,
        Draft::Written,
        DisplayStatus::UnreadStopped
    )]
    #[case::codex_gone_with_background_task(
        Engine::Codex,
        true,
        Some(()),
        Editor::Gone,
        Draft::Written,
        DisplayStatus::Background
    )]
    #[case::claude_gone_with_background_task(
        Engine::Claude,
        true,
        Some(()),
        Editor::Gone,
        Draft::Written,
        DisplayStatus::Background
    )]
    #[case::codex_owner_running(
        Engine::Codex,
        false,
        Some(()),
        Editor::OwnerRunning,
        Draft::Written,
        DisplayStatus::WaitingInput
    )]
    #[case::claude_owner_running_with_background_task(
        Engine::Claude,
        true,
        Some(()),
        Editor::OwnerRunning,
        Draft::Written,
        DisplayStatus::WaitingInput
    )]
    #[case::codex_holding_lock(
        Engine::Codex,
        false,
        Some(()),
        Editor::HoldingLock,
        Draft::Written,
        DisplayStatus::WaitingInput
    )]
    #[case::codex_owner_running_without_draft(
        Engine::Codex,
        false,
        Some(()),
        Editor::OwnerRunning,
        Draft::Deleted,
        DisplayStatus::Stopped
    )]
    #[case::claude_owner_running_with_background_task_without_draft(
        Engine::Claude,
        true,
        Some(()),
        Editor::OwnerRunning,
        Draft::Deleted,
        DisplayStatus::Background
    )]
    #[case::codex_holding_lock_without_draft(
        Engine::Codex,
        false,
        Some(()),
        Editor::HoldingLock,
        Draft::Deleted,
        DisplayStatus::Stopped
    )]
    fn only_the_marker_of_an_open_review_keeps_a_stopped_session_waiting(
        #[case] engine: Engine,
        #[case] has_background_task: bool,
        #[case] read_marker: Option<()>,
        #[case] editor: Editor,
        #[case] draft: Draft,
        #[case] expected: DisplayStatus,
    ) {
        let temp_dir = tempfile::TempDir::new().expect("temp dir creation should succeed");
        let draft_path = temp_dir.path().join("draft.md");
        if matches!(draft, Draft::Written) {
            std::fs::write(&draft_path, "Fixture draft.").expect("draft should be written");
        }
        let pid = std::process::id();
        let process_started_at = match editor {
            Editor::OwnerRunning => crate::infra::process::process_start_time(pid)
                .expect("own process start time should be readable"),
            Editor::Gone | Editor::HoldingLock => "exited".to_string(),
        };
        let _lock = matches!(editor, Editor::HoldingLock).then(|| {
            crate::shared::human_in_the_loop::LockGuard::acquire(&draft_path)
                .expect("review lock should be acquired")
        });
        let mut session = session(SessionStatus::Stopped, read_marker.map(|()| Utc::now()));
        session.engine = engine;
        if has_background_task {
            session.pending_bg_task_ids.insert("task-1".to_string());
        }
        session.pending_human_review_ids.insert(
            [
                "review-id",
                "v3",
                "123",
                &draft_path.display().to_string(),
                "",
                &pid.to_string(),
                &process_started_at,
            ]
            .join("\0"),
        );

        assert_eq!(session.display_status(), expected);
    }

    #[rstest]
    #[case::neither(false, false, false)]
    #[case::bg_only(true, false, true)]
    #[case::agent_only(false, true, true)]
    #[case::both(true, true, true)]
    fn session_has_pending_bg_tasks_table(
        #[case] bg_pending: bool,
        #[case] agent_pending: bool,
        #[case] expected: bool,
    ) {
        let mut s = session(SessionStatus::Stopped, None);
        if bg_pending {
            s.pending_bg_task_ids.insert("bg-1".to_string());
        }
        if agent_pending {
            s.pending_agent_task_ids.insert("agent-1".to_string());
        }
        assert_eq!(s.has_pending_bg_tasks(), expected);
    }

    #[rstest]
    #[case::empty(&[], false)]
    #[case::non_empty(&["agent-1"], true)]
    fn session_has_pending_permission_requests_table(
        #[case] pending: &[&str],
        #[case] expected: bool,
    ) {
        let mut s = session(SessionStatus::WaitingInput, None);
        s.pending_permission_agent_ids = pending.iter().map(|id| (*id).to_string()).collect();
        assert_eq!(s.has_pending_permission_requests(), expected);
    }
}
