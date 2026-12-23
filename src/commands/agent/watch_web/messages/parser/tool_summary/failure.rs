use crate::commands::agent::watch_web::messages::ToolFailure;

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

pub(super) fn denial_title_from_output(output: Option<&str>) -> Option<&'static str> {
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
            && !has_zero_failed_count(&lower)
            && ["error", "failed", "fatal", "panic"]
                .iter()
                .any(|word| lower.contains(word))
    })
}

fn has_zero_failed_count(line: &str) -> bool {
    line.split_whitespace()
        .map(|word| word.trim_matches(|character: char| !character.is_ascii_alphanumeric()))
        .collect::<Vec<_>>()
        .windows(2)
        .any(|words| words == ["0", "failed"])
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
            output: Some(indoc! {r#"Exit code 3
                fixture command failed"#}.to_string()),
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
                waiting for fixture"#}.to_string()),
        }
    )]
    #[case::tool_use_error(
        Some(indoc! {r#"<tool_use_error>fixture permission error
            additional detail</tool_use_error>"#}),
        None,
        ToolFailure::Failed {
            title: "Failed".to_string(),
            reason: Some("fixture permission error".to_string()),
            output: Some(indoc! {r#"<tool_use_error>fixture permission error
                additional detail</tool_use_error>"#}.to_string()),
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
    #[case::auto_mode_unavailable(
        Some("automode-unavailable"),
        Some(indoc! {r#"The classifier gave no verdict for the fixture tool.
            The request can be retried."#}),
        ToolFailure::Denied {
            title: "Denied by auto mode".to_string(),
            reason: Some("The classifier gave no verdict for the fixture tool.".to_string()),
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
    fn parses_denial_title_and_first_reason_line(
        #[case] kind: Option<&str>,
        #[case] output: Option<&str>,
        #[case] expected: ToolFailure,
    ) {
        assert_eq!(denied_tool_result(kind, output), expected);
    }
}
