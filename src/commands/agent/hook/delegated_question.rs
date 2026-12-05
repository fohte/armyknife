use std::io::Write;
use std::path::Path;

use anyhow::Result;
use serde_json::{Value, json};

use super::super::delegated_request_notification;
use super::super::store;
use super::super::types::{Engine, HookEvent};
use crate::shared::config::AgentConfig;

const FORWARDED_REASON: &str =
    "The question was forwarded to the parent. Wait for the parent's response, then end this turn.";

pub(super) fn notify_if_question_forwarded(
    event: HookEvent,
    engine: Engine,
    session_id: &str,
    tool_name: Option<&str>,
    tool_input: Option<&Value>,
    sessions_dir: &Path,
    load_config: impl FnOnce() -> Result<AgentConfig>,
    send: impl FnMut(&str, &str) -> Result<()>,
) -> Result<bool> {
    if !is_question_tool(event, engine, tool_name) {
        return Ok(false);
    }
    let Some(tool_input) = tool_input else {
        return Ok(false);
    };

    let (session, agent_config) =
        delegated_request_notification::load_routing_context(sessions_dir, session_id, load_config);
    delegated_request_notification::notify_if_delegated_request(
        sessions_dir,
        session.as_ref(),
        "question",
        tool_input,
        &agent_config,
        send,
    )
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

pub(super) fn write_deny_if_forwarded(forwarded: bool, writer: impl Write) -> Result<bool> {
    if !forwarded {
        return Ok(false);
    }
    write_deny_response(writer)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use rstest::{fixture, rstest};
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::{is_question_tool, notify_if_question_forwarded, write_deny_if_forwarded};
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

        let forwarded = notify_if_question_forwarded(
            HookEvent::PreToolUse,
            engine,
            "child-session",
            Some(tool_name),
            Some(&question),
            sessions_dir.path(),
            || Ok(config(Some("{request}"))),
            |recipient, message| {
                sent.push((
                    recipient.to_string(),
                    serde_json::from_str::<Value>(message)?,
                ));
                Ok(())
            },
        )
        .expect("the delegated question should be routed");

        let mut output = Vec::new();
        let denied = write_deny_if_forwarded(forwarded, &mut output)
            .expect("a forwarded question should write a deny response");
        assert_eq!(
            (
                forwarded,
                sent,
                denied,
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
                true,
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

        let forwarded = notify_if_question_forwarded(
            HookEvent::PreToolUse,
            Engine::Claude,
            "child-session",
            Some("AskUserQuestion"),
            Some(&json!({ "questions": [{ "question": "Continue?" }] })),
            sessions_dir.path(),
            || Ok(config(template)),
            |_, _| {
                if delivery_succeeds {
                    Ok(())
                } else {
                    anyhow::bail!("parent delivery failed")
                }
            },
        )
        .expect("unavailable forwarding should leave the hook unblocked");

        let mut output = Vec::new();
        let denied = write_deny_if_forwarded(forwarded, &mut output)
            .expect("an unavailable question should continue without a response");

        assert_eq!(
            (forwarded, denied, output),
            (false, false, Vec::<u8>::new())
        );
    }

    #[rstest]
    fn does_not_forward_a_non_delegated_session(sessions_dir: TempDir) {
        save_session(sessions_dir.path(), "parent-session", "running", &[]);
        save_session(sessions_dir.path(), "main-session", "running", &[]);
        let mut sent = false;

        let forwarded = notify_if_question_forwarded(
            HookEvent::PreToolUse,
            Engine::Claude,
            "main-session",
            Some("AskUserQuestion"),
            Some(&json!({ "questions": [{ "question": "Continue?" }] })),
            sessions_dir.path(),
            || Ok(config(Some("{request}"))),
            |_, _| {
                sent = true;
                Ok(())
            },
        )
        .expect("a main session should continue normally");

        let mut output = Vec::new();
        let denied = write_deny_if_forwarded(forwarded, &mut output)
            .expect("a main session should continue without a response");

        assert_eq!(
            (forwarded, sent, denied, output),
            (false, false, false, Vec::<u8>::new())
        );
    }
}
