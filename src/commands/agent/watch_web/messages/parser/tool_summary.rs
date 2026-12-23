use std::path::Path;

use chrono::{DateTime, Utc};

use super::super::{ChatItem, ToolFailure, ToolGroupItem, ToolOperation};

#[derive(Clone, Default)]
pub(in crate::commands::agent::watch_web::messages) struct ToolSummary {
    actions: usize,
    edited_files: Vec<String>,
    operations: Vec<ToolOperation>,
    group_items: Vec<ToolGroupItem>,
    /// Earliest call or thought time among the group items. A completion time
    /// would move the summary past what happened while a tool ran.
    timestamp: Option<DateTime<Utc>>,
}

impl ToolSummary {
    pub(super) fn record(
        &mut self,
        name: &str,
        input: Option<&serde_json::Value>,
        failed: bool,
        started_at: Option<DateTime<Utc>>,
    ) {
        self.record_failure(
            name,
            input,
            failed.then(|| failed_tool_result(None, None)),
            started_at,
        );
    }

    pub(super) fn record_failure(
        &mut self,
        name: &str,
        input: Option<&serde_json::Value>,
        failure: Option<ToolFailure>,
        started_at: Option<DateTime<Utc>>,
    ) {
        self.actions += 1;
        let operation = ToolOperation {
            tool: name.to_owned(),
            target: operation_target(name, input),
            failed: failure.is_some(),
            failure: failure.clone(),
        };
        self.push_group_item(
            ToolGroupItem::ToolUse {
                tool: operation.tool.clone(),
                target: operation.target.clone(),
                failed: operation.failed,
                failure: operation.failure.clone(),
            },
            started_at,
        );
        self.operations.push(operation);
        if matches!(name, "Edit" | "Write" | "MultiEdit" | "NotebookEdit")
            && let Some(path) = input
                .and_then(|value| value.get("file_path").or_else(|| value.get("path")))
                .and_then(serde_json::Value::as_str)
            && !self.edited_files.iter().any(|file| file == path)
        {
            self.edited_files.push(path.to_owned());
        }
    }

    pub(super) fn record_codex_action(
        &mut self,
        action: CodexToolSummaryRecord,
        record_timestamp: Option<DateTime<Utc>>,
    ) {
        self.actions += 1;
        self.push_group_item(
            ToolGroupItem::ToolUse {
                tool: action.operation.tool.clone(),
                target: action.operation.target.clone(),
                failed: action.operation.failed,
                failure: action.operation.failure.clone(),
            },
            action.started_at.or(record_timestamp),
        );
        self.operations.push(action.operation);
        self.record_codex_edited_files(action.edited_files);
    }

    pub(super) fn record_thinking(
        &mut self,
        text: String,
        duration_ms: Option<u64>,
        timestamp: Option<DateTime<Utc>>,
    ) {
        self.push_group_item(
            ToolGroupItem::Thinking {
                text,
                thinking_duration_ms: duration_ms,
            },
            timestamp,
        );
    }

    fn push_group_item(&mut self, item: ToolGroupItem, timestamp: Option<DateTime<Utc>>) {
        // Items arrive in result order, so a later one can carry an earlier call time.
        self.timestamp = self.timestamp.into_iter().chain(timestamp).min();
        self.group_items.push(item);
    }

    pub(super) fn take_pending_thinking(&mut self) -> Vec<ToolGroupItem> {
        let start = self
            .group_items
            .iter()
            .rposition(|item| matches!(item, ToolGroupItem::ToolUse { .. }))
            .map_or(0, |index| index + 1);
        // A thought taken out of an otherwise empty group must not time later items.
        if start == 0 {
            self.timestamp = None;
        }
        self.group_items.split_off(start)
    }

    pub(super) fn record_codex_edited_files(&mut self, paths: Vec<String>) {
        for path in paths {
            if !self.edited_files.contains(&path) {
                self.edited_files.push(path);
            }
        }
    }

