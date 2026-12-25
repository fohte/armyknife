//! Centralized reader for ARMYKNIFE_* environment variables.
//!
//! Environment variable names are defined as private constants here;
//! external code accesses values through the `EnvVars` struct.

const SKIP_HOOKS: &str = "ARMYKNIFE_SKIP_HOOKS";
const SLIM_TRANSCRIPT_ON_COMPACT: &str = "ARMYKNIFE_SLIM_TRANSCRIPT_ON_COMPACT";
const SESSION_ID: &str = "ARMYKNIFE_SESSION_ID";
const CLAUDE_CODE_SESSION_ID: &str = "CLAUDE_CODE_SESSION_ID";
const CODEX_SESSION_ID: &str = "CODEX_SESSION_ID";
const CODEX_THREAD_ID: &str = "CODEX_THREAD_ID";

/// The variables naming the session that started a process, most specific
/// first: an agent run inside a session inherits the outer `ARMYKNIFE_SESSION_ID`.
pub(crate) const PROCESS_OWNER_SESSION_ID_VARS: [&str; 3] =
    [CODEX_SESSION_ID, CLAUDE_CODE_SESSION_ID, SESSION_ID];
const SESSION_LABEL: &str = "ARMYKNIFE_SESSION_LABEL";
const SESSION_WORK_TYPE: &str = "ARMYKNIFE_SESSION_WORK_TYPE";
const SESSION_CHILD_LAUNCH: &str = "ARMYKNIFE_SESSION_CHILD_LAUNCH";
const SESSION_VIBE_LAUNCH: &str = "ARMYKNIFE_SESSION_VIBE_LAUNCH";
const ANCESTOR_SESSION_IDS: &str = "ARMYKNIFE_ANCESTOR_SESSION_IDS";
const CODEX_MANAGED_LAUNCH: &str = "ARMYKNIFE_CODEX_MANAGED_LAUNCH";
const CC_HOOK_LOG: &str = "ARMYKNIFE_CC_HOOK_LOG";
const CC_NOTIFY: &str = "ARMYKNIFE_CC_NOTIFY";
const WORKTREE_PATH: &str = "ARMYKNIFE_WORKTREE_PATH";
const SESSION_CWD: &str = "ARMYKNIFE_SESSION_CWD";
const BRANCH_NAME: &str = "ARMYKNIFE_BRANCH_NAME";
const REPO_ROOT: &str = "ARMYKNIFE_REPO_ROOT";
const MERGED: &str = "ARMYKNIFE_MERGED";
const PR_TITLE: &str = "ARMYKNIFE_PR_TITLE";
const PR_BODY_FILE: &str = "ARMYKNIFE_PR_BODY_FILE";
const PR_OWNER: &str = "ARMYKNIFE_PR_OWNER";
const PR_REPO: &str = "ARMYKNIFE_PR_REPO";
const PR_HEAD: &str = "ARMYKNIFE_PR_HEAD";
const PR_BASE: &str = "ARMYKNIFE_PR_BASE";
const PR_NUMBER: &str = "ARMYKNIFE_PR_NUMBER";
const PR_IS_UPDATE: &str = "ARMYKNIFE_PR_IS_UPDATE";
const PR_URL: &str = "ARMYKNIFE_PR_URL";
const PR_HEAD_SHA: &str = "ARMYKNIFE_PR_HEAD_SHA";
const SESSION_LAUNCH_ID: &str = "ARMYKNIFE_SESSION_LAUNCH_ID";
const SESSION_HAS_INITIAL_PROMPT: &str = "ARMYKNIFE_SESSION_HAS_INITIAL_PROMPT";

/// Snapshot of all ARMYKNIFE_* environment variables at load time.
#[derive(Default)]
pub struct EnvVars {
    /// When set, normal hook processing is skipped.
    /// Used by `claude -p` invocations to prevent infinite recursion.
    pub skip_hooks: bool,
    /// Whether compact SessionStart hooks may slim transcripts while other hooks are skipped.
    pub slim_transcript_on_compact: bool,

    /// Session ID set by the armyknife Claude Code hook.
    pub session_id: Option<String>,

    /// Session ID provided by Claude Code to its child processes.
    pub claude_code_session_id: Option<String>,

    /// Stable session ID shared by Codex's root and subagent threads. Codex
    /// exports it to every command it runs, unlike `CODEX_THREAD_ID`.
    pub codex_session_id: Option<String>,

    /// Thread ID of the current Codex thread, which may be a subagent thread.
    pub codex_thread_id: Option<String>,

    /// Session label set by `a agent new --label` or auto-generated.
    pub session_label: Option<String>,

    /// Initial session work type set by `a agent new --kind`.
    pub session_work_type: Option<String>,

