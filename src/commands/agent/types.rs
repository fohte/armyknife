use anyhow::Result;
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;

use super::error::CcError;

mod agent_status;
mod session;
mod status;
pub use agent_status::{AgentStatus, AgentWait, ObservedTarget, WaitTarget};
pub use session::{
    ChildLaunchPermission, PersistentSkillDelivery, PersistentSkillState, Session,
    SessionPrContext, WebUiRegistration,
};

/// Which coding agent CLI hosts a session. Determines the process name to
/// look for in a tmux pane, and which binary/subcommand `a agent new` /
/// `a agent resume` launch. Defaults to `Claude` (`#[serde(default)]` on
/// `Session::engine`) so stored session records predating this field, and
/// hook invocations that don't pass `--engine`, keep behaving exactly as
/// before Codex support existed.
#[cfg_attr(feature = "schema-gen", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    #[default]
    Claude,
    Codex,
}

impl Engine {
    /// Tells the engine that issued a session ID: Codex thread IDs are UUIDv7,
    /// while Claude session IDs are UUIDv4.
    pub fn from_session_id(session_id: &str) -> Option<Self> {
        match uuid::Uuid::try_parse(session_id).ok()?.get_version_num() {
            4 => Some(Self::Claude),
            7 => Some(Self::Codex),
            _ => None,
        }
    }

    /// Process name to look for in a tmux pane's process tree.
    pub fn process_name(&self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }
}

/// Effort levels for `claude --effort` and Codex `turn/start`.
/// `persistent` is Codex-only.
/// A closed set so a typo is rejected
/// at parse time instead of reaching the CLI, which would silently fall back to
/// its default effort.
#[cfg_attr(feature = "schema-gen", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    Low,
    Medium,
    High,
    #[serde(rename = "xhigh")]
    #[value(name = "xhigh")]
    XHigh,
    Max,
    Persistent,
}

impl ReasoningEffort {
    /// Persistent mode is Codex's; `claude --effort` has no such level.
    pub fn is_supported_by(self, engine: Engine) -> bool {
        self != Self::Persistent || engine == Engine::Codex
    }

    /// The wire value passed to the engine.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
            Self::Persistent => "persistent",
        }
    }
}

/// Tmux user option name for storing an agent session ID.
/// User options in tmux are prefixed with '@' and persist until explicitly unset.
/// Uses a descriptive name to avoid conflicts with other potential armyknife options.
pub const TMUX_SESSION_OPTION: &str = "@armyknife-last-agent-session-id";

/// Pre-rename name of [`TMUX_SESSION_OPTION`]. Panes that were already open
/// when the rename shipped still carry it, and nothing rewrites the option
/// for a session that is already running, so reads fall back to it.
pub const TMUX_SESSION_OPTION_LEGACY: &str = "@armyknife-last-claude-code-session-id";

/// Resolves an agent session-id pane option by trying [`TMUX_SESSION_OPTION`]
/// first and falling back to [`TMUX_SESSION_OPTION_LEGACY`], so callers built
/// on either a direct tmux lookup or an abstraction over one (e.g.
/// `peer::wake`'s `Host` trait) share the same fallback order instead of
/// each re-deriving it.
pub fn resolve_session_option(read: impl Fn(&str) -> Option<String>) -> Option<String> {
    resolve_session_option_with(|option| Ok(read(option)))
        .ok()
        .flatten()
}

/// Resolves the pane options while preserving errors from the underlying read.
pub(crate) fn resolve_session_option_with(
    mut read: impl FnMut(&str) -> Result<Option<String>>,
) -> Result<Option<String>> {
    match read(TMUX_SESSION_OPTION)? {
        Some(session_id) => Ok(Some(session_id)),
        None => read(TMUX_SESSION_OPTION_LEGACY),
    }
}

/// Tmux window-scoped user option holding the aggregated Claude Code status
/// symbols for the window. `a agent hook event` writes it whenever a session's state
/// changes, so tmux's `window-status-format` can read `#{@armyknife-cc-window-status}`
/// directly instead of re-running `a agent tmux window-status` on every redraw.
pub const TMUX_WINDOW_STATUS_OPTION: &str = "@armyknife-cc-window-status";

