use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use super::{AgentStatus, Engine, SessionStatus, TmuxInfo};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum ChildLaunchPermission {
    #[default]
    Allow,
    Deny,
}

impl ChildLaunchPermission {
    pub(crate) fn as_env_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
        }
    }

    pub(crate) fn from_env(value: Option<&str>) -> Self {
        match value {
            Some("allow") => Self::Allow,
            Some("deny") | Some(_) => Self::Deny,
            None => Self::Allow,
        }
    }

    fn is_default(&self) -> bool {
        matches!(self, Self::Allow)
    }
}

impl<'de> serde::Deserialize<'de> for ChildLaunchPermission {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "kebab-case")]
        enum Permission {
            Allow,
            Deny,
        }

        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Value {
            Legacy(bool),
            Permission(Permission),
        }

        match Value::deserialize(deserializer)? {
            Value::Legacy(true) | Value::Permission(Permission::Deny) => Ok(Self::Deny),
            Value::Legacy(false) | Value::Permission(Permission::Allow) => Ok(Self::Allow),
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub session_id: String,
    /// ID of the watch-web request that launched this session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_id: Option<String>,
    /// When set, the session is hidden from active listings until restored or collected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<DateTime<Utc>>,
    /// GitHub lookup data retained after a worktree is removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_context: Option<SessionPrContext>,
    /// Pull request URLs submitted by this session through `a ai pr-draft submit`, or from one
    /// of its drafts in watch-web.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub created_pr_urls: Vec<String>,
    /// Crit review URLs opened by this session, ordered by most recently requested.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crit_urls: Vec<String>,
    /// Crit review URLs whose client is no longer waiting for the user's review.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub crit_not_waiting_urls: BTreeSet<String>,
    /// Named local web interfaces registered with this session.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub web_uis: Vec<WebUiRegistration>,
    /// IDs of Human-in-the-Loop reviews currently waiting for the user.
    /// New review IDs carry their document path; legacy PR-draft review IDs
    /// may be pathless. watch-web reads documents only from path-bearing IDs.
    /// A process killed before cleanup can leave a dead marker, which status
    /// ignores and `a agent sweep` removes. Claude Code status considers a
    /// marker only while a background task is pending; Codex uses it to
    /// identify a review wait that its hooks do not report as a task.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pending_human_review_ids: BTreeSet<String>,
    pub cwd: PathBuf,
    pub transcript_path: Option<PathBuf>,
    /// TTY device path (legacy field, not used for session lifecycle detection).
    #[serde(default)]
    pub tty: Option<String>,
    pub tmux_info: Option<TmuxInfo>,
    pub status: SessionStatus,
    /// While `status` is `WaitingInput`, the status to return to once the last permission
    /// request is resolved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_after_permission: Option<SessionStatus>,
    /// The reason this agent stopped for its next step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_status: Option<AgentStatus>,
    /// Preserve `agent_status` across status-only events until activity resumes.
    #[serde(default, skip_serializing_if = "is_false")]
    pub agent_status_clear_pending: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// When a human last submitted a prompt to this session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_prompted_at: Option<DateTime<Utc>>,
    pub last_message: Option<String>,
    /// Display text for the currently executing tool.
    #[serde(default)]
    pub current_tool: Option<String>,
    /// Structured name of the currently executing tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_tool_name: Option<String>,
    /// Short title for session identification (set via env var or auto-generated)
    #[serde(default)]
    pub label: Option<String>,
    /// Workflow skill name that identifies this session's work type.
    #[serde(default)]
    pub work_type: Option<String>,
    /// Delivery state for the current Claude persistent work type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persistent_skill: Option<PersistentSkillState>,
    /// When true, this session explicitly enabled vibe mode.
    #[serde(default, skip_serializing_if = "is_false")]
    pub vibe_enabled: bool,
    /// Whether this session inherits vibe mode from an enabled ancestor.
    /// Set by `a agent new`, `a agent peer adopt`, or `a agent vibe grant` when the caller
    /// has vibe enabled.
    #[serde(default, skip_serializing_if = "is_false")]
    pub launched_with_vibe: bool,
    /// When true, hook-detected skills cannot replace the `a agent new --kind` value.
    #[serde(default, skip_serializing_if = "is_false")]
    pub work_type_pinned: bool,
    /// Whether this session may launch child sessions.
    #[serde(
        default,
        alias = "is_delegated",
        skip_serializing_if = "ChildLaunchPermission::is_default"
    )]
    pub child_launch: ChildLaunchPermission,
    /// Ancestor session IDs from root to immediate parent.
    /// Used to build tree view: if intermediate sessions are deleted,
    /// child sessions can still find their nearest living ancestor.
    #[serde(default)]
    pub ancestor_session_ids: Vec<String>,
    /// IDs of in-flight background tasks launched in this session. Claude
    /// Code reports Bash tasks through its `background_tasks` Stop input
    /// (filtered to `type == "shell"`; see `HookInput::pending_bg_task_ids`).
    /// `a agent bg run` contributes `BG_RUN_PENDING_TASK_MARKER` at runtime
    /// after checking its separate task registry; that marker is removed
    /// before the session is persisted. A non-empty set means the user is
    /// still mid-task even if the agent's main loop went idle. `sweep` also
    /// clears stale Claude task IDs after confirming their process exited.
    /// Consumed by `auto_compact`, `sweep`, notifications, and display status.
    #[serde(default)]
    pub pending_bg_task_ids: BTreeSet<String>,
    /// IDs of in-flight Task-tool subagents launched in this session (`Task`
    /// with `run_in_background: true`), as reported by Claude Code's own task
    /// registry (`background_tasks` on `Stop` input, filtered to
    /// `type == "subagent"`; see `HookInput::pending_agent_task_ids`). Same
    /// rationale and refresh model as `pending_bg_task_ids` above, including
    /// `sweep`'s early clear once no `claude` process resolves. Consumed by
    /// `sweep` exactly like `pending_bg_task_ids`.
    ///
    /// `alias` accepts the field's pre-rename name so a stored session record
    /// written by an older `armyknife` build still deserializes instead of
    /// silently reverting to an empty set until the next `Stop`.
    #[serde(default, alias = "pending_agent_task_outputs")]
    pub pending_agent_task_ids: BTreeSet<String>,
    /// Keys of hook events currently blocked on a permission prompt
    /// (`PermissionRequest`), one per concurrently running agent. A key is
    /// either a subagent's `agent_id` or `MAIN_THREAD_AGENT_KEY` for the
    /// main thread. Non-empty forces `status` to `WaitingInput` regardless
    /// of what any other agent's event reports, so one subagent stuck on a
    /// permission prompt keeps the whole session (and its notification)
    /// waiting even while other agents keep firing events in parallel.
    /// See the insert/remove/reconcile logic in `hook.rs`.
    #[serde(default)]
    pub pending_permission_agent_ids: BTreeSet<String>,
    /// Opaque ID for the latest permission request from each agent. The
    /// delayed notification worker uses this to distinguish a newer request
    /// for the same agent from the request that spawned it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pending_permission_request_ids: BTreeMap<String, String>,
    /// When the user last read this session; `None` means unread. Reset to
    /// `None` when a main turn completes, or the session is resumed or
    /// rewound. An interrupted turn sets it if unset. Only meaningful while
    /// `status == Stopped`; other statuses ignore it.
    #[serde(default)]
    pub read_at: Option<DateTime<Utc>>,
    /// Set when sweep records a shutdown request for a live `Stopped` or
    /// `Paused` session.
    ///
    /// For `Stopped`, a `SessionEnd` hook means the process exited in response
    /// to sweep's request rather than because the user ended it. Any other hook
    /// event clears the flag because the process is still responding.
    /// `sweep::pause::confirm_paused` also clears it.
    #[serde(default)]
    pub sweep_signaled: bool,
    /// Set when armyknife blocks a Stop for a missing status, so the next
    /// Stop can keep that blocked turn's final message.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stop_blocked_by_armyknife: bool,
    /// `prompt_id` of the latest main-thread hook. An `Interrupt` carrying
    /// another one belongs to an earlier turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_id: Option<String>,
    /// Which coding agent CLI this session belongs to. See `Engine`.
    #[serde(default)]
    pub engine: Engine,
    /// Runtime model currently used by the main thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Runtime effort currently used by the main thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistentSkillState {
    pub skill_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_in_context: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_skill_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub injected_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<PersistentSkillDelivery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistentSkillDelivery {
    pub version: String,
    #[serde(default)]
    pub budget: usize,
    pub next_part: usize,
    pub parts: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebUiRegistration {
    pub name: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposed_url: Option<String>,
}

impl Session {
    pub(crate) fn is_delegate(&self) -> bool {
        self.child_launch == ChildLaunchPermission::Deny && !self.ancestor_session_ids.is_empty()
    }

    pub(crate) fn is_waiting_for_crit_review(&self) -> bool {
        self.crit_urls
            .iter()
            .any(|url| !self.crit_not_waiting_urls.contains(url))
    }

    pub(crate) fn is_current_tool_named(&self, name: &str) -> bool {
        // Legacy records store display values, and these built-in names have no display detail.
        self.current_tool_name.as_deref() == Some(name)
            || (self.current_tool_name.is_none()
                && self.current_tool.as_deref() == Some(name)
                && matches!(name, "AskUserQuestion" | "ExitPlanMode"))
    }

    pub(crate) fn restore_from_archive(&mut self) -> bool {
        self.archived_at.take().is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionPrContext {
    pub owner: String,
    pub repo: String,
    pub branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checklist_item_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[rstest::rstest]
    #[case::denied_with_a_parent("deny", &["fixture-parent"], true)]
    #[case::denied_without_a_parent("deny", &[], false)]
    #[case::allowed_with_a_parent("allow", &["fixture-parent"], false)]
    fn a_delegate_has_a_parent_and_may_not_launch_children(
        #[case] child_launch: &str,
        #[case] ancestors: &[&str],
        #[case] expected: bool,
    ) {
        let session: Session = serde_json::from_value(serde_json::json!({
            "session_id": "fixture-session",
            "cwd": "/tmp/fixture",
            "transcript_path": null,
            "tmux_info": null,
            "status": "stopped",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
            "child_launch": child_launch,
            "ancestor_session_ids": ancestors,
        }))
        .expect("fixture session should deserialize");

        assert_eq!(session.is_delegate(), expected);
    }

    #[test]
    fn optional_fields_default_when_missing_from_json() {
        // Existing on-disk sessions predate these fields and must still load.
        let json = serde_json::json!({
            "session_id": "legacy",
            "pr_context": {
                "owner": "legacy-owner",
                "repo": "legacy-repo",
                "branch": "legacy-branch"
            },
            "cwd": "/tmp/legacy",
            "transcript_path": null,
            "tmux_info": null,
            "status": "stopped",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        });
        let session: Session =
            serde_json::from_value(json).expect("legacy session should deserialize");
        assert_eq!(
            (
                (
                    session.archived_at,
                    session.read_at,
                    session.last_prompted_at,
                    session.work_type,
                    session.vibe_enabled,
                    session.launched_with_vibe,
                    session.child_launch,
                    session.work_type_pinned,
                    session.pending_human_review_ids,
                ),
                (
                    session.agent_status,
                    session.stop_blocked_by_armyknife,
                    session.agent_status_clear_pending,
                    session.pr_context,
                    session.created_pr_urls,
                    session.model,
                    session.effort,
                    session.web_uis,
                ),
            ),
            (
                (
                    None,
                    None,
                    None,
                    None,
                    false,
                    false,
                    ChildLaunchPermission::Allow,
                    false,
                    BTreeSet::new(),
                ),
                (
                    None,
                    false,
                    false,
                    Some(SessionPrContext {
                        owner: "legacy-owner".to_string(),
                        repo: "legacy-repo".to_string(),
                        branch: "legacy-branch".to_string(),
                        worktree_path: None,
                        checklist_item_id: None,
                    }),
                    Vec::new(),
                    None,
                    None,
                    Vec::new(),
                ),
            )
        );
    }

    #[test]
    fn deserializes_named_web_ui_registrations() {
        let session: Session = serde_json::from_value(serde_json::json!({
            "session_id": "fixture-session",
            "cwd": "/tmp/fixture-worktree",
            "transcript_path": null,
            "tmux_info": null,
            "status": "stopped",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
            "web_uis": [{
                "name": "Design editor",
                "url": "http://127.0.0.1:4721/design/sample/"
            }]
        }))
        .expect("fixture session should deserialize");

        assert_eq!(
            session.web_uis,
            vec![WebUiRegistration {
                name: "Design editor".to_owned(),
                url: "http://127.0.0.1:4721/design/sample/".to_owned(),
                exposed_url: None,
            }],
        );
    }

    #[test]
    fn pending_agent_task_ids_accepts_pre_rename_field_name() {
        // A session written by an older armyknife build (before
        // `pending_agent_task_outputs` was renamed to `pending_agent_task_ids`)
        // must still deserialize non-empty, not silently drop the pending
        // task and revert to an empty set until the next `Stop`.
        let json = serde_json::json!({
            "session_id": "legacy",
            "cwd": "/tmp/legacy",
            "transcript_path": null,
            "tmux_info": null,
            "status": "stopped",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
            "pending_agent_task_outputs": ["/tmp/claude-1/proj/legacy/tasks/agent-1.output"],
        });
        let session: Session =
            serde_json::from_value(json).expect("legacy session should deserialize");
        assert_eq!(
            session.pending_agent_task_ids,
            BTreeSet::from(["/tmp/claude-1/proj/legacy/tasks/agent-1.output".to_string()])
        );
    }

    #[rstest::rstest]
    #[case::legacy_true(
        "is_delegated",
        serde_json::Value::Bool(true),
        ChildLaunchPermission::Deny
    )]
    #[case::legacy_false(
        "is_delegated",
        serde_json::Value::Bool(false),
        ChildLaunchPermission::Allow
    )]
    #[case::current_deny("child_launch", serde_json::Value::String("deny".to_string()), ChildLaunchPermission::Deny)]
    #[case::current_allow("child_launch", serde_json::Value::String("allow".to_string()), ChildLaunchPermission::Allow)]
    fn child_launch_permission_migrates_legacy_and_current_values(
        #[case] field: &str,
        #[case] field_value: serde_json::Value,
        #[case] expected: ChildLaunchPermission,
    ) {
        let mut value = serde_json::json!({
            "session_id": "legacy",
            "cwd": "/tmp/example",
            "transcript_path": null,
            "tmux_info": null,
            "status": "stopped",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        });
        value[field] = field_value;
        let session: Session =
            serde_json::from_value(value).expect("session permission should deserialize");
        let serialized =
            serde_json::to_value(&session).expect("session permission should serialize");
        let actual = serde_json::json!({
            "permission": session.child_launch.as_env_str(),
            "serialized_child_launch": serialized.get("child_launch"),
            "legacy_field_present": serialized.get("is_delegated").is_some(),
        });
        let expected_permission = match expected {
            ChildLaunchPermission::Allow => "allow",
            ChildLaunchPermission::Deny => "deny",
        };
        let expected_serialized_child_launch = match expected {
            ChildLaunchPermission::Allow => serde_json::Value::Null,
            ChildLaunchPermission::Deny => serde_json::json!("deny"),
        };
        assert_eq!(
            actual,
            serde_json::json!({
                "permission": expected_permission,
                "serialized_child_launch": expected_serialized_child_launch,
                "legacy_field_present": false,
            })
        );
    }

    #[rstest::rstest]
    #[case::unspecified_defaults_to_allow(None, ChildLaunchPermission::Allow)]
    #[case::explicit_allow(Some("allow"), ChildLaunchPermission::Allow)]
    #[case::explicit_deny(Some("deny"), ChildLaunchPermission::Deny)]
    #[case::invalid_value_fails_closed(Some("unknown"), ChildLaunchPermission::Deny)]
    fn child_launch_permission_reads_environment(
        #[case] value: Option<&str>,
        #[case] expected: ChildLaunchPermission,
    ) {
        assert_eq!(ChildLaunchPermission::from_env(value), expected);
    }
}
