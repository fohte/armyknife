use std::path::Path;

use anyhow::{Context, Result};

use crate::commands::agent::types::{Engine, ReasoningEffort};
use crate::infra::tmux;
use crate::infra::tmux::layout::AgentLaunchRoute;
use crate::infra::tmux::layout::CodexSessionRecord;
use crate::infra::tmux::layout::InitialPromptMarker;
use crate::shared::config::{Config, LayoutNode};

use super::session_metadata::{
    discard_codex_session, record_codex_daemon_metadata, record_codex_vibe_session,
};

/// Inputs for setting up a tmux window, grouped to keep `setup_tmux_window`'s
/// argument count in check.
pub(super) struct TmuxWindowSpec<'a> {
    pub repo_root: &'a str,
    pub cwd: &'a str,
    pub window_name: &'a str,
    pub layout: &'a LayoutNode,
    pub model: Option<&'a str>,
    pub reasoning_effort: Option<ReasoningEffort>,
    pub prompt: Option<&'a str>,
    /// The agent CLI `model`, `reasoning_effort` and `prompt` are for. Layout panes running
    /// `claude` are retargeted to it; panes running any other command are left as written.
    pub engine: Engine,
    pub env_vars: &'a [(&'a str, &'a str)],
    pub background: bool,
    pub watch_web_launch: bool,
    /// Whether watch-web asked to start this session with vibe mode on.
    pub watch_web_vibe: bool,
    /// Turns `automatic-rename` back on right after window creation, undoing
    /// tmux's default of disabling it whenever a window is created with an
    /// explicit name (`-n`). Set for the no-worktree window, whose PID-based
    /// name is a meaningless placeholder; left off for the worktree window,
    /// whose name is the branch/worktree name and should stay displayed.
    pub restore_automatic_rename: bool,
}

/// Setup a tmux window with the given layout.
pub(super) fn setup_tmux_window(spec: TmuxWindowSpec, config: &Config) -> Result<AgentLaunchRoute> {
    let target_session = tmux::get_session_name(spec.repo_root, &config.agent.worktree.dir);

    tmux::ensure_session(&target_session, spec.repo_root)
        .context("Failed to ensure tmux session")?;

    let initial_prompt_marker = initial_prompt_marker(spec.prompt, spec.watch_web_launch);
    let record = vibe_session_record(spec.cwd, spec.env_vars);
    let session_record = codex_session_record(spec.watch_web_vibe, &record);
    let route = tmux::layout::build_layout_with_initial_prompt_marker(
        tmux::layout::LayoutSpec {
            common: tmux::layout::TmuxSessionSpec {
                session: &target_session,
                cwd: spec.cwd,
                model: spec.model,
                reasoning_effort: spec.reasoning_effort,
                prompt: spec.prompt,
                engine: spec.engine,
                env_vars: spec.env_vars,
                background: spec.background,
            },
            window_name: spec.window_name,
            layout: spec.layout,
            restore_automatic_rename: spec.restore_automatic_rename,
        },
        initial_prompt_marker,
        session_record,
    )
    .context("Failed to create tmux layout")?;

    record_codex_daemon_metadata(&route, spec.cwd, spec.env_vars);

    if !spec.background {
        tmux::switch_to_session(&target_session).context("Failed to switch to tmux session")?;
    }

    Ok(route)
}

/// Inputs for `setup_split_pane`, grouped to keep its argument count in check.
pub(super) struct TmuxSplitPaneSpec<'a> {
    pub target_pane: &'a str,
    pub cwd: &'a str,
    pub model: Option<&'a str>,
    pub reasoning_effort: Option<ReasoningEffort>,
    pub prompt: Option<&'a str>,
    pub env_vars: &'a [(&'a str, &'a str)],
    pub background: bool,
    pub watch_web_launch: bool,
    /// Whether watch-web asked to start this session with vibe mode on.
    pub watch_web_vibe: bool,
    /// Agent CLI to launch in the new pane.
    pub engine: Engine,
}