/// Tmux window-scoped user option mirroring the `label` of the window's
/// (first, in pane order) labeled Claude Code session. Kept in sync
/// whenever `sync_window_option` runs, so `window-status-format` can show
/// a user-set title (via `a agent watch`'s rename key) without opening the
/// TUI. Empty when no session in the window has a label; tmux's own
/// `window-status-format` is expected to fall back to `#W` in that case.
pub const TMUX_WINDOW_TITLE_OPTION: &str = "@armyknife-cc-window-title";

/// Key used in `Session::pending_permission_agent_ids` for hook events fired
/// on the main thread (i.e. `HookInput::agent_id` is absent). Claude Code
/// never emits a real `agent_id` equal to this value: per
/// https://code.claude.com/docs/en/hooks.md, `agent_id` is only ever set
/// for hooks that fire inside a subagent.
pub const MAIN_THREAD_AGENT_KEY: &str = "__main__";

/// Runtime-only marker used to include `a agent bg run` tasks in shared
/// pending-background-task behavior without persisting registry state.
pub(crate) const BG_RUN_PENDING_TASK_MARKER: &str = "__armyknife_bg_run_pending__";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TmuxInfo {
    pub session_name: String,
    pub window_name: String,
    pub window_index: u32,
    pub pane_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub socket_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Running,
    WaitingInput,
    Stopped,
    Failed,
    /// Stopped session that was automatically terminated after the
    /// `auto_pause` timeout elapsed. The session record is preserved so that
    /// `agent resume` can restore the conversation.
    Paused,
    /// Session has ended. Claude Code confirms this through SessionEnd;
    /// Codex requires a confirmed CLI exit, close, or thread takeover. Kept
    /// in the store for resume metadata and garbage-collected after a retention
    /// period.
    Ended,
}

/// Semantic color of a session status, independent of the output medium.
///
/// Each renderer maps this to its own medium (ANSI escapes for the terminal
/// table, tmux style markup for the status bar), so the status-to-color
/// decision lives in one place and cannot drift between renderers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusColor {
    Green,
    Yellow,
    Cyan,
    Red,
    Gray,
    Dim,
}

/// Presentation-only status derived from session status, unread state,
/// pending background tasks, and review state. See
/// `Session::display_status`.
///
/// Deliberately not `Serialize`/`Deserialize`: this is a derived, presentation-only
/// view and must never leak into the on-disk `Session`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayStatus {
    Running,
    WaitingInput,
    Stopped,
    Failed,
    /// `Stopped` session with something unread. See `Session::read_at`.
    UnreadStopped,
    Paused,
    Ended,
    /// The main loop is stopped with a pending background task and no linked
    /// crit or Human-in-the-Loop review. See `Session::has_pending_bg_tasks`.
    Background,
}

/// Common fields present in all hook events.
#[derive(Debug, Clone, Deserialize)]
pub struct HookInput {
    pub session_id: String,
    pub cwd: PathBuf,
    #[serde(default)]
    pub transcript_path: Option<PathBuf>,
    #[serde(default)]
    pub turn_id: Option<String>,

    /// Which coding agent CLI fired this hook. Never present in the JSON
    /// payload itself (`#[serde(default)]` -- neither Claude Code nor Codex
    /// send an `engine` field); `hook.rs::run` overwrites this from
    /// `HookArgs::engine` (the `--engine` CLI flag) right after parsing.
    #[serde(default)]
    pub engine: Engine,

    /// Runtime model supplied by Codex hooks and Claude Code SessionStart.
    #[serde(default)]
    pub model: Option<String>,

    /// Runtime model selected by Claude Code's PostModelSwitch hook.
    #[serde(default)]
    pub to_model: Option<String>,

    /// Runtime effort included by Claude Code on supported hook events.
    #[serde(default)]
    pub effort: Option<HookEffort>,