    pub(super) fn flush_into(&mut self, items: &mut Vec<ChatItem>) {
        let timestamp = self.timestamp.map(|timestamp| timestamp.to_rfc3339());
        if self.actions == 0 {
            let group_items = std::mem::take(&mut self.group_items);
            let thought_count = group_items
                .iter()
                .filter(|item| matches!(item, ToolGroupItem::Thinking { .. }))
                .count();
            if thought_count > 0 {
                items.push(ChatItem::ToolSummaryWithThinking {
                    summary: format!("Thought ×{thought_count}"),
                    operations: Vec::new(),
                    items: group_items,
                    timestamp,
                });
            }
            *self = Self::default();
            return;
        }
        let thought_count = self
            .group_items
            .iter()
            .filter(|item| matches!(item, ToolGroupItem::Thinking { .. }))
            .count();
        let mut summary_parts = if thought_count > 0 {
            vec![format!("Thought ×{thought_count}")]
        } else {
            Vec::new()
        };
        if !self.edited_files.is_empty() {
            let files = self
                .edited_files
                .iter()
                .map(|path| {
                    Path::new(path)
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or(path)
                })
                .collect::<Vec<_>>()
                .join(", ");
            summary_parts.push(format!("Edit {files}"));
        }
        let mut tool_counts = Vec::<(&str, usize)>::new();
        for operation in &self.operations {
            if self.edited_files.is_empty() || !is_file_edit_tool(&operation.tool) {
                if let Some((_, count)) = tool_counts
                    .iter_mut()
                    .find(|(tool, _)| *tool == operation.tool.as_str())
                {
                    *count += 1;
                } else {
                    tool_counts.push((&operation.tool, 1));
                }
            }
        }
        summary_parts.extend(
            tool_counts
                .into_iter()
                .map(|(tool, count)| format!("{tool} ×{count}")),
        );
        let failed_count = self
            .operations
            .iter()
            .filter(|operation| operation.failed)
            .count();
        let separator = if thought_count > 0 { " · " } else { "  " };
        let summary = if failed_count == 0 {
            summary_parts.join(separator)
        } else {
            format!("{} · {failed_count} failed", summary_parts.join(separator))
        };
        let mut operations = std::mem::take(&mut self.operations);
        let group_items = std::mem::take(&mut self.group_items);
        let has_thoughts = group_items
            .iter()
            .any(|item| matches!(item, ToolGroupItem::Thinking { .. }));
        if has_thoughts {
            // The same calls are represented in both arrays for thought groups.
            // Keep result text in the rendered items only.
            for operation in &mut operations {
                operation.failure = None;
            }
            items.push(ChatItem::ToolSummaryWithThinking {
                summary,
                operations,
                items: group_items,
                timestamp,
            });
        } else {
            items.push(ChatItem::ToolSummary {
                summary,
                operations,
                timestamp,
            });
        }
        *self = Self::default();
    }
}

#[derive(Clone)]
pub(super) struct CodexToolSummaryRecord {
    operation: ToolOperation,
    edited_files: Vec<String>,
    /// Set when the action is reported by a record later than its call.
    started_at: Option<DateTime<Utc>>,
}

impl CodexToolSummaryRecord {
    pub(super) fn with_started_at(mut self, started_at: Option<DateTime<Utc>>) -> Self {
        self.started_at = started_at;
        self
    }
}

pub(super) fn codex_tool_summary_record(
    name: &str,
    detail: Option<&serde_json::Value>,
    failure: Option<ToolFailure>,
) -> CodexToolSummaryRecord {
    let tool = if matches!(name, "McpToolCall" | "mcpToolCall") {
        detail
            .and_then(|value| value.get("tool").or_else(|| value.get("name")))
            .and_then(serde_json::Value::as_str)
            .unwrap_or(name)
    } else {
        name
    };
    CodexToolSummaryRecord {
        operation: ToolOperation {
            tool: tool.to_owned(),
            target: operation_target(tool, detail),
            failed: failure.is_some(),
            failure,
        },
        edited_files: codex_edited_file_paths(name, detail),
        started_at: None,
    }
}

