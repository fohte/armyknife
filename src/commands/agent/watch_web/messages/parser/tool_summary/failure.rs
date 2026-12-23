use crate::commands::agent::watch_web::messages::ToolFailure;

pub(in crate::commands::agent::watch_web::messages::parser) fn failed_tool_result(
    output: Option<&str>,
    exit_code: Option<i64>,
) -> ToolFailure {
    let raw_output = output.filter(|text| !text.trim().is_empty());
    let exit_code = exit_code.or_else(|| raw_output.and_then(output_exit_code));
    let output = raw_output.and_then(clean_failure_output);
    let timed_out = output.as_deref().and_then(timeout_reason);
    let title = timed_out
        .as_ref()
        .map(|_| "Timed out".to_owned())
        .or_else(|| exit_code.map(|code| format!("Exit {code}")))
        .unwrap_or_else(|| "Failed".to_owned());
    let reason = timed_out
        .or_else(|| {
            raw_output
                .and_then(tool_use_error_reason)
                .map(str::to_owned)
        })
        .or_else(|| raw_output.and_then(script_error_reason).map(str::to_owned))
        .or_else(|| {
            output
                .as_deref()
                .and_then(first_error_line)
                .map(str::to_owned)
        })
        .or_else(|| {
            output
                .as_deref()
                .and_then(last_non_empty_line)
                .map(str::to_owned)
        });
    ToolFailure::Failed {
        title,
        reason,
        output,
    }
}

fn output_exit_code(output: &str) -> Option<i64> {
    let first_line = first_non_empty_line(output)?;
    strip_prefix_ci(first_line, "Exit code ")?.parse().ok()
}

pub(in crate::commands::agent::watch_web::messages::parser) fn denied_tool_result(
    kind: Option<&str>,
    output: Option<&str>,
) -> ToolFailure {
    let output = output.filter(|text| !text.trim().is_empty());
    let (title, reason) = match kind.filter(|kind| kind.starts_with("automode-")) {
        Some(kind) => (
            "Denied by auto mode",
            output.and_then(|text| {
                if kind == "automode-blocked" {
                    after_ci(text, "Reason: ").map(|reason| {
                        reason
                            .split(" If you have other tasks")
                            .next()
                            .unwrap_or(reason)
                    })
                } else {
                    first_non_empty_line(text)
                }
            }),
        ),
        None => (
            denial_title_from_output(output).unwrap_or("Denied"),
            output.and_then(denial_reason_from_output),
        ),
    };
    let reason = reason.and_then(first_non_empty_line).map(str::to_owned);
    ToolFailure::Denied {
        title: title.to_owned(),
        reason,
    }
}

pub(in crate::commands::agent::watch_web::messages::parser) fn denial_title_from_output(
    output: Option<&str>,
) -> Option<&'static str> {
    let output = output?.to_ascii_lowercase();
    let cause = output.split("the user said:").next().unwrap_or(&output);
    if cause.contains("pretooluse hook: ") || cause.contains("hook error: ") {
        Some("Denied by hook")
    } else if cause.contains("rejected by user")
        || cause.contains("the user doesn't want to proceed")
        || cause.contains("rejected from watch-web")
    {
        Some("Denied by you")
    } else {
        None
    }
}

fn denial_reason_from_output(output: &str) -> Option<&str> {
    match denial_title_from_output(Some(output)) {
        Some("Denied by you") => after_ci(output, "the user said:"),
        Some("Denied by hook") => {
            if let Some(reason) = after_ci(output, "hook error: ") {
                Some(reason)
            } else {
                after_ci(output, "PreToolUse hook: ").map(trim_codex_denial_suffix)
            }
        }
        _ => first_non_empty_line(output),
    }
}

fn script_error_reason(output: &str) -> Option<&str> {
    last_script_error_body(output).and_then(first_non_empty_line)
}

pub(in crate::commands::agent::watch_web::messages::parser) fn last_script_error_body(
    output: &str,
) -> Option<&str> {
    let lower = output.to_ascii_lowercase();
    let marker = "script error:";
    let start = lower.rfind(marker)? + marker.len();
    Some(&output[start..])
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

fn clean_failure_output(output: &str) -> Option<String> {
    let output = output.trim();
    let (first_line, remaining) = output.split_once('\n').unwrap_or((output, ""));
    let output = if output_exit_code(first_line).is_some() {
        remaining
    } else {
        output
    };
    let output = output
        .replace("<tool_use_error>", "")
        .replace("</tool_use_error>", "");
    let output = output.trim();
    (!output.is_empty()).then(|| output.to_owned())
}

fn first_error_line(output: &str) -> Option<&str> {
    output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && has_error_term(&error_words(line)))
}

