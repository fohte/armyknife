//! Rewrites an agent pane command so it starts with the session prompt (and
//! model) supplied to `a agent new`.

use std::path::Path;

use crate::commands::agent::types::{Engine, ReasoningEffort};
use crate::shared::env_var::EnvVars;

/// Whether a pane command starts `engine`'s CLI. Both `claude` and `codex`
/// take the session prompt as a trailing positional argument and
/// `--model <model>`, so `apply_prompt_if_agent` builds them the same way.
pub(super) fn is_engine_command(command: &str, engine: Engine) -> bool {
    command.starts_with(engine.process_name())
}

/// Layouts are written for Claude Code, so a pane running plain `claude` (with
/// or without arguments) stands for "the agent pane". Retargets it to `engine`'s
/// CLI when a session for another engine is requested. Its arguments are
/// dropped: they are Claude Code flags the other CLI would reject. Any other
/// command is returned untouched.
pub(super) fn retarget_agent_command(command: &str, engine: Engine) -> String {
    let layout_engine = Engine::Claude;
    if engine != layout_engine && strip_program(command, layout_engine.process_name()).is_some() {
        engine.process_name().to_string()
    } else {
        command.to_string()
    }
}

/// Returns the arguments after `program` when `command` is exactly `program`
/// or `program` followed by a space; `None` for a differently-named command
/// that merely starts with it (e.g. a "claude-code" wrapper script).
fn strip_program<'a>(command: &'a str, program: &str) -> Option<&'a str> {
    command
        .strip_prefix(program)
        .filter(|rest| rest.is_empty() || rest.starts_with(' '))
}

/// Removes the marker after the Codex command so a later manual launch in the
/// same interactive pane still uses the wrapper's normal binding behavior.
pub(super) fn clear_managed_codex_launch_env(
    command: &str,
    engine: Engine,
    managed_launch: bool,
) -> String {
    if !managed_launch || engine != Engine::Codex || !is_engine_command(command, engine) {
        return command.to_string();
    }

    format!("{command}; unset {}", EnvVars::codex_managed_launch_name())
}

/// Removes launch metadata from the pane shell and scopes it to one agent process.
pub(super) fn scope_session_launch_env(
    command: &str,
    engine: Engine,
    env_vars: &[(&str, &str)],
) -> String {
    let work_type = env_vars
        .iter()
        .find(|(key, _)| *key == EnvVars::session_work_type_name())
        .map(|(_, value)| *value);
    let vibe_launch = env_vars
        .iter()
        .find(|(key, _)| *key == EnvVars::session_vibe_launch_name())
        .map(|(_, value)| *value);
    let launch_id = env_vars
        .iter()
        .find(|(key, _)| *key == EnvVars::session_launch_id_name())
        .map(|(_, value)| *value);
    let has_initial_prompt = env_vars
        .iter()
        .find(|(key, _)| *key == EnvVars::session_has_initial_prompt_name())
        .map(|(_, value)| *value);
    if work_type.is_none()
        && vibe_launch.is_none()
        && launch_id.is_none()
        && has_initial_prompt.is_none()
    {
        return command.to_string();
    }

    // Managed Codex records the kind against its thread ID after launch.
    let managed_codex_launch = engine == Engine::Codex
        && env_vars
            .iter()
            .any(|(key, value)| *key == EnvVars::codex_managed_launch_name() && *value == "1");
    let is_agent_command = is_engine_command(command, engine);
    let mut assignments = Vec::new();
    if is_agent_command
        && !managed_codex_launch
        && let Some(work_type) = work_type
    {
        assignments.push(shell_assignment(
            EnvVars::session_work_type_name(),
            work_type,
        ));
    }
    if is_agent_command && let Some(vibe_launch) = vibe_launch {
        assignments.push(shell_assignment(
            EnvVars::session_vibe_launch_name(),
            vibe_launch,
        ));
    }
    if is_agent_command && let Some(launch_id) = launch_id {
        assignments.push(shell_assignment(
            EnvVars::session_launch_id_name(),
            launch_id,
        ));
    }
    if is_agent_command && let Some(has_initial_prompt) = has_initial_prompt {
        assignments.push(shell_assignment(
            EnvVars::session_has_initial_prompt_name(),
            has_initial_prompt,
        ));
    }
    let scoped_command = if assignments.is_empty() {
        command.to_string()
    } else {
        format!("{} {command}", assignments.join(" "))
    };

    // tmux unsets its session environment after pane creation, but the pane's
    // shell already inherited it. Clear it before running the first command so
    // later agents launched from that shell cannot mistake it for launch metadata.
    let unset_commands = [
        work_type.map(|_| EnvVars::session_work_type_name()),
        vibe_launch.map(|_| EnvVars::session_vibe_launch_name()),
        launch_id.map(|_| EnvVars::session_launch_id_name()),
        has_initial_prompt.map(|_| EnvVars::session_has_initial_prompt_name()),
    ]
    .into_iter()
    .flatten()
    .map(|key| format!("unset {key}"))
    .collect::<Vec<_>>()
    .join("; ");
    format!("{unset_commands}; {scoped_command}")
}