pub(super) fn failed_tool_result(output: Option<&str>, exit_code: Option<i64>) -> ToolFailure {
    let output = output.filter(|text| !text.trim().is_empty());
    let exit_code = exit_code.or_else(|| output.and_then(output_exit_code));
    let timed_out = output.and_then(timeout_reason);
    let title = exit_code
        .map(|code| format!("Exit {code}"))
        .or_else(|| timed_out.is_some().then(|| "Timed out".to_owned()))
        .unwrap_or_else(|| "Failed".to_owned());
    let reason = timed_out
        .clone()
        .or_else(|| output.and_then(tool_use_error_reason))
        .or_else(|| output.and_then(script_error_reason).map(str::to_owned))
        .or_else(|| output.and_then(first_error_line).map(str::to_owned))
        .or_else(|| output.and_then(last_non_empty_line).map(str::to_owned));
    ToolFailure::Failed {
        title,
        reason,
        output: output.map(str::to_owned),
    }
}

fn output_exit_code(output: &str) -> Option<i64> {
    let first_line = first_non_empty_line(output)?;
    strip_prefix_ci(first_line, "Exit code ")?.parse().ok()
}

pub(super) fn denied_tool_result(kind: Option<&str>, output: Option<&str>) -> ToolFailure {
    let output = output.filter(|text| !text.trim().is_empty());
    let title = match kind {
        Some("permission-rule")
            if output.is_some_and(|text| {
                text.to_ascii_lowercase()
                    .contains("rejected from watch-web")
            }) =>
        {
            "Denied by you"
        }
        Some("permission-rule") => "Denied by hook",
        Some("automode-blocked" | "automode-unavailable") => "Denied by auto mode",
        Some("user-rejected") => "Denied by you",
        None => denial_title_from_output(output).unwrap_or("Denied"),
        _ => "Denied",
    };
    let reason = match kind {
        Some("permission-rule") => output.and_then(|text| after_ci(text, "hook error: ")),
        Some("automode-blocked") => output.and_then(|text| {
            after_ci(text, "Reason: ").map(|reason| {
                reason
                    .split(" If you have other tasks")
                    .next()
                    .unwrap_or(reason)
            })
        }),
        Some("automode-unavailable") => output.and_then(first_non_empty_line),
        Some("user-rejected") => output.and_then(|text| after_ci(text, "the user said:")),
        None => output.and_then(denial_reason_from_output),
        _ => output.and_then(first_non_empty_line),
    }
    .and_then(first_non_empty_line)
    .map(str::to_owned);
    ToolFailure::Denied {
        title: title.to_owned(),
        reason,
    }
}

fn denial_title_from_output(output: Option<&str>) -> Option<&'static str> {
    let output = output?.to_ascii_lowercase();
    if output.contains("pretooluse hook") || output.contains("hook error:") {
        Some("Denied by hook")
    } else if output.contains("rejected by user")
        || output.contains("the user doesn't want to proceed")
        || output.contains("rejected from watch-web")
    {
        Some("Denied by you")
    } else {
        None
    }
}

fn denial_reason_from_output(output: &str) -> Option<&str> {
    if let Some(reason) = after_ci(output, "hook error: ") {
        return Some(reason);
    }
    if let Some(reason) = after_ci(output, "PreToolUse hook: ") {
        return Some(trim_codex_denial_suffix(reason));
    }
    if let Some(reason) = after_ci(output, "the user said:") {
        return Some(reason);
    }
    let first_line = first_non_empty_line(output)?;
    if let Some(reason) = script_error_reason(output) {
        return Some(reason);
    }
    Some(first_line)
}

fn script_error_reason(output: &str) -> Option<&str> {
    let error = after_ci(output, "Script error:")?;
    first_non_empty_line(error)
}