    // SessionStart event fields
    /// Source of the session start event: "startup" (new session) or "resume" (session restore).
    /// Used to skip "startup" events on `claude -c` which create unwanted empty sessions.
    #[serde(default)]
    pub source: Option<String>,

    // UserPromptSubmit event fields
    /// Claude Code gives the prompts it reads inside a running turn that turn's ID.
    #[serde(default)]
    pub prompt_id: Option<String>,
    #[serde(default)]
    pub prompt: Option<String>,

    // Notification event fields
    #[serde(default)]
    pub notification_type: Option<String>,

    // Tool event fields
    #[serde(default)]
    pub tool_name: Option<String>,
    #[serde(default)]
    pub tool_input: Option<ToolInput>,
    #[serde(default)]
    pub tool_response: Option<serde_json::Value>,

    #[serde(default)]
    pub tool_use_id: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,

    /// Identifies which subagent fired this hook event. `Stop`'s
    /// `background_tasks[].id` uses the same value for a `type == "subagent"`
    /// entry, which lets the `Stop` handler reconcile
    /// `Session::pending_permission_agent_ids` against still-live subagents.
    #[serde(default)]
    pub agent_id: Option<String>,

    /// Claude Code's own task registry snapshot. Per
    /// https://code.claude.com/docs/en/hooks.md (Stop input / SubagentStop
    /// input), Claude Code v2.1.145+ populates this on both `Stop` and
    /// `SubagentStop` input, but armyknife only wires the `Stop` hook (see
    /// `hook.rs`), so this is only ever read there. Older builds omit the
    /// field entirely, which deserializes to an empty vec. An entry
    /// disappears once its task is no longer in flight or scheduled -- the
    /// docs describe the array itself as empty whenever nothing is
    /// in-flight/scheduled, so presence in this list is the pending signal,
    /// not any particular `status` string.
    #[serde(default)]
    pub background_tasks: Vec<BackgroundTask>,

    /// Session-scoped scheduled runs reported in Claude Code Stop input.
    #[serde(default)]
    pub session_crons: Vec<serde_json::Value>,

    /// Whether a previous Stop hook kept the current turn running.
    #[serde(default)]
    pub stop_hook_active: bool,

    /// The `Stop` or `StopFailure` hook payload's final assistant message of
    /// the turn, which avoids re-reading the transcript (see `hook.rs`'s
    /// `last_message` update). Always present for Codex; absent for older
    /// Claude Code versions.
    #[serde(default)]
    pub last_assistant_message: Option<String>,

    /// Claude Code's StopFailure error type. See https://code.claude.com/docs/en/hooks.
    #[serde(default)]
    pub error: Option<String>,

    /// Additional details included in Claude Code's StopFailure hook input.
    #[serde(default)]
    pub error_details: Option<String>,

    // Ignore other fields from Claude Code / Codex hooks
    #[serde(flatten)]
    _extra: serde_json::Value,
}

/// Effort payload included by Claude Code hooks.
#[derive(Debug, Clone, Deserialize)]
pub struct HookEffort {
    #[serde(default)]
    pub level: Option<String>,
}

impl HookInput {
    /// ID returned when a Bash command becomes a background task, whether it was
    /// launched as one or moved there on timeout.
    pub fn launched_background_task_id(&self) -> Option<&str> {
        if self.engine != Engine::Claude || self.tool_name.as_deref() != Some("Bash") {
            return None;
        }

        self.tool_response
            .as_ref()?
            .get("backgroundTaskId")?
            .as_str()
    }

    /// IDs of Bash background tasks that Claude Code's task registry reports
    /// as still in flight or scheduled, per
    /// `background_tasks` (see its doc comment). Filtered to
    /// `type == "shell"` since `background_tasks` also covers Task-tool
    /// subagents (tracked separately via `pending_agent_task_ids`) and other
    /// task-registry entry types armyknife does not act on.
    pub fn pending_bg_task_ids(&self) -> BTreeSet<String> {
        self.pending_task_ids_of_type("shell")
    }