struct ErrorWord<'a> {
    text: &'a str,
    separator_before: &'a str,
}

fn error_words(line: &str) -> Vec<ErrorWord<'_>> {
    let mut words = Vec::new();
    let mut word_start = None;
    let mut previous_end = 0;

    for (index, character) in line.char_indices() {
        let is_double_colon = character == ':'
            && (line[index..].starts_with("::")
                || (index > 0 && line.as_bytes()[index - 1] == b':'));
        let is_separator = character.is_whitespace()
            || (character == ':' && !is_double_colon)
            || matches!(
                character,
                ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '!' | '?' | '"' | '\'' | '`' | '='
            );
        if is_separator {
            if let Some(start) = word_start.take() {
                words.push(ErrorWord {
                    text: line[start..index].trim_matches('.'),
                    separator_before: &line[previous_end..start],
                });
                previous_end = index;
            }
        } else if word_start.is_none() {
            word_start = Some(index);
        }
    }

    if let Some(start) = word_start {
        words.push(ErrorWord {
            text: line[start..].trim_matches('.'),
            separator_before: &line[previous_end..start],
        });
    }

    words
}

fn has_error_term(words: &[ErrorWord<'_>]) -> bool {
    words.iter().enumerate().any(|(index, word)| {
        let lower = word.text.to_ascii_lowercase();
        let is_count_term = matches!(lower.as_str(), "failed" | "error" | "errors");
        let is_zero_count = is_count_term
            && ((index > 0
                && words[index - 1].text == "0"
                && word.separator_before.chars().all(char::is_whitespace))
                || (index + 1 < words.len()
                    && words[index + 1].text == "0"
                    && matches!(
                        words[index + 1]
                            .separator_before
                            .trim_matches(|character: char| {
                                character.is_whitespace() || matches!(character, '\"' | '\'' | '`')
                            }),
                        ":" | "="
                    )));
        !is_zero_count
            && (matches!(
                lower.as_str(),
                "error" | "errors" | "failed" | "fatal" | "panic" | "panicked"
            ) || word.text.ends_with("Error"))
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

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::rstest;

    use super::{denied_tool_result, failed_tool_result};
    use crate::commands::agent::watch_web::messages::ToolFailure;

    #[rstest]
    #[case::exit_code(
        Some(indoc! {r#"Exit code 3
            fixture command failed"#}),
        None,
        ToolFailure::Failed {
            title: "Exit 3".to_string(),
            reason: Some("fixture command failed".to_string()),
            output: Some("fixture command failed".to_string()),
        }
    )]
    #[case::exit_code_only(
        Some("Exit code 1"),
        None,
        ToolFailure::Failed {
            title: "Exit 1".to_string(),
            reason: None,
            output: None,
        }
    )]
    #[case::timeout(
        Some(indoc! {r#"Command timed out after 30 seconds
            waiting for fixture"#}),
        None,
        ToolFailure::Failed {
            title: "Timed out".to_string(),
            reason: Some("after 30 seconds".to_string()),
            output: Some(indoc! {r#"Command timed out after 30 seconds
                waiting for fixture"#}.trim_end().to_string()),
        }
    )]
    #[case::timeout_precedes_exit_code(
        Some("Command timed out after 30 seconds"),
        Some(9),
        ToolFailure::Failed {
            title: "Timed out".to_string(),
            reason: Some("after 30 seconds".to_string()),
            output: Some("Command timed out after 30 seconds".to_string()),
        }
    )]
    #[case::timeout_after_exit_code(
        Some(indoc! {r#"Exit code 143
            Command timed out after 2m"#}),
        None,
        ToolFailure::Failed {
            title: "Timed out".to_string(),
            reason: Some("after 2m".to_string()),
            output: Some("Command timed out after 2m".to_string()),
        }
    )]
    #[case::tool_use_error(
        Some(indoc! {r#"<tool_use_error>fixture permission error
            additional detail</tool_use_error>"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("fixture permission error".to_string()),
            output: Some(indoc! {r#"fixture permission error
                additional detail"#}.trim_end().to_string()),
        }
    )]
    #[case::error_line_precedes_a_later_note(
        Some(indoc! {r#"compiling fixture
            error: fixture build broke
            see log for details"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("error: fixture build broke".to_string()),
            output: Some(indoc! {r#"compiling fixture
                error: fixture build broke
                see log for details"#}.to_string()),
        }
    )]
    #[case::zero_failure_count_is_skipped(
        Some(indoc! {r#"0 failed, 2 passed
            fixture completed with notes"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("fixture completed with notes".to_string()),
            output: Some(indoc! {r#"0 failed, 2 passed
                fixture completed with notes"#}.to_string()),
        }
    )]
    #[case::ten_failures_is_not_a_zero_count(
        Some(indoc! {r#"10 failed
            fixture summary"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("10 failed".to_string()),
            output: Some(indoc! {r#"10 failed
                fixture summary"#}.to_string()),
        }
    )]
    #[case::syntax_error_name_is_detected(
        Some("SyntaxError: invalid fixture"),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("SyntaxError: invalid fixture".to_string()),
            output: Some("SyntaxError: invalid fixture".to_string()),
        }
    )]
    #[case::error_substrings_are_ignored(
        Some(indoc! {r#"thiserror src/error.rs no-error last_error reports_last_error
            fixture completed"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("fixture completed".to_string()),
            output: Some(indoc! {r#"thiserror src/error.rs no-error last_error reports_last_error
                fixture completed"#}.trim_end().to_string()),
        }
    )]
    #[case::zero_error_counts_are_ignored(
        Some(indoc! {r#"0 errors, 0 failed, errors: 0
            fixture completed"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("fixture completed".to_string()),
            output: Some(indoc! {r#"0 errors, 0 failed, errors: 0
                fixture completed"#}.trim_end().to_string()),
        }
    )]
    #[case::zero_failed_colon_count_is_ignored(
        Some(indoc! {r#"failed: 0
            fixture completed"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("fixture completed".to_string()),
            output: Some(indoc! {r#"failed: 0
                fixture completed"#}.trim_end().to_string()),
        }
    )]
    #[case::zero_failed_equals_count_is_ignored(
        Some(indoc! {r#"failed=0
            fixture completed"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("fixture completed".to_string()),
            output: Some(indoc! {r#"failed=0
                fixture completed"#}.trim_end().to_string()),
        }
    )]
    #[case::quoted_zero_failed_count_is_ignored(
        Some(indoc! {r#"{"passed": 3, "failed": 0}
            fixture connection refused"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("fixture connection refused".to_string()),
            output: Some(indoc! {r#"{"passed": 3, "failed": 0}
                fixture connection refused"#}.trim_end().to_string()),
        }
    )]
    #[case::nonzero_error_count_is_detected(
        Some("10 errors"),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("10 errors".to_string()),
            output: Some("10 errors".to_string()),
        }
    )]
    #[case::nonzero_errors_before_zero_warnings_are_detected(
        Some("2 errors, 0 warnings"),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("2 errors, 0 warnings".to_string()),
            output: Some("2 errors, 0 warnings".to_string()),
        }
    )]
    #[case::zero_before_error_location_does_not_hide_error(
        Some("src/main.c:10:0: error: expected ';'"),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("src/main.c:10:0: error: expected ';'".to_string()),
            output: Some("src/main.c:10:0: error: expected ';'".to_string()),
        }
    )]
    #[case::nonzero_error_count_after_zero_failed_count_is_detected(
        Some("failed: 0, errors: 2"),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("failed: 0, errors: 2".to_string()),
            output: Some("failed: 0, errors: 2".to_string()),
        }
    )]
    #[case::crate_error_path_is_not_an_error_term(
        Some(indoc! {r#"warning: unused import: crate::error::Result
            error: fixture compilation failed"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("error: fixture compilation failed".to_string()),
            output: Some(indoc! {r#"warning: unused import: crate::error::Result
                error: fixture compilation failed"#}.trim_end().to_string()),
        }
    )]
    #[case::qualified_error_type_is_detected(
        Some("std::io::Error: fixture read failed"),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("std::io::Error: fixture read failed".to_string()),
            output: Some("std::io::Error: fixture read failed".to_string()),
        }
    )]
    #[case::failed_test_status_is_detected(
        Some(indoc! {r#"test retry::reports_last_error ... ok
            test retry::stops_after_limit ... FAILED"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("test retry::stops_after_limit ... FAILED".to_string()),
            output: Some(indoc! {r#"test retry::reports_last_error ... ok
                test retry::stops_after_limit ... FAILED"#}.trim_end().to_string()),
        }
    )]
    #[case::json_error_key_is_detected(
        Some(indoc! {r#"{
            "error": {
                "message": "fixture failed"
            }
        }"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("\"error\": {".to_string()),
            output: Some(indoc! {r#"{
                "error": {
                    "message": "fixture failed"
                }
            }"#}.trim_end().to_string()),
        }
    )]
    #[case::rust_panic_line_precedes_backtrace_note(
        Some(indoc! {r#"thread 'main' panicked at src/main.rs:2:5:
            fixture panic message
            note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("thread 'main' panicked at src/main.rs:2:5:".to_string()),
            output: Some(indoc! {r#"thread 'main' panicked at src/main.rs:2:5:
                fixture panic message
                note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace"#}.trim_end().to_string()),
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
    #[case::user_rejected_text_with_hook_error(
        Some("user-rejected"),
        Some("PreToolUse:Bash hook error: fixture hook denied the command"),
        ToolFailure::Denied {
            title: "Denied by hook".to_string(),
            reason: Some("fixture hook denied the command".to_string()),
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
    #[case::auto_mode_unavailable(
        Some("automode-unavailable"),
        Some(indoc! {r#"The classifier gave no verdict for the fixture tool.
            The request can be retried."#}),
        ToolFailure::Denied {
            title: "Denied by auto mode".to_string(),
            reason: Some("The classifier gave no verdict for the fixture tool.".to_string()),
        }
    )]
    #[case::auto_mode_parsing_error(
        Some("automode-parsing-error"),
        Some(indoc! {r#"The classifier could not parse the fixture request.
            Retry the operation later."#}),
        ToolFailure::Denied {
            title: "Denied by auto mode".to_string(),
            reason: Some("The classifier could not parse the fixture request.".to_string()),
        }
    )]
    #[case::user(
        Some("user-rejected"),
        Some(indoc! {r#"The user doesn't want to proceed. To tell you how to proceed, the user said:
            Please inspect the fixture first."#}),
        ToolFailure::Denied {
            title: "Denied by you".to_string(),
            reason: Some("Please inspect the fixture first.".to_string()),
        }
    )]
    #[case::user_reason_mentions_a_hook(
        Some("user-rejected"),
        Some(indoc! {r#"The user doesn't want to proceed with this tool use. The tool use was rejected. To tell you how to proceed, the user said:
            Fix the PreToolUse hook first."#}),
        ToolFailure::Denied {
            title: "Denied by you".to_string(),
            reason: Some("Fix the PreToolUse hook first.".to_string()),
        }
    )]
    #[case::codex_hook(
        None,
        Some(indoc! {r#"Script failed
            Script error:
            Command blocked by PreToolUse hook: fixture policy denied it. Command: echo fixture"#}),
        ToolFailure::Denied {
            title: "Denied by hook".to_string(),
            reason: Some("fixture policy denied it".to_string()),
        }
    )]
    #[case::watch_web_rejection(
        Some("permission-rule"),
        Some("Rejected from watch-web."),
        ToolFailure::Denied {
            title: "Denied by you".to_string(),
            reason: None,
        }
    )]
    #[case::permission_rule_text_with_user_rejection(
        Some("permission-rule"),
        Some("The user doesn't want to proceed with this tool use. The tool use was rejected."),
        ToolFailure::Denied {
            title: "Denied by you".to_string(),
            reason: None,
        }
    )]
    #[case::unrecognized_permission_rule_is_generic(
        Some("permission-rule"),
        Some(indoc! {r#"A permission rule denied the request.
            More detail."#}),
        ToolFailure::Denied {
            title: "Denied".to_string(),
            reason: Some("A permission rule denied the request.".to_string()),
        }
    )]
    #[case::unrecognized_user_rejection_is_generic(
        Some("user-rejected"),
        Some(indoc! {r#"This request was rejected by a system policy.
            More detail."#}),
        ToolFailure::Denied {
            title: "Denied".to_string(),
            reason: Some("This request was rejected by a system policy.".to_string()),
        }
    )]
    #[case::user_rejection_without_reason_has_title_only(
        None,
        Some("exec command rejected by user"),
        ToolFailure::Denied {
            title: "Denied by you".to_string(),
            reason: None,
        }
    )]
    #[case::generic_denial_uses_first_line_even_with_script_error_text(
        Some("user-rejected"),
        Some("This Bash command requires approval: rg 'Script error:' src"),
        ToolFailure::Denied {
            title: "Denied".to_string(),
            reason: Some("This Bash command requires approval: rg 'Script error:' src".to_string()),
        }
    )]
    #[case::generic_denial_uses_first_line_even_with_hook_text(
        Some("user-rejected"),
        Some("This Bash command requires approval: rg 'PreToolUse hook' src"),
        ToolFailure::Denied {
            title: "Denied".to_string(),
            reason: Some("This Bash command requires approval: rg 'PreToolUse hook' src".to_string()),
        }
    )]
    fn parses_denial_title_and_first_reason_line(
        #[case] kind: Option<&str>,
        #[case] output: Option<&str>,
        #[case] expected: ToolFailure,
    ) {
        assert_eq!(denied_tool_result(kind, output), expected);
    }
}
