use super::{AgentStatus, DisplayStatus, Engine, Session, SessionStatus, StatusColor};
use crate::shared::config::{AgentConfig, AgentStatusState};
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

    /// Its status declares the work finished, so no report is owed.
    pub(crate) fn is_done(&self, config: &AgentConfig) -> bool {
        self.agent_status
            .as_ref()
            .is_some_and(|status| config.status_state(&status.kind) == AgentStatusState::Done)
    }

    /// A crit or Human-in-the-Loop review the user has yet to finish.
    fn is_waiting_for_review(&self) -> bool {
        self.is_waiting_for_crit_review()
            || self
                .pending_human_review_ids
                .iter()
                .any(|id| is_displayable_review_marker(id))
    }

    /// The status while it holds a wait the session has not been told is over,
    /// whether or not it is stopped on it.
    pub(crate) fn unnotified_wait(&self) -> Option<&AgentStatus> {
        if !self.is_living() {
            return None;
        }
        self.agent_status
            .as_ref()
            .filter(|status| status.wait.as_ref().is_some_and(|wait| !wait.notified))
    }

    /// Waiting for someone else in a way armyknife sees the end of.
    pub(crate) fn is_waiting_on_others(&self) -> bool {
        self.is_waiting_for_review() || self.unnotified_wait().is_some()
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

    /// The turn has ended, leaving no work or permission request behind.
    pub(crate) fn is_idle(&self) -> bool {
        self.has_turn_ended()
            && !self.has_pending_bg_tasks()
            && !self.has_pending_permission_requests()
    }

    pub(crate) fn has_active_work(&self, status: SessionStatus) -> bool {
        status.is_mid_turn() || self.has_pending_bg_tasks()
    }

    /// Forgets permission requests nobody can answer any more. A process can
    /// exit during the wait without any event resolving them.
    pub(crate) fn drop_dead_permission_requests(&mut self) {
        // A failed turn can still have a request waiting for an answer.
        if matches!(
            self.status,
            SessionStatus::Stopped | SessionStatus::Paused | SessionStatus::Ended
        ) {
            self.pending_permission_agent_ids.clear();
            self.pending_permission_request_ids.clear();
            self.status_after_permission = None;
        }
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
            if self.is_waiting_for_review() {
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
    /// The turn is in progress, whether working or blocked on the user.
    pub(crate) fn is_mid_turn(self) -> bool {
        matches!(self, Self::Running | Self::WaitingInput)
    }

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
    use super::super::{AgentStatus, Engine};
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

    /// Pairs of (has a background task, has a subagent).
    const NO_WORK: &[(bool, bool)] = &[(false, false)];
    const PENDING_WORK: &[(bool, bool)] = &[(true, false), (false, true), (true, true)];

    use SessionStatus::{Ended, Failed, Paused, Running, Stopped, WaitingInput};

    #[rstest]
    #[case::running(Running, NO_WORK, false, &["mid_turn", "turn_running", "active_work"], DisplayStatus::Running)]
    #[case::running_permission(Running, NO_WORK, true, &["mid_turn", "turn_running", "permission", "active_work", "permission_kept"], DisplayStatus::Running)]
    #[case::running_work(Running, PENDING_WORK, false, &["mid_turn", "turn_running", "bg_tasks", "active_work"], DisplayStatus::Running)]
    #[case::running_work_permission(Running, PENDING_WORK, true, &["mid_turn", "turn_running", "bg_tasks", "permission", "active_work", "permission_kept"], DisplayStatus::Running)]
    #[case::waiting(WaitingInput, NO_WORK, false, &["mid_turn", "active_work"], DisplayStatus::WaitingInput)]
    #[case::waiting_permission(WaitingInput, NO_WORK, true, &["mid_turn", "permission", "active_work", "permission_kept"], DisplayStatus::WaitingInput)]
    #[case::waiting_work(WaitingInput, PENDING_WORK, false, &["mid_turn", "bg_tasks", "active_work"], DisplayStatus::WaitingInput)]
    #[case::waiting_work_permission(WaitingInput, PENDING_WORK, true, &["mid_turn", "bg_tasks", "permission", "active_work", "permission_kept"], DisplayStatus::WaitingInput)]
    #[case::stopped(Stopped, NO_WORK, false, &["turn_ended", "idle"], DisplayStatus::UnreadStopped)]
    #[case::stopped_permission(Stopped, NO_WORK, true, &["turn_ended", "permission"], DisplayStatus::UnreadStopped)]
    #[case::stopped_work(Stopped, PENDING_WORK, false, &["turn_ended", "bg_tasks", "active_work"], DisplayStatus::Background)]
    #[case::stopped_work_permission(Stopped, PENDING_WORK, true, &["turn_ended", "bg_tasks", "permission", "active_work"], DisplayStatus::Background)]
    #[case::failed(Failed, NO_WORK, false, &[], DisplayStatus::Failed)]
    #[case::failed_permission(Failed, NO_WORK, true, &["permission", "permission_kept"], DisplayStatus::Failed)]
    #[case::failed_work(Failed, PENDING_WORK, false, &["bg_tasks", "active_work"], DisplayStatus::Failed)]
    #[case::failed_work_permission(Failed, PENDING_WORK, true, &["bg_tasks", "permission", "active_work", "permission_kept"], DisplayStatus::Failed)]
    #[case::paused(Paused, NO_WORK, false, &["turn_ended", "idle"], DisplayStatus::Paused)]
    #[case::paused_permission(Paused, NO_WORK, true, &["turn_ended", "permission"], DisplayStatus::Paused)]
    #[case::paused_work(Paused, PENDING_WORK, false, &["turn_ended", "bg_tasks", "active_work"], DisplayStatus::Paused)]
    #[case::paused_work_permission(Paused, PENDING_WORK, true, &["turn_ended", "bg_tasks", "permission", "active_work"], DisplayStatus::Paused)]
    #[case::ended(Ended, NO_WORK, false, &[], DisplayStatus::Ended)]
    #[case::ended_permission(Ended, NO_WORK, true, &["permission"], DisplayStatus::Ended)]
    #[case::ended_work(Ended, PENDING_WORK, false, &["bg_tasks", "active_work"], DisplayStatus::Ended)]
    #[case::ended_work_permission(Ended, PENDING_WORK, true, &["bg_tasks", "permission", "active_work"], DisplayStatus::Ended)]
    fn session_state_table(
        #[case] status: SessionStatus,
        #[case] work: &[(bool, bool)],
        #[case] has_permission_request: bool,
        #[case] holds: &[&str],
        #[case] display_status: DisplayStatus,
        #[values(false, true)] has_agent_status: bool,
    ) {
        let actual: Vec<_> = work
            .iter()
            .map(|&(has_bg_task, has_subagent)| {
                let mut s = session(status, None);
                if has_bg_task {
                    s.pending_bg_task_ids.insert("bg-1".to_string());
                }
                if has_subagent {
                    s.pending_agent_task_ids.insert("agent-1".to_string());
                }
                if has_permission_request {
                    s.pending_permission_agent_ids.insert("agent-1".to_string());
                }
                if has_agent_status {
                    s.agent_status = Some(AgentStatus {
                        kind: "wait".to_string(),
                        note: "fixture note".to_string(),
                        set_at: None,
                        wait: None,
                    });
                }
                let mut decoded = s.clone();
                decoded.drop_dead_permission_requests();
                let names: Vec<_> = [
                    ("mid_turn", s.status.is_mid_turn()),
                    ("turn_running", s.is_turn_running()),
                    ("turn_ended", s.has_turn_ended()),
                    ("bg_tasks", s.has_pending_bg_tasks()),
                    ("permission", s.has_pending_permission_requests()),
                    ("active_work", s.has_active_work(s.status)),
                    ("idle", s.is_idle()),
                    ("permission_kept", decoded.has_pending_permission_requests()),
                ]
                .into_iter()
                .filter_map(|(name, holds)| holds.then_some(name))
                .collect();
                (names, s.display_status())
            })
            .collect();

        assert_eq!(actual, vec![(holds.to_vec(), display_status); work.len()]);
    }
}