    /// Child launch permission for the current session.
    pub session_child_launch: Option<String>,

    /// Whether this session was launched with `a agent new --vibe`.
    pub session_vibe_launch: bool,

    /// Comma-separated ancestor session IDs from root to immediate parent.
    pub ancestor_session_ids: Option<String>,
    pub session_launch_id: Option<String>,
    pub session_has_initial_prompt: Option<bool>,

    /// Hook log level: "debug", "error", or unset (default: error).
    pub cc_hook_log: Option<String>,

    /// Override notification behavior: "on" or "off".
    pub cc_notify: Option<String>,
}

fn non_empty_var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|s| !s.is_empty())
}

pub(crate) fn parse_ancestor_session_ids(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect()
}

impl EnvVars {
    /// Read all ARMYKNIFE_* environment variables from the current process.
    pub fn load() -> Self {
        Self {
            skip_hooks: std::env::var(SKIP_HOOKS).is_ok(),
            slim_transcript_on_compact: std::env::var(SLIM_TRANSCRIPT_ON_COMPACT).is_ok(),
            session_id: non_empty_var(SESSION_ID),
            claude_code_session_id: non_empty_var(CLAUDE_CODE_SESSION_ID),
            codex_session_id: non_empty_var(CODEX_SESSION_ID),
            codex_thread_id: non_empty_var(CODEX_THREAD_ID),
            session_label: non_empty_var(SESSION_LABEL),
            session_work_type: non_empty_var(SESSION_WORK_TYPE),
            session_child_launch: non_empty_var(SESSION_CHILD_LAUNCH),
            session_vibe_launch: non_empty_var(SESSION_VIBE_LAUNCH).is_some(),
            ancestor_session_ids: non_empty_var(ANCESTOR_SESSION_IDS),
            session_launch_id: non_empty_var(SESSION_LAUNCH_ID),
            session_has_initial_prompt: non_empty_var(SESSION_HAS_INITIAL_PROMPT)
                .map(|value| value == "1"),
            cc_hook_log: non_empty_var(CC_HOOK_LOG),
            cc_notify: non_empty_var(CC_NOTIFY),
        }
    }

    /// Session ID of the session this process runs in, whichever engine hosts
    /// it. Resolution order is armyknife's hook value, Claude Code's ambient
    /// ID, then Codex's ambient ID.
    pub fn own_session_id(&self) -> Option<String> {
        self.own_session_id_with_source().map(|(id, _)| id)
    }

    pub(crate) fn own_session_id_with_source(&self) -> Option<(String, OwnSessionIdSource)> {
        self.session_id
            .clone()
            .map(|id| (id, OwnSessionIdSource::Armyknife))
            .or_else(|| {
                self.claude_code_session_id
                    .clone()
                    .map(|id| (id, OwnSessionIdSource::ClaudeCode))
            })
            .or_else(|| {
                self.codex_session_id
                    .clone()
                    .map(|id| (id, OwnSessionIdSource::Codex))
            })
    }

