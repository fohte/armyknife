use std::io::Write;
use std::path::Path;

use anyhow::Result;
use serde_json::{Value, json};

use super::super::delegated_request_notification;
use super::super::peer::notify;
use super::super::store;
use super::super::types::{Engine, HookEvent};
use crate::shared::config::{self, AgentConfig};

const FORWARDED_REASON: &str =
    "The question was forwarded to the parent. Wait for the parent's response, then end this turn.";

struct QuestionToolCall<'a> {
    event: HookEvent,
    engine: Engine,
    session_id: &'a str,
    tool_name: Option<&'a str>,
    tool_input: Option<&'a Value>,
}

fn notify_if_question_forwarded(
    request: &QuestionToolCall<'_>,
    sessions_dir: &Path,
    load_config: impl FnOnce() -> Result<AgentConfig>,
    send: impl FnMut(&str, &str) -> Result<()>,
) -> Result<bool> {
    if !is_question_tool(request.event, request.engine, request.tool_name) {
        return Ok(false);
    }
    let Some(tool_input) = request.tool_input else {
        return Ok(false);
    };

    let (session, agent_config) = delegated_request_notification::load_routing_context(
        sessions_dir,
        request.session_id,
        load_config,
    );
    delegated_request_notification::notify_if_delegated_request(
        sessions_dir,
        session.as_ref(),
        "question",
        tool_input,
        &agent_config,
        send,
    )
}

pub(super) fn handle_pre_tool_use(
    event: HookEvent,
    engine: Engine,
    session_id: &str,
    tool_name: Option<&str>,
    tool_input: Option<&Value>,
    output: impl Write,
) -> bool {
    let request = QuestionToolCall {
        event,
        engine,
        session_id,
        tool_name,
        tool_input,
    };
    if !is_question_tool(request.event, request.engine, request.tool_name)
        || request.tool_input.is_none()
    {
        return false;
    }
    let sessions_dir = match store::sessions_dir() {
        Ok(sessions_dir) => sessions_dir,
        Err(error) => {
            tracing::warn!(
                event = "agent.delegated_question.session_directory_failed",
                session = %request.session_id,
                error = %format!("{error:#}"),
            );
            return false;
        }
    };
    handle_pre_tool_use_with(
        &request,
        &sessions_dir,
        || config::load_config().map(|config| config.agent),
        |recipient, message| notify::notify(recipient, message, Some(session_id), None).map(|_| ()),
        output,
    )
}

fn handle_pre_tool_use_with(
    request: &QuestionToolCall<'_>,
    sessions_dir: &Path,
    load_config: impl FnOnce() -> Result<AgentConfig>,
    send: impl FnMut(&str, &str) -> Result<()>,
    output: impl Write,
) -> bool {
    let forwarded = match notify_if_question_forwarded(request, sessions_dir, load_config, send) {
        Ok(forwarded) => forwarded,
        Err(error) => {
            tracing::warn!(
                event = "agent.delegated_question.routing_failed",
                session = %request.session_id,
                error = %format!("{error:#}"),
            );
            false
        }
    };
    if !forwarded {
        return false;
    }
    if let Err(error) = write_deny_response(output) {
        tracing::warn!(
            event = "agent.delegated_question.deny_response_failed",
            session = %request.session_id,
            error = %format!("{error:#}"),
        );
    }
    true
}

fn is_question_tool(event: HookEvent, engine: Engine, tool_name: Option<&str>) -> bool {
    event == HookEvent::PreToolUse
        && matches!(
            (engine, tool_name),
            (Engine::Claude, Some("AskUserQuestion"))
                | (Engine::Codex, Some("request_user_input_async"))
        )
}