fn shell_assignment(key: &str, value: &str) -> String {
    let escaped = shlex::try_quote(value)
        .map(|quoted| quoted.into_owned())
        .unwrap_or_else(|_| format!("'{}'", value.replace('\'', "'\\''")));
    format!("{key}={escaped}")
}

/// If the command starts `engine`'s CLI, insert `--model <model>` and the
/// engine's effort flag (`--effort` for claude, `-c model_reasoning_effort=` for
/// codex) right after the program name
/// and append the prompt file path. Any other command is returned untouched,
/// including another engine's CLI: `model` and `reasoning_effort` are only
/// meaningful to the engine the session was started for.
///
/// Uses `$(cat <path>)` to read the prompt at shell execution time.
/// If `cleanup` is true, also deletes the temp file after the agent exits
/// successfully. A failed launch leaves the prompt recoverable.
/// Only the last `engine` pane should set `cleanup = true` to avoid
/// deleting the file before other panes have read it.
pub(super) fn apply_prompt_if_agent(
    command: &str,
    engine: Engine,
    model: Option<&str>,
    reasoning_effort: Option<ReasoningEffort>,
    prompt_file: Option<&Path>,
    cleanup: bool,
) -> String {
    if !is_engine_command(command, engine) {
        return command.to_string();
    }
    let program = engine.process_name();

    let mut flags = String::new();
    if let Some(model) = model {
        let escaped_model = shlex::try_quote(model)
            .map(|c| c.into_owned())
            .unwrap_or_else(|_| model.to_string());
        flags.push_str(&format!(" --model {escaped_model}"));
    }
    if let Some(effort) = reasoning_effort {
        let effort = effort.as_str();
        match engine {
            // `-c` overrides config.toml for this launch only, unlike editing
            // `~/.codex/config.toml`, which a hand-run `codex` would also pick up.
            Engine::Codex => flags.push_str(&format!(" -c model_reasoning_effort={effort}")),
            Engine::Claude => flags.push_str(&format!(" --effort {effort}")),
        }
    }

    // Restrict to the exact program name (optionally followed by a
    // space-separated rest) so a differently-named pane command that merely
    // starts with it (e.g. a "claude-code" wrapper script) isn't mangled by
    // splicing flags into the middle of its name.
    let command = match strip_program(command, program) {
        Some(rest) => format!("{program}{flags}{rest}"),
        None => command.to_string(),
    };

    match prompt_file {
        Some(path) => {
            let path_str = path.display().to_string();
            let escaped_path = shlex::try_quote(&path_str)
                .map(|c| c.into_owned())
                .unwrap_or(path_str);
            if cleanup {
                format!("{command} \"$(cat {escaped_path})\" && rm {escaped_path}")
            } else {
                format!("{command} \"$(cat {escaped_path})\"")
            }
        }
        None => command,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use std::path::PathBuf;

    #[rstest]
    #[case::managed_codex(Engine::Codex, "codex", true, "codex; unset ")]
    #[case::unmanaged_codex(Engine::Codex, "codex", false, "codex")]
    #[case::managed_claude(Engine::Claude, "claude", true, "claude")]
    #[case::managed_non_agent(Engine::Codex, "nvim", true, "nvim")]
    fn clear_managed_codex_launch_env_cases(
        #[case] engine: Engine,
        #[case] command: &str,
        #[case] managed_launch: bool,
        #[case] expected_prefix: &str,
    ) {
        let actual = clear_managed_codex_launch_env(command, engine, managed_launch);
        let expected = if expected_prefix.ends_with("unset ") {
            format!("{expected_prefix}{}", EnvVars::codex_managed_launch_name())
        } else {
            expected_prefix.to_string()
        };

        assert_eq!(actual, expected);
    }

    #[rstest]
    #[case::claude_launch(
        "claude --model example",
        Engine::Claude,
        "unset ARMYKNIFE_SESSION_WORK_TYPE; ARMYKNIFE_SESSION_WORK_TYPE=sample-skill claude --model example"
    )]
    #[case::codex_launch(
        "codex",
        Engine::Codex,
        "unset ARMYKNIFE_SESSION_WORK_TYPE; ARMYKNIFE_SESSION_WORK_TYPE=sample-skill codex"
    )]
    #[case::editor_pane("nvim", Engine::Claude, "unset ARMYKNIFE_SESSION_WORK_TYPE; nvim")]
    fn scopes_session_work_type_to_agent_process(
        #[case] command: &str,
        #[case] engine: Engine,
        #[case] expected: &str,
    ) {
        let env_vars = [(EnvVars::session_work_type_name(), "sample-skill")];

        assert_eq!(
            scope_session_launch_env(command, engine, &env_vars),
            expected
        );
    }

    #[test]
    fn scope_session_launch_env_leaves_commands_without_metadata_unchanged() {
        assert_eq!(
            scope_session_launch_env("claude", Engine::Claude, &[]),
            "claude"
        );
    }

    #[test]
    fn scope_session_launch_env_omits_managed_codex_work_type() {
        let env_vars = [
            (EnvVars::session_work_type_name(), "sample-skill"),
            (EnvVars::codex_managed_launch_name(), "1"),
        ];

        assert_eq!(
            scope_session_launch_env("codex", Engine::Codex, &env_vars),
            format!("unset {}; codex", EnvVars::session_work_type_name()),
        );
    }

    #[rstest]
    #[case::agent_command(
        "claude",
        "unset ARMYKNIFE_SESSION_VIBE_LAUNCH; ARMYKNIFE_SESSION_VIBE_LAUNCH=1 claude"
    )]
    #[case::non_agent_command("nvim", "unset ARMYKNIFE_SESSION_VIBE_LAUNCH; nvim")]
    fn scopes_vibe_launch_marker_to_agent_process(#[case] command: &str, #[case] expected: &str) {
        let env_vars = [(EnvVars::session_vibe_launch_name(), "1")];

        assert_eq!(
            scope_session_launch_env(command, Engine::Claude, &env_vars),
            expected
        );
    }

    #[test]
    fn scopes_work_type_and_vibe_launch_marker_to_agent_process() {
        let env_vars = [
            (EnvVars::session_work_type_name(), "sample-skill"),
            (EnvVars::session_vibe_launch_name(), "1"),
        ];

        assert_eq!(
            scope_session_launch_env("claude", Engine::Claude, &env_vars),
            "unset ARMYKNIFE_SESSION_WORK_TYPE; unset ARMYKNIFE_SESSION_VIBE_LAUNCH; ARMYKNIFE_SESSION_WORK_TYPE=sample-skill ARMYKNIFE_SESSION_VIBE_LAUNCH=1 claude"
        );
    }

    #[test]
    fn scopes_watch_web_launch_id_to_the_agent_process() {
        let env_vars = [
            (EnvVars::session_launch_id_name(), "launch-fixture"),
            (EnvVars::session_has_initial_prompt_name(), "0"),
        ];

        assert_eq!(
            scope_session_launch_env("claude", Engine::Claude, &env_vars),
            "unset ARMYKNIFE_SESSION_LAUNCH_ID; unset ARMYKNIFE_SESSION_HAS_INITIAL_PROMPT; ARMYKNIFE_SESSION_LAUNCH_ID=launch-fixture ARMYKNIFE_SESSION_HAS_INITIAL_PROMPT=0 claude"
        );
    }

    #[rstest]
    #[case::claude_to_codex(Engine::Codex, "claude", "codex")]
    #[case::claude_args_dropped(Engine::Codex, "claude --dangerously-skip-permissions", "codex")]
    #[case::claude_stays_claude(Engine::Claude, "claude --model opus", "claude --model opus")]
    #[case::wrapper_untouched(Engine::Codex, "claude-code", "claude-code")]
    #[case::other_command_untouched(Engine::Codex, "nvim", "nvim")]
    #[case::codex_pane_untouched(Engine::Codex, "codex --search", "codex --search")]
    fn test_retarget_agent_command(
        #[case] engine: Engine,
        #[case] command: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(retarget_agent_command(command, engine), expected);
    }

    #[rstest]
    #[case::claude_without_prompt(Engine::Claude, "claude", None)]
    #[case::codex_without_prompt(Engine::Codex, "codex", None)]
    #[case::non_agent_with_prompt(Engine::Claude, "nvim", Some("/tmp/prompt.txt"))]
    #[case::non_agent_without_prompt(Engine::Claude, "bash", None)]
    #[case::other_engine_with_prompt(Engine::Claude, "codex", Some("/tmp/prompt.txt"))]
    #[case::other_engine_with_prompt_reversed(Engine::Codex, "claude", Some("/tmp/prompt.txt"))]
    fn test_apply_prompt_if_agent_no_expansion(
        #[case] engine: Engine,
        #[case] command: &str,
        #[case] path: Option<&str>,
    ) {
        let path_buf = path.map(PathBuf::from);
        let result = apply_prompt_if_agent(command, engine, None, None, path_buf.as_deref(), true);
        assert_eq!(result, command);
    }

    #[rstest]
    #[case::claude_with_cleanup(
        Engine::Claude,
        "claude",
        "/tmp/prompt.txt",
        true,
        "claude \"$(cat /tmp/prompt.txt)\" && rm /tmp/prompt.txt"
    )]
    #[case::claude_without_cleanup(
        Engine::Claude,
        "claude",
        "/tmp/prompt.txt",
        false,
        "claude \"$(cat /tmp/prompt.txt)\""
    )]
    #[case::codex_with_cleanup(
        Engine::Codex,
        "codex",
        "/tmp/prompt.txt",
        true,
        "codex \"$(cat /tmp/prompt.txt)\" && rm /tmp/prompt.txt"
    )]
    #[case::codex_without_cleanup(
        Engine::Codex,
        "codex",
        "/tmp/prompt.txt",
        false,
        "codex \"$(cat /tmp/prompt.txt)\""
    )]
    #[case::claude_wrapper_still_gets_prompt(
        Engine::Claude,
        "claude-code",
        "/tmp/prompt.txt",
        true,
        "claude-code \"$(cat /tmp/prompt.txt)\" && rm /tmp/prompt.txt"
    )]
    #[case::claude_code_with_cleanup(
        Engine::Claude,
        "claude code",
        "/tmp/prompt.txt",
        true,
        "claude code \"$(cat /tmp/prompt.txt)\" && rm /tmp/prompt.txt"
    )]
    fn test_apply_prompt_if_agent_with_file(
        #[case] engine: Engine,
        #[case] command: &str,
        #[case] path: &str,
        #[case] cleanup: bool,
        #[case] expected: &str,
    ) {
        let path_buf = PathBuf::from(path);
        let result = apply_prompt_if_agent(command, engine, None, None, Some(&path_buf), cleanup);
        assert_eq!(result, expected);
    }

    #[rstest]
    #[case::claude_with_model_no_prompt(
        Engine::Claude,
        "claude",
        Some("opus"),
        None,
        None,
        "claude --model opus"
    )]
    #[case::claude_with_extra_args_and_model(
        Engine::Claude,
        "claude -p agent1",
        Some("opus"),
        None,
        None,
        "claude --model opus -p agent1"
    )]
    #[case::claude_without_model_unchanged(Engine::Claude, "claude", None, None, None, "claude")]
    #[case::non_agent_with_model_unchanged(
        Engine::Claude,
        "nvim",
        Some("opus"),
        None,
        None,
        "nvim"
    )]
    #[case::claude_prefixed_other_command_unchanged(
        Engine::Claude,
        "claude-code",
        Some("opus"),
        None,
        None,
        "claude-code"
    )]
    #[case::claude_with_model_and_prompt(
        Engine::Claude,
        "claude",
        Some("opus"),
        None,
        Some("/tmp/prompt.txt"),
        "claude --model opus \"$(cat /tmp/prompt.txt)\" && rm /tmp/prompt.txt"
    )]
    #[case::claude_with_effort(
        Engine::Claude,
        "claude",
        None,
        Some(ReasoningEffort::Max),
        None,
        "claude --effort max"
    )]
    #[case::claude_with_model_effort_and_prompt(
        Engine::Claude,
        "claude -p agent1",
        Some("opus"),
        Some(ReasoningEffort::XHigh),
        Some("/tmp/prompt.txt"),
        "claude --model opus --effort xhigh -p agent1 \"$(cat /tmp/prompt.txt)\" && rm /tmp/prompt.txt"
    )]
    #[case::codex_with_model_no_prompt(
        Engine::Codex,
        "codex",
        Some("gpt-5"),
        None,
        None,
        "codex --model gpt-5"
    )]
    #[case::codex_with_extra_args_and_model(
        Engine::Codex,
        "codex --search",
        Some("gpt-5"),
        None,
        None,
        "codex --model gpt-5 --search"
    )]
    #[case::codex_prefixed_other_command_unchanged(
        Engine::Codex,
        "codex-wrapper",
        Some("gpt-5"),
        Some(ReasoningEffort::Max),
        None,
        "codex-wrapper"
    )]
    #[case::codex_with_model_and_prompt(
        Engine::Codex,
        "codex",
        Some("gpt-5"),
        None,
        Some("/tmp/prompt.txt"),
        "codex --model gpt-5 \"$(cat /tmp/prompt.txt)\" && rm /tmp/prompt.txt"
    )]
    #[case::codex_effort_only(
        Engine::Codex,
        "codex",
        None,
        Some(ReasoningEffort::Max),
        None,
        "codex -c model_reasoning_effort=max"
    )]
    #[case::codex_persistent_effort(
        Engine::Codex,
        "codex",
        None,
        Some(ReasoningEffort::Persistent),
        None,
        "codex -c model_reasoning_effort=persistent"
    )]
    #[case::codex_effort_keeps_extra_args(
        Engine::Codex,
        "codex --search",
        None,
        Some(ReasoningEffort::XHigh),
        None,
        "codex -c model_reasoning_effort=xhigh --search"
    )]
    #[case::codex_model_and_effort_with_prompt(
        Engine::Codex,
        "codex",
        Some("gpt-5.6-luna"),
        Some(ReasoningEffort::Max),
        Some("/tmp/prompt.txt"),
        "codex --model gpt-5.6-luna -c model_reasoning_effort=max \"$(cat /tmp/prompt.txt)\" && rm /tmp/prompt.txt"
    )]
    #[case::other_engine_pane_keeps_model_effort_and_prompt_off(
        Engine::Claude,
        "codex",
        Some("opus"),
        Some(ReasoningEffort::Max),
        Some("/tmp/prompt.txt"),
        "codex"
    )]
    fn test_apply_prompt_if_agent_with_launch_flags(
        #[case] engine: Engine,
        #[case] command: &str,
        #[case] model: Option<&str>,
        #[case] effort: Option<ReasoningEffort>,
        #[case] path: Option<&str>,
        #[case] expected: &str,
    ) {
        let path_buf = path.map(PathBuf::from);
        let result =
            apply_prompt_if_agent(command, engine, model, effort, path_buf.as_deref(), true);
        assert_eq!(result, expected);
    }
}