    /// Returns the env var name for SESSION_ID (used in CLAUDE_ENV_FILE export).
    pub fn session_id_name() -> &'static str {
        SESSION_ID
    }

    /// Returns the env var name for SESSION_LABEL (used as key in env var pairs).
    pub fn session_label_name() -> &'static str {
        SESSION_LABEL
    }

    /// Returns the env var name for SESSION_WORK_TYPE (used as a key in env var pairs).
    pub fn session_work_type_name() -> &'static str {
        SESSION_WORK_TYPE
    }

    /// Returns the env var name for the child launch permission.
    pub fn session_child_launch_name() -> &'static str {
        SESSION_CHILD_LAUNCH
    }

    /// Returns the env var name that marks a `--vibe` launch.
    pub fn session_vibe_launch_name() -> &'static str {
        SESSION_VIBE_LAUNCH
    }

    /// Returns the env var name for ANCESTOR_SESSION_IDS (used as key in env var pairs).
    pub fn ancestor_session_ids_name() -> &'static str {
        ANCESTOR_SESSION_IDS
    }

    pub fn session_launch_id_name() -> &'static str {
        SESSION_LAUNCH_ID
    }

    pub fn session_has_initial_prompt_name() -> &'static str {
        SESSION_HAS_INITIAL_PROMPT
    }

    /// Returns the env var name that marks a Codex process launched by the
    /// shared app-server route.
    pub fn codex_managed_launch_name() -> &'static str {
        CODEX_MANAGED_LAUNCH
    }

    /// Returns the env var name for WORKTREE_PATH (used as key in env var pairs).
    pub fn worktree_path_name() -> &'static str {
        WORKTREE_PATH
    }

    /// Returns the env var name for the working directory of a new session.
    pub fn session_cwd_name() -> &'static str {
        SESSION_CWD
    }

    /// Returns the env var name for BRANCH_NAME (used as key in env var pairs).
    pub fn branch_name_name() -> &'static str {
        BRANCH_NAME
    }

    /// Returns the env var name for REPO_ROOT (used as key in env var pairs).
    pub fn repo_root_name() -> &'static str {
        REPO_ROOT
    }

    /// Returns the env var name for whether a deleted worktree was merged.
    pub fn merged_name() -> &'static str {
        MERGED
    }

    /// Returns the env var name for PR_TITLE (passed to `pre-pr-submit` hook).
    pub fn pr_title_name() -> &'static str {
        PR_TITLE
    }

    /// Returns the env var name for PR_BODY_FILE.
    /// Path to a temporary file containing the PR body so the hook can grep it
    /// without worrying about environment variable size limits.
    pub fn pr_body_file_name() -> &'static str {
        PR_BODY_FILE
    }

    /// Returns the env var name for PR_OWNER (target repository owner).
    pub fn pr_owner_name() -> &'static str {
        PR_OWNER
    }

    /// Returns the env var name for PR_REPO (target repository name).
    pub fn pr_repo_name() -> &'static str {
        PR_REPO
    }

    /// Returns the env var name for PR_HEAD (head branch the PR is created from).
    pub fn pr_head_name() -> &'static str {
        PR_HEAD
    }

    /// Returns the env var name for PR_BASE (base branch; empty when defaulted).
    pub fn pr_base_name() -> &'static str {
        PR_BASE
    }

    /// Returns the env var name for PR_NUMBER (set only when updating an existing PR).
    pub fn pr_number_name() -> &'static str {
        PR_NUMBER
    }

    /// Returns the env var name for PR_IS_UPDATE ("1" when updating, "0" when creating).
    pub fn pr_is_update_name() -> &'static str {
        PR_IS_UPDATE
    }

    /// Returns the env var name for the URL of a pull request.
    pub fn pr_url_name() -> &'static str {
        PR_URL
    }

    /// Returns the env var name for the pull request head commit SHA.
    pub fn pr_head_sha_name() -> &'static str {
        PR_HEAD_SHA
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OwnSessionIdSource {
    Armyknife,
    ClaudeCode,
    Codex,
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::armyknife_only(Some("armyknife-id"), None, None, Some("armyknife-id"))]
    #[case::claude_code_only(None, Some("claude-id"), None, Some("claude-id"))]
    #[case::codex_only(None, None, Some("codex-id"), Some("codex-id"))]
    #[case::armyknife_wins(
        Some("armyknife-id"),
        Some("claude-id"),
        Some("codex-id"),
        Some("armyknife-id")
    )]
    #[case::claude_code_wins_over_codex(
        None,
        Some("claude-id"),
        Some("codex-id"),
        Some("claude-id")
    )]
    #[case::empty_armyknife_falls_back(
        Some(""),
        Some("claude-id"),
        Some("codex-id"),
        Some("claude-id")
    )]
    #[case::empty_claude_code_falls_back(None, Some(""), Some("codex-id"), Some("codex-id"))]
    #[case::none(None, None, None, None)]
    fn own_session_id_cases(
        #[case] armyknife: Option<&str>,
        #[case] claude_code: Option<&str>,
        #[case] codex: Option<&str>,
        #[case] expected: Option<&str>,
    ) {
        let result = temp_env::with_vars(
            [
                ("ARMYKNIFE_SESSION_ID", armyknife),
                ("CLAUDE_CODE_SESSION_ID", claude_code),
                ("CODEX_SESSION_ID", codex),
            ],
            || EnvVars::load().own_session_id(),
        );
        assert_eq!(result.as_deref(), expected);
    }

    #[rstest]
    #[case::without_initial_prompt(Some("0"), Some(false))]
    #[case::with_initial_prompt(Some("1"), Some(true))]
    #[case::unset(None, None)]
    fn loads_initial_prompt_marker(#[case] value: Option<&str>, #[case] expected: Option<bool>) {
        let result = temp_env::with_vars([(SESSION_HAS_INITIAL_PROMPT, value)], || {
            EnvVars::load().session_has_initial_prompt
        });
        assert_eq!(result, expected);
    }

    #[rstest]
    #[case::unset(None, false)]
    #[case::set(Some("1"), true)]
    fn loads_compact_transcript_slim_marker(#[case] value: Option<&str>, #[case] expected: bool) {
        let result = temp_env::with_vars([(SLIM_TRANSCRIPT_ON_COMPACT, value)], || {
            EnvVars::load().slim_transcript_on_compact
        });
        assert_eq!(result, expected);
    }
}
