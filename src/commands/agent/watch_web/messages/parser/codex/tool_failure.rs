use serde_json::Value;

use super::super::super::ToolFailure;
use super::super::tool_summary::{
    denial_title_from_output, denied_tool_result, failed_tool_result,
};

pub(super) fn codex_tool_failure(result: &Value) -> Option<ToolFailure> {
    let output = codex_tool_output(result);
    if output
        .as_deref()
        .is_some_and(|output| first_output_line(output).starts_with("Script completed"))
    {
        return None;
    }
    let values = [Some(result), result.get("output")];
    let status = values
        .into_iter()
        .flatten()
        .find_map(|value| value.get("status").and_then(Value::as_str));
    let script_failed = output
        .as_deref()
        .is_some_and(|output| first_output_line(output).starts_with("Script failed"));
    let failed = script_failed
        || values.into_iter().flatten().any(|value| {
            ["is_error", "isError", "failed"]
                .into_iter()
                .any(|key| value.get(key).and_then(Value::as_bool) == Some(true))
                || value
                    .get("exit_code")
                    .and_then(Value::as_i64)
                    .is_some_and(|exit_code| exit_code != 0)
                || value
                    .get("status")
                    .and_then(Value::as_str)
                    .is_some_and(|status| {
                        matches!(status, "failed" | "error" | "aborted" | "declined")
                    })
        });
    if !failed {
        return None;
    }
    let script_error = output.as_deref().and_then(last_script_error_body);
    let denial_output = script_error.or(output.as_deref());
    let denied = status == Some("declined")
        || (script_failed && denial_title_from_output(denial_output).is_some());
    Some(if denied {
        denied_tool_result(None, denial_output)
    } else {
        let exit_code = values
            .into_iter()
            .flatten()
            .find_map(|value| value.get("exit_code").and_then(Value::as_i64));
        failed_tool_result(output.as_deref(), exit_code)
    })
}

fn last_script_error_body(output: &str) -> Option<&str> {
    let lower = output.to_ascii_lowercase();
    let marker = "script error:";
    let start = lower.rfind(marker)? + marker.len();
    Some(&output[start..])
}

fn codex_tool_output(result: &Value) -> Option<String> {
    for candidate in [
        result.get("output"),
        result.get("aggregated_output"),
        result.get("content"),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(text) = candidate.as_str() {
            return Some(text.to_owned());
        }
        let text_value = candidate.get("text").unwrap_or(candidate);
        if let Some(text) = text_value.as_str() {
            return Some(text.to_owned());
        }
        if let Some(items) = text_value.as_array() {
            let text = items
                .iter()
                .filter_map(|item| {
                    item.as_str()
                        .or_else(|| item.get("text").and_then(Value::as_str))
                })
                .collect::<Vec<_>>()
                .join("\n");
            if !text.is_empty() {
                return Some(text);
            }
        }
    }
    None
}

fn first_output_line(output: &str) -> &str {
    output.lines().next().unwrap_or_default().trim()
}
