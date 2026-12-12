use std::io::Write;

use anyhow::Result;

use super::stop;
use crate::commands::agent::types::{BG_RUN_PENDING_TASK_MARKER, Engine, HookEvent, Session};

pub(super) fn clear_pending_tasks_for_new_process(
    session: &mut Session,
    engine: Engine,
    source: Option<&str>,
) -> bool {
    if engine != Engine::Claude || !matches!(source, Some("startup" | "resume")) {
        return false;
    }

    let had_claude_tasks = session
        .pending_bg_task_ids
        .iter()
        .any(|task_id| task_id.as_str() != BG_RUN_PENDING_TASK_MARKER)
        || !session.pending_agent_task_ids.is_empty();
    // The detached armyknife run outlives Claude and is tracked separately.
    session
        .pending_bg_task_ids
        .retain(|task_id| task_id.as_str() == BG_RUN_PENDING_TASK_MARKER);
    session.pending_agent_task_ids.clear();
    had_claude_tasks
}

pub(super) fn write_hook_response(
    event: HookEvent,
    engine: Engine,
    block_reason: Option<&str>,
    marker: Option<&str>,
    hook_context: Option<&str>,
    output: impl Write,
) -> Result<()> {
    if event == HookEvent::SessionStart {
        let marker = if engine == Engine::Claude {
            marker
        } else {
            None
        };
        let context = if let Some(hook_context) = hook_context {
            hook_context
        } else {
            let base_context = session_start_context(marker);
            return stop::write_session_start_response(&base_context, output);
        };
        return stop::write_session_start_response(context, output);
    }
    if let Some(additional_context) = hook_context
        && engine == Engine::Claude
        && matches!(event, HookEvent::UserPromptSubmit | HookEvent::PostToolUse)
    {
        return stop::write_additional_context_response(event, additional_context, output);
    }
    stop::write_response(engine, event, block_reason, output)
}

pub(super) fn write_without_instruction(output: impl Write) -> Result<()> {
    stop::write_session_start_response("", output)
}

pub(super) fn session_start_context(marker: Option<&str>) -> String {
    let web_ui_instruction = super::super::web_ui::session_start_instruction();
    let mut context = web_ui_instruction.to_string();
    if let Some(marker) = marker {
        context.push('\n');
        context.push('\n');
        context.push_str(&super::super::watch_web_user_marker::session_start_context(
            marker,
        ));
    }
    context
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::claude_without_watch_web_marker(Engine::Claude, None)]
    #[case::claude_with_watch_web_marker(
        Engine::Claude,
        Some("⟦armyknife-user:fixture-marker-cobalt⟧")
    )]
    #[case::codex(Engine::Codex, None)]
    fn session_start_response_includes_the_web_ui_instruction_without_the_decision_instruction(
        #[case] engine: Engine,
        #[case] marker: Option<&str>,
    ) {
        let mut output = Vec::new();

        write_hook_response(
            HookEvent::SessionStart,
            engine,
            None,
            marker,
            None,
            &mut output,
        )
        .expect("SessionStart response should serialize");

        let web_ui_instruction = "When you start a local web UI (an HTTP server with a port), register it with `a agent web-ui add <URL> --name <NAME>`.";
        let mut expected_context = web_ui_instruction.to_string();
        if let Some(marker) = marker {
            expected_context.push('\n');
            expected_context.push('\n');
            expected_context.push_str(
                &crate::commands::agent::watch_web_user_marker::session_start_context(marker),
            );
        }

        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&output)
                .expect("response should be valid JSON"),
            serde_json::json!({
                "hookSpecificOutput": {
                    "hookEventName": "SessionStart",
                    "additionalContext": expected_context,
                }
            }),
        );
    }

    #[test]
    fn codex_non_session_start_response_uses_the_existing_stop_response() {
        let mut output = Vec::new();

        write_hook_response(
            HookEvent::PostToolUse,
            Engine::Codex,
            None,
            None,
            None,
            &mut output,
        )
        .expect("Codex response should write");

        assert_eq!(output, b"");
    }

    #[rstest]
    #[case::user_prompt_submit(HookEvent::UserPromptSubmit, "UserPromptSubmit")]
    #[case::post_tool_use(HookEvent::PostToolUse, "PostToolUse")]
    fn response_adds_persistent_context(
        #[case] event: HookEvent,
        #[case] expected_event_name: &str,
    ) {
        let mut output = Vec::new();

        write_hook_response(
            event,
            Engine::Claude,
            None,
            None,
            Some("Persistent role instructions."),
            &mut output,
        )
        .expect("additional context should write");

        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&output)
                .expect("response should be valid JSON"),
            serde_json::json!({
                "hookSpecificOutput": {
                    "hookEventName": expected_event_name,
                    "additionalContext": "Persistent role instructions.",
                }
            }),
        );
    }
}
