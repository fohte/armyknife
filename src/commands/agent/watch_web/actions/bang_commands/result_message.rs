//! The message that hands the result of a command to its session.

use std::path::Path;

use indoc::indoc;

use super::CommandResult;

pub(super) fn command_result_message(
    commands: &[String],
    cwd: &Path,
    result: &CommandResult,
    cancelled: bool,
) -> String {
    let status = if cancelled {
        "cancelled".to_string()
    } else {
        format!("exited with code {}", result.exit_code)
    };
    let command_lines = commands
        .iter()
        .map(|command| format!("$ {command}"))
        .collect::<Vec<_>>()
        .join("\n");
    let output = if result.output.is_empty() {
        "(empty)"
    } else {
        &result.output
    };
    format!(
        indoc! {"
            Command {} in {}.

            Command:
            {}

            Output:
            {}
        "},
        status,
        cwd.display(),
        markdown_code_block(&command_lines),
        markdown_code_block(output),
    )
    .trim_end_matches('\n')
    .to_string()
}

fn markdown_code_block(content: &str) -> String {
    let longest_backtick_run = content
        .as_bytes()
        .split(|byte| *byte != b'`')
        .map(<[u8]>::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(3.max(longest_backtick_run + 1));
    let mut block = String::with_capacity(fence.len() * 2 + content.len() + 2);
    block.push_str(&fence);
    block.push('\n');
    block.push_str(content);
    block.push('\n');
    block.push_str(&fence);
    block
}