    /// IDs of Task-tool subagents that Claude Code's task registry reports
    /// as still in flight or scheduled, per `background_tasks` (see its doc
    /// comment). Filtered to `type == "subagent"` since `background_tasks`
    /// also covers Bash bg shells (tracked separately via
    /// `pending_bg_task_ids`) and other task-registry entry types armyknife
    /// does not act on.
    pub fn pending_agent_task_ids(&self) -> BTreeSet<String> {
        self.pending_task_ids_of_type("subagent")
    }

    fn pending_task_ids_of_type(&self, task_type: &str) -> BTreeSet<String> {
        self.background_tasks
            .iter()
            .filter(|t| t.task_type == task_type)
            .map(|t| t.id.clone())
            .collect()
    }
}

/// One entry of `HookInput::background_tasks`. Only `id` and `type` are
/// consumed by armyknife; `status`, `description`, `command`, `agent_type`
/// are accepted implicitly (serde ignores unlisted JSON keys).
#[derive(Debug, Clone, Deserialize)]
pub struct BackgroundTask {
    pub id: String,
    #[serde(rename = "type")]
    pub task_type: String,
}

/// Tool input data from tool-use hook events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolInput {
    /// Command for Bash tool
    pub command: Option<String>,
    /// Skill name for Claude Code's Skill tool
    pub skill: Option<String>,
    /// File path for Read/Write/Edit tools
    pub file_path: Option<String>,
    /// Pattern for Grep/Glob tools
    pub pattern: Option<String>,
    /// Original arguments retained for watch-web permission inspection.
    pub raw: serde_json::Value,
}