/// Splits `spec.target_pane` — the tmux pane the invoking process is running
/// in — into a new pane in the same window and starts `spec.engine`'s CLI there.
pub(super) fn setup_split_pane(spec: TmuxSplitPaneSpec) -> Result<AgentLaunchRoute> {
    let session = tmux::get_session_name_for_pane(spec.target_pane).with_context(|| {
        format!(
            "Failed to resolve tmux session for pane '{}'",
            spec.target_pane
        )
    })?;

    let initial_prompt_marker = initial_prompt_marker(spec.prompt, spec.watch_web_launch);
    let record = vibe_session_record(spec.cwd, spec.env_vars);
    let session_record = codex_session_record(spec.watch_web_vibe, &record);
    let result = tmux::layout::split_pane_with_initial_prompt_marker(
        tmux::layout::SplitSpec {
            common: tmux::layout::TmuxSessionSpec {
                session: &session,
                cwd: spec.cwd,
                model: spec.model,
                reasoning_effort: spec.reasoning_effort,
                prompt: spec.prompt,
                engine: spec.engine,
                env_vars: spec.env_vars,
                background: spec.background,
            },
            target_pane: spec.target_pane,
            command: spec.engine.process_name(),
        },
        initial_prompt_marker,
        session_record,
    )
    .context("Failed to split tmux pane")?;

    record_codex_daemon_metadata(&result.route, spec.cwd, spec.env_vars);

    if !spec.background {
        tmux::focus_pane(&result.pane_id).context("Failed to focus new pane")?;
    }

    Ok(result.route)
}

/// Records a Codex session before its first turn, for a launch that starts with vibe mode on.
fn vibe_session_record<'a>(
    cwd: &'a str,
    env_vars: &'a [(&'a str, &'a str)],
) -> impl Fn(&str, &str) -> Result<()> + 'a {
    move |thread_id, pane_id| {
        record_codex_vibe_session(thread_id, pane_id, Path::new(cwd), env_vars)
    }
}

fn codex_session_record(
    vibe: bool,
    record: &dyn Fn(&str, &str) -> Result<()>,
) -> Option<CodexSessionRecord<'_>> {
    vibe.then_some(CodexSessionRecord {
        record,
        discard: &discard_codex_session,
    })
}

fn prefix_watch_web_initial_message(session_id: &str, content: &str) -> Result<String> {
    let sessions_dir = crate::commands::agent::store::sessions_dir()?;
    let marker = crate::commands::agent::store::ensure_watch_web_user_marker_from(
        &sessions_dir,
        session_id,
    )?;
    Ok(crate::commands::agent::watch_web_user_marker::prefix_message(&marker, content))
}

fn initial_prompt_marker(
    prompt: Option<&str>,
    watch_web_launch: bool,
) -> Option<InitialPromptMarker<'static>> {
    prompt.map(|_| InitialPromptMarker {
        should_mark_pending: !watch_web_launch,
        mark_pending: &crate::commands::agent::store::mark_pending_initial_prompt,
        clear_pending: &crate::commands::agent::store::clear_pending_initial_prompt,
        // CLI launches keep peer attribution instead of appearing as a watch-web user prompt.
        prefix_watch_web_message: watch_web_launch.then_some(&prefix_watch_web_initial_message),
    })
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::watch_web_prompt(Some("Inspect the example."), true, (true, false))]
    #[case::other_launch_prompt(Some("Inspect the example."), false, (false, true))]
    #[case::watch_web_without_prompt(None, true, (false, false))]
    fn initial_prompt_markers_distinguish_watch_web_launches(
        #[case] prompt: Option<&str>,
        #[case] watch_web_launch: bool,
        #[case] expected: (bool, bool),
    ) {
        let marker = initial_prompt_marker(prompt, watch_web_launch);
        let actual = marker.map(|marker| {
            (
                marker.prefix_watch_web_message.is_some(),
                marker.should_mark_pending,
            )
        });

        assert_eq!(actual, prompt.map(|_| expected));
    }
}
