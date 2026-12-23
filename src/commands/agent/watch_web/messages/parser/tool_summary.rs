use std::path::Path;

use chrono::{DateTime, Utc};

mod failure;
pub(super) use failure::{
    denial_title_from_output, denied_tool_result, failed_tool_result, last_script_error_body,
};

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
    #[cfg(test)]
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

    use super::{ToolSummary, operation_target};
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
        let output = indoc! {"\
            Exit code 3
            fixture command failed"};
        let failure = ToolFailure::Failed {
            title: "Exit 3".to_string(),
            reason: Some("fixture command failed".to_string()),
            output: Some(output.to_string()),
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