// Never fails: Codex passes a tool's raw arguments as `tool_input`, so it can
// be a bare string or hold non-string values under these keys.
impl<'de> Deserialize<'de> for ToolInput {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        let field = |key: &str| value.get(key)?.as_str().map(str::to_string);
        Ok(Self {
            command: field("command"),
            skill: field("skill"),
            file_path: field("file_path"),
            pattern: field("pattern"),
            raw: value,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEvent {
    SessionStart,
    PreCompact,
    UserPromptSubmit,
    PreToolUse,
    PostToolUse,
    PermissionRequest,
    PermissionDenied,
    Notification,
    Stop,
    StopFailure,
    Interrupt,
    PostModelSwitch,
    SessionEnd,
}

impl HookEvent {
    pub fn from_str(s: &str) -> Result<Self> {
        match s {
            "session-start" => Ok(Self::SessionStart),
            "pre-compact" => Ok(Self::PreCompact),
            "user-prompt-submit" => Ok(Self::UserPromptSubmit),
            "pre-tool-use" => Ok(Self::PreToolUse),
            "post-tool-use" => Ok(Self::PostToolUse),
            "permission-request" => Ok(Self::PermissionRequest),
            "permission-denied" => Ok(Self::PermissionDenied),
            "notification" => Ok(Self::Notification),
            "stop" => Ok(Self::Stop),
            "stop-failure" => Ok(Self::StopFailure),
            "interrupt" => Ok(Self::Interrupt),
            "post-model-switch" => Ok(Self::PostModelSwitch),
            "session-end" => Ok(Self::SessionEnd),
            _ => Err(CcError::UnknownHookEvent(s.to_string()).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[test]
    fn hook_input_keeps_the_codex_stop_message() {
        let input: HookInput = serde_json::from_str(
            r#"{"session_id":"fixture-thread","cwd":"/tmp/fixture","last_assistant_message":"Example response."}"#,
        )
        .expect("Codex Stop payload should deserialize");

        assert_eq!(
            input.last_assistant_message,
            Some("Example response.".to_string())
        );
    }

    // The CLI flag, the YAML config, and the value handed to `codex` must all
    // spell each effort the same way.
    #[rstest]
    #[case::low(ReasoningEffort::Low, "low")]
    #[case::medium(ReasoningEffort::Medium, "medium")]
    #[case::high(ReasoningEffort::High, "high")]
    #[case::xhigh(ReasoningEffort::XHigh, "xhigh")]
    #[case::max(ReasoningEffort::Max, "max")]
    #[case::persistent(ReasoningEffort::Persistent, "persistent")]
    fn reasoning_effort_spelling_is_consistent(
        #[case] effort: ReasoningEffort,
        #[case] expected: &str,
    ) {
        assert_eq!(
            (
                effort.as_str(),
                serde_yaml::to_string(&effort).unwrap(),
                effort.to_possible_value().unwrap().get_name().to_string(),
            ),
            (expected, format!("{expected}\n"), expected.to_string(),),
        );
    }

    #[rstest]
    #[case::prefers_current_key(Some("current"), Some("legacy"), Some("current"))]
    #[case::falls_back_to_legacy_key(None, Some("legacy"), Some("legacy"))]
    #[case::none_when_neither_set(None, None, None)]
    fn resolve_session_option_cases(
        #[case] current: Option<&'static str>,
        #[case] legacy: Option<&'static str>,
        #[case] expected: Option<&'static str>,
    ) {
        let resolved = resolve_session_option(|option| match option {
            TMUX_SESSION_OPTION => current.map(str::to_string),
            TMUX_SESSION_OPTION_LEGACY => legacy.map(str::to_string),
            _ => None,
        });
        assert_eq!(resolved, expected.map(str::to_string));
    }

    fn tool_input(
        command: Option<&str>,
        file_path: Option<&str>,
        pattern: Option<&str>,
    ) -> ToolInput {
        let mut raw = serde_json::Map::new();
        if let Some(command) = command {
            raw.insert("command".to_string(), serde_json::json!(command));
        }
        if let Some(file_path) = file_path {
            raw.insert("file_path".to_string(), serde_json::json!(file_path));
        }
        if let Some(pattern) = pattern {
            raw.insert("pattern".to_string(), serde_json::json!(pattern));
        }
        ToolInput {
            command: command.map(str::to_string),
            skill: None,
            file_path: file_path.map(str::to_string),
            pattern: pattern.map(str::to_string),
            raw: serde_json::Value::Object(raw),
        }
    }

    // Codex forwards a tool's raw arguments as `tool_input`, so the hook must
    // survive shapes Claude Code never sends.
    #[rstest]
    #[case::bash(r#"{"command":"ls"}"#, tool_input(Some("ls"), None, None))]
    #[case::background_bash(
        r#"{"command":"sample-command","run_in_background":true}"#,
        ToolInput {
            command: Some("sample-command".to_string()),
            skill: None,
            file_path: None,
            pattern: None,
            raw: serde_json::json!({
                "command": "sample-command",
                "run_in_background": true,
            }),
        }
    )]
    #[case::read(r#"{"file_path":"/a"}"#, tool_input(None, Some("/a"), None))]
    #[case::grep(r#"{"pattern":"x"}"#, tool_input(None, None, Some("x")))]
    #[case::bare_string(
        r#""raw arguments""#,
        ToolInput {
            command: None,
            skill: None,
            file_path: None,
            pattern: None,
            raw: serde_json::json!("raw arguments"),
        }
    )]
    #[case::array(
        r#"["a","b"]"#,
        ToolInput {
            command: None,
            skill: None,
            file_path: None,
            pattern: None,
            raw: serde_json::json!(["a", "b"]),
        }
    )]
    #[case::empty_object("{}", tool_input(None, None, None))]
    #[case::non_string_values(
        r#"{"command":["a","b"],"file_path":1,"pattern":null}"#,
        ToolInput {
            command: None,
            skill: None,
            file_path: None,
            pattern: None,
            raw: serde_json::json!({
                "command": ["a", "b"],
                "file_path": 1,
                "pattern": null,
            }),
        }
    )]
    fn tool_input_deserializes_any_shape(#[case] json: &str, #[case] expected: ToolInput) {
        assert_eq!(serde_json::from_str::<ToolInput>(json).unwrap(), expected);
    }
}