pub(super) fn write_deny_response(mut writer: impl Write) -> Result<()> {
    let response = json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": FORWARDED_REASON,
        }
    });
    serde_json::to_writer(&mut writer, &response)?;
    writeln!(writer)?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use rstest::{fixture, rstest};
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::{QuestionToolCall, handle_pre_tool_use_with, is_question_tool};
    use crate::commands::agent::store;
    use crate::commands::agent::types::{Engine, HookEvent};
    use crate::shared::config::AgentConfig;

    #[fixture]
    fn sessions_dir() -> TempDir {
        tempfile::tempdir().expect("temporary sessions directory should be created")
    }

    fn save_session(sessions_dir: &Path, session_id: &str, status: &str, ancestors: &[&str]) {
        let session = serde_json::from_value(json!({
            "session_id": session_id,
            "cwd": "/tmp/fixture-worktree",
            "status": status,
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "child_launch": if ancestors.is_empty() { "allow" } else { "deny" },
            "ancestor_session_ids": ancestors,
        }))
        .expect("test session should deserialize");
        store::save_session_to(sessions_dir, &session).expect("test session should save");
    }

    fn config(template: Option<&str>) -> AgentConfig {
        AgentConfig {
            delegated_request_notification: template.map(str::to_string),
            ..AgentConfig::default()
        }
    }

    fn question_tool_call<'a>(
        event: HookEvent,
        engine: Engine,
        session_id: &'a str,
        tool_name: Option<&'a str>,
        tool_input: Option<&'a Value>,
    ) -> QuestionToolCall<'a> {
        QuestionToolCall {
            event,
            engine,
            session_id,
            tool_name,
            tool_input,
        }
    }

    #[rstest]
    #[case::claude(HookEvent::PreToolUse, Engine::Claude, Some("AskUserQuestion"), true)]
    #[case::codex(
        HookEvent::PreToolUse,
        Engine::Codex,
        Some("request_user_input_async"),
        true
    )]
    #[case::wrong_claude_tool(HookEvent::PreToolUse, Engine::Claude, Some("Bash"), false)]
    #[case::wrong_codex_tool(HookEvent::PreToolUse, Engine::Codex, Some("AskUserQuestion"), false)]
    #[case::wrong_event(HookEvent::PostToolUse, Engine::Claude, Some("AskUserQuestion"), false)]
    fn matches_only_question_tools(
        #[case] event: HookEvent,
        #[case] engine: Engine,
        #[case] tool_name: Option<&str>,
        #[case] expected: bool,
    ) {
        assert_eq!(is_question_tool(event, engine, tool_name), expected);
    }

    #[rstest]
    #[case::claude(
        Engine::Claude,
        "AskUserQuestion",
        json!({
            "questions": [{
                "question": "Which option?",
                "header": "Choice",
                "options": [{ "label": "First" }, { "label": "Second" }],
                "multiSelect": false,
            }],
        }),
    )]
    #[case::codex(
        Engine::Codex,
        "request_user_input_async",
        json!({
            "questions": [{
                "title": "Which option?",
                "options": [{ "label": "First" }, { "label": "Second" }],
            }],
        }),
    )]
    fn forwards_question_and_denies_only_after_parent_delivery(
        sessions_dir: TempDir,
        #[case] engine: Engine,
        #[case] tool_name: &str,
        #[case] question: Value,
    ) {
        save_session(sessions_dir.path(), "parent-session", "paused", &[]);
        save_session(
            sessions_dir.path(),
            "child-session",
            "running",
            &["parent-session"],
        );
        let mut sent = Vec::new();

        let request = question_tool_call(
            HookEvent::PreToolUse,
            engine,
            "child-session",
            Some(tool_name),
            Some(&question),
        );
        let mut output = Vec::new();
        let forwarded = handle_pre_tool_use_with(
            &request,
            sessions_dir.path(),
            || Ok(config(Some("{request}"))),
            |recipient, message| {
                sent.push((
                    recipient.to_string(),
                    serde_json::from_str::<Value>(message)?,
                ));
                Ok(())
            },
            &mut output,
        );

        assert_eq!(
            (
                forwarded,
                sent,
                serde_json::from_slice::<Value>(&output).expect("deny response should be JSON"),
            ),
            (
                true,
                vec![(
                    "parent-session".to_string(),
                    json!({
                        "request": question,
                        "type": "question",
                    }),
                )],
                json!({
                    "hookSpecificOutput": {
                        "hookEventName": "PreToolUse",
                        "permissionDecision": "deny",
                        "permissionDecisionReason": "The question was forwarded to the parent. Wait for the parent's response, then end this turn.",
                    },
                }),
            ),
        );
    }

    #[rstest]
    #[case::no_template(None, "paused", true)]
    #[case::parent_ended(Some("{request}"), "ended", true)]
    #[case::delivery_failed(Some("{request}"), "running", false)]
    fn does_not_deny_when_question_is_not_forwarded(
        sessions_dir: TempDir,
        #[case] template: Option<&str>,
        #[case] parent_status: &str,
        #[case] delivery_succeeds: bool,
    ) {
        save_session(sessions_dir.path(), "parent-session", parent_status, &[]);
        save_session(
            sessions_dir.path(),
            "child-session",
            "running",
            &["parent-session"],
        );

        let question = json!({ "questions": [{ "question": "Continue?" }] });
        let request = question_tool_call(
            HookEvent::PreToolUse,
            Engine::Claude,
            "child-session",
            Some("AskUserQuestion"),
            Some(&question),
        );
        let mut output = Vec::new();
        let forwarded = handle_pre_tool_use_with(
            &request,
            sessions_dir.path(),
            || Ok(config(template)),
            |_, _| {
                if delivery_succeeds {
                    Ok(())
                } else {
                    anyhow::bail!("parent delivery failed")
                }
            },
            &mut output,
        );

        assert_eq!((forwarded, output), (false, Vec::<u8>::new()));
    }

    #[rstest]
    #[case::other_tool(HookEvent::PreToolUse, Engine::Claude, Some("Bash"))]
    #[case::other_event(HookEvent::PostToolUse, Engine::Claude, Some("AskUserQuestion"))]
    fn continues_without_deny_for_non_question_tool_hooks(
        sessions_dir: TempDir,
        #[case] event: HookEvent,
        #[case] engine: Engine,
        #[case] tool_name: Option<&str>,
    ) {
        let mut config_loaded = false;
        let mut sent = false;
        let input = json!({ "questions": [{ "question": "Continue?" }] });
        let request = question_tool_call(event, engine, "child-session", tool_name, Some(&input));
        let mut output = Vec::new();

        let handled = handle_pre_tool_use_with(
            &request,
            sessions_dir.path(),
            || {
                config_loaded = true;
                Ok(config(Some("{request}")))
            },
            |_, _| {
                sent = true;
                Ok(())
            },
            &mut output,
        );

        assert_eq!(
            (handled, config_loaded, sent, output),
            (false, false, false, Vec::<u8>::new()),
        );
    }

    #[rstest]
    fn does_not_forward_a_non_delegated_session(sessions_dir: TempDir) {
        save_session(sessions_dir.path(), "parent-session", "running", &[]);
        save_session(sessions_dir.path(), "main-session", "running", &[]);
        let mut sent = false;

        let question = json!({ "questions": [{ "question": "Continue?" }] });
        let request = question_tool_call(
            HookEvent::PreToolUse,
            Engine::Claude,
            "main-session",
            Some("AskUserQuestion"),
            Some(&question),
        );
        let mut output = Vec::new();
        let forwarded = handle_pre_tool_use_with(
            &request,
            sessions_dir.path(),
            || Ok(config(Some("{request}"))),
            |_, _| {
                sent = true;
                Ok(())
            },
            &mut output,
        );

        assert_eq!((forwarded, sent, output), (false, false, Vec::<u8>::new()));
    }

    #[rstest]
    fn keeps_the_hook_handled_when_deny_output_fails(sessions_dir: TempDir) {
        save_session(sessions_dir.path(), "parent-session", "paused", &[]);
        save_session(
            sessions_dir.path(),
            "child-session",
            "running",
            &["parent-session"],
        );
        let mut sent = false;

        let question = json!({ "questions": [{ "question": "Continue?" }] });
        let request = question_tool_call(
            HookEvent::PreToolUse,
            Engine::Claude,
            "child-session",
            Some("AskUserQuestion"),
            Some(&question),
        );
        let handled = handle_pre_tool_use_with(
            &request,
            sessions_dir.path(),
            || Ok(config(Some("{request}"))),
            |_, _| {
                sent = true;
                Ok(())
            },
            FailingWriter,
        );

        assert_eq!((handled, sent), (true, true));
    }

    struct FailingWriter;

    impl std::io::Write for FailingWriter {
        fn write(&mut self, _buffer: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("fixture writer failed"))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("fixture writer failed"))
        }
    }
}
