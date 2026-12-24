//! The message that hands the result of a command to its session.

use indoc::indoc;

use super::CommandResult;
use super::todo_completion::{TodoReport, TodoState};

pub(super) fn command_result_message(
    commands: &[String],
    cwd: &str,
    result: &CommandResult,
    cancelled: bool,
    todo: Option<&TodoReport>,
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
    let todo = todo.map(todo_paragraph).unwrap_or_default();
    format!(
        indoc! {"
            Command {} in {}.

            {}Command:
            {}

            Output:
            {}
        "},
        status,
        cwd,
        todo,
        markdown_code_block(&command_lines),
        markdown_code_block(output),
    )
    .trim_end_matches('\n')
    .to_string()
}

// `command-result-message.ts` reads these sentences back.
fn todo_paragraph(todo: &TodoReport) -> String {
    let state = match todo.state {
        TodoState::Done => "is now done",
        TodoState::AlreadyClosed => "was already closed",
        TodoState::Waiting => "is still open: other commands in it have not succeeded yet",
        TodoState::Open => "is still open",
    };
    format!(
        indoc! {"
            Run from todo-{}, which {}.

        "},
        todo.seq, state
    )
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