fn trim_codex_denial_suffix(reason: &str) -> &str {
    [". Command: ", ". Tool: "]
        .into_iter()
        .filter_map(|separator| reason.find(separator))
        .min()
        .map_or(reason, |index| &reason[..index])
}

fn timeout_reason(output: &str) -> Option<String> {
    let line = first_non_empty_line(output)?;
    let reason = strip_prefix_ci(line, "Command timed out after ")?;
    Some(format!("after {reason}"))
}

fn tool_use_error_reason(output: &str) -> Option<&str> {
    let start = output.find("<tool_use_error>")? + "<tool_use_error>".len();
    let end = output[start..].find("</tool_use_error>")? + start;
    let inner = &output[start..end];
    first_non_empty_line(inner)
}

fn first_error_line(output: &str) -> Option<&str> {
    output.lines().map(str::trim).find(|line| {
        let lower = line.to_ascii_lowercase();
        !line.is_empty()
            && !lower.contains("0 failed")
            && ["error", "failed", "fatal", "panic"]
                .iter()
                .any(|word| lower.contains(word))
    })
}

fn first_non_empty_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|line| !line.is_empty())
}

fn last_non_empty_line(text: &str) -> Option<&str> {
    text.lines()
        .map(str::trim)
        .rev()
        .find(|line| !line.is_empty())
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.get(..prefix.len())
        .filter(|start| start.eq_ignore_ascii_case(prefix))
        .map(|_| text[prefix.len()..].trim_start())
}

fn after_ci<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    let lower = text.to_ascii_lowercase();
    let start = lower.find(&marker.to_ascii_lowercase())? + marker.len();
    Some(text[start..].trim())
}

pub(super) fn codex_edited_file_paths(
    name: &str,
    detail: Option<&serde_json::Value>,
) -> Vec<String> {
    let Some(detail) = detail.filter(|_| {
        matches!(
            name,
            "apply_patch" | "write_file" | "edit_file" | "FileChange" | "fileChange"
        )
    }) else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    if let Some(path) = detail
        .get("file_path")
        .or_else(|| detail.get("path"))
        .and_then(serde_json::Value::as_str)
    {
        paths.push(path.to_owned());
    }
    if let Some(changes) = detail.get("changes") {
        match changes {
            serde_json::Value::Object(changes) => {
                paths.extend(changes.keys().cloned());
            }
            serde_json::Value::Array(changes) => {
                paths.extend(
                    changes
                        .iter()
                        .filter_map(|change| change.get("path").and_then(serde_json::Value::as_str))
                        .map(str::to_owned),
                );
            }
            _ => {}
        }
    }
    let mut unique = Vec::with_capacity(paths.len());
    for path in paths {
        if !unique.contains(&path) {
            unique.push(path);
        }
    }
    unique
}

fn is_file_edit_tool(name: &str) -> bool {
    matches!(
        name,
        "Edit"
            | "Write"
            | "MultiEdit"
            | "NotebookEdit"
            | "apply_patch"
            | "write_file"
            | "edit_file"
            | "FileChange"
            | "fileChange"
    )
}

pub(super) fn operation_target(name: &str, detail: Option<&serde_json::Value>) -> Option<String> {
    let nested_detail = detail.and_then(|value| {
        value
            .get("arguments")
            .or_else(|| value.get("input"))
            .or_else(|| value.get("parameters"))
    });
    if let Some(target) = tool_target(name, detail).or_else(|| tool_target(name, nested_detail)) {
        return Some(target);
    }
    if matches!(name, "exec" | "shell" | "CommandExecution")
        && let Some(target) = detail.and_then(serde_json::Value::as_str)
    {
        return Some(target.to_owned());
    }

    let paths = detail
        .and_then(|value| value.get("changes"))
        .map(|changes| match changes {
            serde_json::Value::Object(changes) => changes.keys().cloned().collect::<Vec<_>>(),
            serde_json::Value::Array(changes) => changes
                .iter()
                .filter_map(|change| {
                    change
                        .get("path")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned)
                })
                .collect(),
            _ => Vec::new(),
        })?;
    if paths.is_empty() {
        return None;
    }
    Some(paths.join(", "))
}

