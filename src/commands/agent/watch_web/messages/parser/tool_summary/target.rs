//! Picks the text that says what a tool call acted on.

use serde_json::Value;

pub(in crate::commands::agent::watch_web::messages) fn truncated_preview(text: &str) -> String {
    let mut chars = text.chars();
    let preview = chars.by_ref().take(200).collect::<String>();
    if chars.next().is_some() {
        format!("{preview}…")
    } else {
        preview
    }
}

pub(in crate::commands::agent::watch_web::messages) fn operation_target(
    name: &str,
    detail: Option<&Value>,
) -> Option<String> {
    // The `message` of these Codex tools is encrypted, so no other part of their input is shown.
    let readable_key = match name {
        "send_message" | "followup_task" => "target",
        "spawn_agent" => "task_name",
        _ => return known_target(name, detail).or_else(|| input_preview(detail?)),
    };
    non_empty(detail?.get(readable_key)?).map(str::to_owned)
}

/// Codex items wrap the input in an envelope (`id`, `status`, `result`, ...) that must not be shown.
pub(super) fn codex_target(name: &str, detail: Option<&Value>) -> Option<String> {
    match detail
        .and_then(|detail| detail.get("type"))
        .and_then(Value::as_str)
    {
        // An MCP tool may share a name with a Codex tool, but its arguments are readable.
        Some("McpToolCall" | "mcpToolCall") => {
            let arguments = detail.and_then(|detail| detail.get("arguments"));
            known_target(name, arguments).or_else(|| input_preview(arguments?))
        }
        Some("CommandExecution" | "commandExecution" | "FileChange" | "fileChange") => {
            known_target(name, detail)
        }
        _ => operation_target(name, detail),
    }
}

fn known_target(name: &str, detail: Option<&Value>) -> Option<String> {
    let detail = detail?;
    let nested = detail
        .get("arguments")
        .or_else(|| detail.get("input"))
        .or_else(|| detail.get("parameters"));
    field_target(name, detail)
        .or_else(|| field_target(name, nested?))
        .or_else(|| {
            detail
                .as_str()
                .filter(|_| matches!(name, "exec" | "shell" | "CommandExecution"))
                .map(str::to_owned)
        })
        .or_else(|| changed_paths(detail))
}

fn field_target(name: &str, input: &Value) -> Option<String> {
    let tool_keys: &[&str] = match name {
        "Skill" => &["skill", "args"],
        "Agent" | "Task" => &["subagent_type", "description"],
        "Grep" | "Glob" => &["pattern", "path"],
        "SendMessage" => &["to", "summary", "message"],
        _ => &[],
    };
    let parts = tool_keys
        .iter()
        .filter_map(|key| non_empty(input.get(key)?))
        .collect::<Vec<_>>();
    if !parts.is_empty() {
        return Some(parts.join(" · "));
    }
    [
        "command",
        "file_path",
        "path",
        "pattern",
        "url",
        "query",
        "notebook_path",
        "expr",
        "logql",
        "name_pattern",
        "qualified_name",
    ]
    .into_iter()
    .find_map(|key| match input.get(key)? {
        Value::Array(argv) if key == "command" => command_line(argv),
        value => non_empty(value).map(str::to_owned),
    })
}