pub(super) fn tool_target(name: &str, input: Option<&serde_json::Value>) -> Option<String> {
    let input = input?;
    if matches!(name, "Agent" | "Task") {
        let subagent_type = input
            .get("subagent_type")
            .and_then(serde_json::Value::as_str);
        let description = input.get("description").and_then(serde_json::Value::as_str);
        return match (subagent_type, description) {
            (Some(subagent_type), Some(description)) => {
                Some(format!("{subagent_type} · {description}"))
            }
            (Some(subagent_type), None) => Some(subagent_type.to_owned()),
            (None, Some(description)) => Some(description.to_owned()),
            (None, None) => None,
        };
    }
    let target = ["command", "file_path", "path", "pattern", "url", "query"]
        .into_iter()
        .find_map(|key| input.get(key).and_then(serde_json::Value::as_str))?;
    Some(target.to_owned())
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use indoc::indoc;
    use rstest::rstest;
    use serde_json::json;

    use super::{ToolSummary, denied_tool_result, failed_tool_result, operation_target};
    use crate::commands::agent::watch_web::messages::{
        ChatItem, ToolFailure, ToolGroupItem, ToolOperation,
    };

    fn time(value: &str) -> DateTime<Utc> {
        value.parse().unwrap()
    }

    #[rstest]
    #[case::earliest_recorded_first(
        Some("2026-06-01T12:00:00Z"),
        Some("2026-06-01T12:05:00Z"),
        Some("2026-06-01T12:00:00+00:00")
    )]
    #[case::earliest_recorded_last(
        Some("2026-06-01T12:05:00Z"),
        Some("2026-06-01T12:00:00Z"),
        Some("2026-06-01T12:00:00+00:00")
    )]
    #[case::untimed_tool_is_skipped(
        None,
        Some("2026-06-01T12:05:00Z"),
        Some("2026-06-01T12:05:00+00:00")
    )]
    #[case::no_timed_tool(None, None, None)]
    fn summary_takes_the_earliest_time_of_its_tools(
        #[case] first: Option<&str>,
        #[case] second: Option<&str>,
        #[case] expected: Option<&str>,
    ) {
        let mut summary = ToolSummary::default();
        summary.record("Read", None, false, first.map(time));
        summary.record("Grep", None, false, second.map(time));
        let mut items = Vec::new();

        summary.flush_into(&mut items);

        assert_eq!(
            items,
            vec![ChatItem::ToolSummary {
                summary: "Read ×1  Grep ×1".to_string(),
                operations: vec![
                    ToolOperation {
                        tool: "Read".to_string(),
                        target: None,
                        failed: false,
                        failure: None,
                    },
                    ToolOperation {
                        tool: "Grep".to_string(),
                        target: None,
                        failed: false,
                        failure: None,
                    },
                ],
                timestamp: expected.map(str::to_string),
            }]
        );
    }

    #[test]
    fn taken_thoughts_do_not_time_later_tools() {
        let mut summary = ToolSummary::default();
        summary.record_thinking(
            "Review the fixture.".to_string(),
            None,
            Some(time("2026-06-01T12:00:00Z")),
        );
        summary.take_pending_thinking();
        summary.record("Read", None, false, Some(time("2026-06-01T12:05:00Z")));
        let mut items = Vec::new();

        summary.flush_into(&mut items);

        assert_eq!(
            items,
            vec![ChatItem::ToolSummary {
                summary: "Read ×1".to_string(),
                operations: vec![ToolOperation {
                    tool: "Read".to_string(),
                    target: None,
                    failed: false,
                    failure: None,
                }],
                timestamp: Some("2026-06-01T12:05:00+00:00".to_string()),
            }]
        );
    }

    #[test]
    fn taking_trailing_thoughts_keeps_the_time_of_completed_tools() {
        let mut summary = ToolSummary::default();
        summary.record("Read", None, false, Some(time("2026-06-01T12:00:00Z")));
        summary.record_thinking(
            "Review the fixture.".to_string(),
            None,
            Some(time("2026-06-01T12:05:00Z")),
        );
        summary.take_pending_thinking();
        let mut items = Vec::new();

        summary.flush_into(&mut items);

        assert_eq!(
            items,
            vec![ChatItem::ToolSummary {
                summary: "Read ×1".to_string(),
                operations: vec![ToolOperation {
                    tool: "Read".to_string(),
                    target: None,
                    failed: false,
                    failure: None,
                }],
                timestamp: Some("2026-06-01T12:00:00+00:00".to_string()),
            }]
        );
    }

    #[rstest]
    #[case::singular(1, "Read ×1")]
    #[case::plural(2, "Read ×2")]
    fn summary_groups_repeated_tool_calls_by_count(#[case] count: usize, #[case] expected: &str) {
        let mut summary = ToolSummary::default();
        for _ in 0..count {
            summary.record("Read", None, false, None);
        }
        let mut items = Vec::new();

        summary.flush_into(&mut items);

        assert_eq!(
            items,
            vec![ChatItem::ToolSummary {
                summary: expected.to_string(),
                operations: (0..count)
                    .map(|_| ToolOperation {
                        tool: "Read".to_string(),
                        target: None,
                        failed: false,
                        failure: None,
                    })
                    .collect(),
                timestamp: None,
            }]
        );
    }

    #[test]
    fn summarizes_edited_files_tool_counts_and_failed_calls() {
        let mut summary = ToolSummary::default();
        summary.record(
            "Edit",
            Some(&json!({"file_path": "src/queue.rs"})),
            false,
            None,
        );
        summary.record(
            "Edit",
            Some(&json!({"file_path": "src/mod.rs"})),
            false,
            None,
        );
        for _ in 0..3 {
            summary.record("Read", None, false, None);
        }
        summary.record("Grep", None, false, None);
        summary.record("Bash", None, true, None);
        let mut items = Vec::new();

        summary.flush_into(&mut items);

        assert_eq!(
            items,
            vec![ChatItem::ToolSummary {
                summary: "Edit queue.rs, mod.rs  Read ×3  Grep ×1  Bash ×1 · 1 failed".to_string(),
                operations: vec![
                    ToolOperation {
                        tool: "Edit".to_string(),
                        target: Some("src/queue.rs".to_string()),
                        failed: false,
                        failure: None,
                    },
                    ToolOperation {
                        tool: "Edit".to_string(),
                        target: Some("src/mod.rs".to_string()),
                        failed: false,
                        failure: None,
                    },
                    ToolOperation {
                        tool: "Read".to_string(),
                        target: None,
                        failed: false,
                        failure: None,
                    },
                    ToolOperation {
                        tool: "Read".to_string(),
                        target: None,
                        failed: false,
                        failure: None,
                    },
                    ToolOperation {
                        tool: "Read".to_string(),
                        target: None,
                        failed: false,
                        failure: None,
                    },
                    ToolOperation {
                        tool: "Grep".to_string(),
                        target: None,
                        failed: false,
                        failure: None,
                    },
                    ToolOperation {
                        tool: "Bash".to_string(),
                        target: None,
                        failed: true,
                        failure: Some(super::failed_tool_result(None, None)),
                    },
                ],
                timestamp: None,
            }]
        );
    }

    #[test]
    fn tool_failure_count_uses_operation_flags_instead_of_command_text() {
        let mut summary = ToolSummary::default();
        summary.record(
            "Bash",
            Some(&json!({"command": "printf 'failed'"})),
            false,
            None,
        );
        let mut items = Vec::new();

        summary.flush_into(&mut items);

        assert_eq!(
            items,
            vec![ChatItem::ToolSummary {
                summary: "Bash ×1".to_string(),
                operations: vec![ToolOperation {
                    tool: "Bash".to_string(),
                    target: Some("printf 'failed'".to_string()),
                    failed: false,
                    failure: None,
                }],
                timestamp: None,
            }],
        );
    }

    #[rstest]
    #[case::exit_code(
        Some("Exit code 3\nfixture command failed"),
        None,
        ToolFailure::Failed {
            title: "Exit 3".to_string(),
            reason: Some("fixture command failed".to_string()),
            output: Some("Exit code 3\nfixture command failed".to_string()),
        }
    )]
    #[case::timeout(
        Some("Command timed out after 30 seconds\nwaiting for fixture"),
        None,
        ToolFailure::Failed {
            title: "Timed out".to_string(),
            reason: Some("after 30 seconds".to_string()),
            output: Some("Command timed out after 30 seconds\nwaiting for fixture".to_string()),
        }
    )]
    #[case::tool_use_error(
        Some(indoc! {r#"
            <tool_use_error>fixture permission error
            additional detail</tool_use_error>
        "#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("fixture permission error".to_string()),
            output: Some(indoc! {r#"
                <tool_use_error>fixture permission error
                additional detail</tool_use_error>
            "#}.to_string()),
        }
    )]
    #[case::skip_zero_failure_count_and_use_last_line(
        Some(indoc!("\
            0 failed, 2 passed
            fixture completed with notes
        ")),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("fixture completed with notes".to_string()),
            output: Some(indoc! {r#"
                0 failed, 2 passed
                fixture completed with notes
            "#}.to_string()),
        }
    )]
    fn parses_failure_title_reason_and_output(
        #[case] output: Option<&str>,
        #[case] exit_code: Option<i64>,
        #[case] expected: ToolFailure,
    ) {
        assert_eq!(failed_tool_result(output, exit_code), expected);
    }

    #[rstest]
    #[case::hook(
        Some("permission-rule"),
        Some("PreToolUse:Bash hook error: fixture rule denied the command"),
        ToolFailure::Denied {
            title: "Denied by hook".to_string(),
            reason: Some("fixture rule denied the command".to_string()),
        }
    )]
    #[case::auto_mode(
        Some("automode-blocked"),
        Some("Permission was denied. Reason: fixture policy blocked the command. If you have other tasks, continue."),
        ToolFailure::Denied {
            title: "Denied by auto mode".to_string(),
            reason: Some("fixture policy blocked the command.".to_string()),
        }
    )]
    #[case::user(
        Some("user-rejected"),
        Some(indoc! {r#"
            The user doesn't want to proceed. To tell you how to proceed, the user said:
            Please inspect the fixture first.
        "#}),
        ToolFailure::Denied {
            title: "Denied by you".to_string(),
            reason: Some("Please inspect the fixture first.".to_string()),
        }
    )]
    #[case::codex_hook(
        None,
        Some(indoc! {r#"
            Script failed
            Script error:
            Command blocked by PreToolUse hook: fixture policy denied it. Command: echo fixture
        "#}),
        ToolFailure::Denied {
            title: "Denied by hook".to_string(),
            reason: Some("fixture policy denied it".to_string()),
        }
    )]
    fn parses_denial_title_and_first_reason_line(
        #[case] kind: Option<&str>,
        #[case] output: Option<&str>,
        #[case] expected: ToolFailure,
    ) {
        assert_eq!(denied_tool_result(kind, output), expected);
    }

    #[test]
    fn groups_standalone_thoughts_as_a_collapsible_tool_summary() {
        let mut summary = ToolSummary::default();
        summary.record_thinking(
            "Review the first fixture.".to_string(),
            None,
            Some(time("2026-06-01T12:00:00Z")),
        );
        summary.record_thinking(
            "Review the second fixture.".to_string(),
            None,
            Some(time("2026-06-01T12:05:00Z")),
        );
        let mut items = Vec::new();

        summary.flush_into(&mut items);

        assert_eq!(
            items,
            vec![ChatItem::ToolSummaryWithThinking {
                summary: "Thought ×2".to_string(),
                operations: Vec::new(),
                items: vec![
                    ToolGroupItem::Thinking {
                        text: "Review the first fixture.".to_string(),
                        thinking_duration_ms: None,
                    },
                    ToolGroupItem::Thinking {
                        text: "Review the second fixture.".to_string(),
                        thinking_duration_ms: None,
                    },
                ],
                timestamp: Some("2026-06-01T12:00:00+00:00".to_string()),
            }],
        );
    }

    #[test]
    fn puts_thought_count_before_grouped_tool_activity() {
        let mut summary = ToolSummary::default();
        summary.record_thinking("Review the fictional request.".to_string(), None, None);
        summary.record("Read", None, false, None);
        let mut items = Vec::new();

        summary.flush_into(&mut items);

        assert_eq!(
            items,
            vec![ChatItem::ToolSummaryWithThinking {
                summary: "Thought ×1 · Read ×1".to_string(),
                operations: vec![ToolOperation {
                    tool: "Read".to_string(),
                    target: None,
                    failed: false,
                    failure: None,
                }],
                items: vec![
                    ToolGroupItem::Thinking {
                        text: "Review the fictional request.".to_string(),
                        thinking_duration_ms: None,
                    },
                    ToolGroupItem::ToolUse {
                        tool: "Read".to_string(),
                        target: None,
                        failed: false,
                        failure: None,
                    },
                ],
                timestamp: None,
            }],
        );
    }

    #[test]
    fn keeps_failure_output_once_in_thought_group_items() {
        let failure = ToolFailure::Failed {
            title: "Exit 3".to_string(),
            reason: Some("fixture command failed".to_string()),
            output: Some("Exit code 3\nfixture command failed".to_string()),
        };
        let mut summary = ToolSummary::default();
        summary.record_thinking("Review the fixture.".to_string(), None, None);
        summary.record_failure(
            "Bash",
            Some(&json!({"command": "echo fixture"})),
            Some(failure.clone()),
            None,
        );
        let mut items = Vec::new();

        summary.flush_into(&mut items);

        assert_eq!(
            items,
            vec![ChatItem::ToolSummaryWithThinking {
                summary: "Thought ×1 · Bash ×1 · 1 failed".to_string(),
                operations: vec![ToolOperation {
                    tool: "Bash".to_string(),
                    target: Some("echo fixture".to_string()),
                    failed: true,
                    failure: None,
                }],
                items: vec![
                    ToolGroupItem::Thinking {
                        text: "Review the fixture.".to_string(),
                        thinking_duration_ms: None,
                    },
                    ToolGroupItem::ToolUse {
                        tool: "Bash".to_string(),
                        target: Some("echo fixture".to_string()),
                        failed: true,
                        failure: Some(failure),
                    },
                ],
                timestamp: None,
            }],
        );
    }

    #[test]
    fn tool_targets_preserve_their_full_length() {
        let target = "x".repeat(241);
        let command_input = json!({
            "command": target,
            "description": "Run the tests",
        });
        let raw_command = serde_json::Value::String(target.clone());
        let paths = (0..40)
            .map(|index| {
                (
                    format!("file-{index:02}-long-path.rs"),
                    serde_json::Value::Null,
                )
            })
            .collect::<serde_json::Map<_, _>>();
        let expected_paths = paths.keys().cloned().collect::<Vec<_>>().join(", ");
        let changed_paths = json!({ "changes": paths });

        assert_eq!(
            vec![
                operation_target("Bash", Some(&command_input)),
                operation_target("exec", Some(&raw_command)),
                operation_target("FileChange", Some(&changed_paths)),
            ],
            vec![Some(target.clone()), Some(target), Some(expected_paths)],
        );
    }
}