fn non_empty(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

fn command_line(argv: &[Value]) -> Option<String> {
    let argv = argv.iter().map(Value::as_str).collect::<Option<Vec<_>>>()?;
    let line = match argv.as_slice() {
        [_, "-lc" | "-c", script] => (*script).to_owned(),
        _ => argv.join(" "),
    };
    (!line.is_empty()).then_some(line)
}

fn changed_paths(detail: &Value) -> Option<String> {
    let paths = match detail.get("changes")? {
        Value::Object(changes) => changes.keys().cloned().collect::<Vec<_>>(),
        Value::Array(changes) => changes
            .iter()
            .filter_map(|change| change.get("path").and_then(Value::as_str))
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    };
    (!paths.is_empty()).then(|| paths.join(", "))
}

fn input_preview(input: &Value) -> Option<String> {
    input.as_object().filter(|input| !input.is_empty())?;
    Some(truncated_preview(&input.to_string()))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::{Value, json};

    use super::{codex_target, operation_target};

    #[rstest]
    #[case::skill("Skill", json!({"skill": "fixture-skill"}), Some("fixture-skill"))]
    #[case::skill_with_args(
        "Skill",
        json!({"skill": "fixture-skill", "args": "--fixture"}),
        Some("fixture-skill · --fixture")
    )]
    #[case::skill_with_empty_args(
        "Skill",
        json!({"skill": "fixture-skill", "args": ""}),
        Some("fixture-skill")
    )]
    #[case::agent(
        "Agent",
        json!({"subagent_type": "Explore", "description": "Find fixtures", "prompt": "hidden"}),
        Some("Explore · Find fixtures")
    )]
    #[case::task("Task", json!({"description": "Find fixtures"}), Some("Find fixtures"))]
    #[case::grep(
        "Grep",
        json!({"pattern": "fixture", "path": "src"}),
        Some("fixture · src")
    )]
    #[case::glob("Glob", json!({"pattern": "*.rs"}), Some("*.rs"))]
    #[case::claude_send_message(
        "SendMessage",
        json!({"to": "fixture-agent", "summary": "Greet", "message": "Hello"}),
        Some("fixture-agent · Greet · Hello")
    )]
    #[case::codex_send_message(
        "send_message",
        json!({"target": "fixture-agent", "message": "gAAAAfixture"}),
        Some("fixture-agent")
    )]
    #[case::followup_task(
        "followup_task",
        json!({"target": "fixture-agent", "message": "gAAAAfixture"}),
        Some("fixture-agent")
    )]
    #[case::spawn_agent(
        "spawn_agent",
        json!({"task_name": "fixture_task", "message": "gAAAAfixture"}),
        Some("fixture_task")
    )]
    #[case::send_message_without_target("send_message", json!({"message": "gAAAAfixture"}), None)]
    #[case::followup_task_without_target(
        "followup_task",
        json!({"message": "gAAAAfixture"}),
        None
    )]
    #[case::spawn_agent_without_task_name("spawn_agent", json!({"message": "gAAAAfixture"}), None)]
    #[case::generic_field_order(
        "Read",
        json!({"query": "later", "file_path": "src/fixture.rs"}),
        Some("src/fixture.rs")
    )]
    #[case::notebook_path("Fixture", json!({"notebook_path": "a.ipynb"}), Some("a.ipynb"))]
    #[case::expr("Fixture", json!({"expr": "up"}), Some("up"))]
    #[case::logql("Fixture", json!({"logql": "{app=\"x\"}"}), Some("{app=\"x\"}"))]
    #[case::name_pattern("Fixture", json!({"name_pattern": "^x$"}), Some("^x$"))]
    #[case::qualified_name("Fixture", json!({"qualified_name": "a.b"}), Some("a.b"))]
    #[case::login_shell_array(
        "shell",
        json!({"command": ["/bin/zsh", "-lc", "echo fixture"]}),
        Some("echo fixture")
    )]
    #[case::shell_c_array(
        "shell",
        json!({"command": ["sh", "-c", "echo fixture"]}),
        Some("echo fixture")
    )]
    #[case::argv_array(
        "shell",
        json!({"command": ["echo", "fixture"]}),
        Some("echo fixture")
    )]
    #[case::empty_command_array(
        "shell",
        json!({"command": []}),
        Some(r#"{"command":[]}"#)
    )]
    #[case::non_string_command_element(
        "shell",
        json!({"command": ["echo", 1]}),
        Some(r#"{"command":["echo",1]}"#)
    )]
    #[case::other_input(
        "wait_agent",
        json!({"timeout_ms": 1000}),
        Some(r#"{"timeout_ms":1000}"#)
    )]
    #[case::empty_object("Fixture", json!({}), None)]
    #[case::non_object("apply_patch", json!("patch text"), None)]
    fn picks_the_target_of_a_tool_input(
        #[case] name: &str,
        #[case] input: Value,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(
            operation_target(name, Some(&input)),
            expected.map(str::to_owned)
        );
    }

    #[test]
    fn a_tool_without_an_input_has_no_target() {
        assert_eq!(operation_target("Fixture", None), None);
    }

    #[test]
    fn truncates_an_input_without_a_target_field() {
        let input = json!({"value": "x".repeat(300)});

        assert_eq!(
            operation_target("Fixture", Some(&input)),
            Some(format!(r#"{{"value":"{}…"#, "x".repeat(190))),
        );
    }

    #[rstest]
    #[case::mcp_arguments_only(
        "fixture_tool",
        json!({"type": "McpToolCall", "id": "a", "status": "completed", "arguments": {"limit": 1}, "result": "hidden"}),
        Some(r#"{"limit":1}"#)
    )]
    #[case::mcp_tool_named_like_a_codex_tool(
        "send_message",
        json!({"type": "McpToolCall", "id": "a", "arguments": {"text": "Hello"}}),
        Some(r#"{"text":"Hello"}"#)
    )]
    #[case::mcp_empty_arguments(
        "fixture_tool",
        json!({"type": "mcpToolCall", "id": "a", "arguments": {}}),
        None
    )]
    #[case::command_execution_array(
        "CommandExecution",
        json!({"type": "CommandExecution", "id": "a", "command": ["/bin/zsh", "-lc", "echo fixture"]}),
        Some("echo fixture")
    )]
    #[case::command_execution_without_command(
        "CommandExecution",
        json!({"type": "commandExecution", "id": "a", "aggregated_output": "hidden"}),
        None
    )]
    #[case::file_change_without_paths(
        "edit_file",
        json!({"type": "fileChange", "id": "a", "status": "completed", "changes": []}),
        None
    )]
    fn codex_items_do_not_expose_their_envelope(
        #[case] name: &str,
        #[case] item: Value,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(codex_target(name, Some(&item)), expected.map(str::to_owned));
    }
}
