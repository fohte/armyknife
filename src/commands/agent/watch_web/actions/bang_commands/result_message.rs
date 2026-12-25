//! The message that hands the result of a command to its session.

use indoc::indoc;
use lazy_regex::regex_find;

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

/// Whether a message of the user reports the result of a command, including the
/// older forms that conversations keep.
// Reads the message the same way as `command-result-message.ts`.
pub(in crate::commands::agent::watch_web) fn is_command_result_message(message: &str) -> bool {
    regex_find!(
        r"\ACommand (?:exited with code \d+|cancelled|timed out after \d+ (?:minutes|seconds)) in .+\.(?:\n\nRun from todo-\d+, which (?:is now done|was already closed|is still open(?:: other commands in it have not succeeded yet)?)\.)?",
        message
    )
    .and_then(|header| after_block(message.strip_prefix(header)?, "Command"))
    .and_then(|rest| {
        after_block(rest, "Output")
            .or_else(|| after_block(after_block(rest, "stdout")?, "stderr"))
    })
    .is_some_and(|rest| rest.trim().is_empty())
}

/// What follows the fenced block under `label` at the start of `text`.
fn after_block<'a>(text: &'a str, label: &str) -> Option<&'a str> {
    let block = text
        .strip_prefix('\n')?
        .strip_prefix('\n')?
        .strip_prefix(label)?
        .strip_prefix(":\n")?;
    let info = block.trim_start_matches('`');
    let fence = &block[..block.len() - info.len()];
    if fence.len() < 3 {
        return None;
    }
    let (_, body) = info.split_once('\n')?;
    body.split_once(&format!("\n{fence}")).map(|(_, rest)| rest)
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

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    // Keeps the reader in step with the writer.
    #[rstest]
    #[case::exited(false, None)]
    #[case::cancelled(true, None)]
    #[case::from_done_todo(false, Some(TodoReport { seq: 1, state: TodoState::Done }))]
    #[case::from_closed_todo(false, Some(TodoReport { seq: 1, state: TodoState::AlreadyClosed }))]
    #[case::from_waiting_todo(false, Some(TodoReport { seq: 1, state: TodoState::Waiting }))]
    #[case::from_open_todo(false, Some(TodoReport { seq: 1, state: TodoState::Open }))]
    fn reads_back_a_written_result(#[case] cancelled: bool, #[case] todo: Option<TodoReport>) {
        let result = CommandResult {
            exit_code: 1,
            output: indoc! {"
                ```
                sample
                ```"}
            .to_owned(),
            timed_out: false,
        };
        let message = command_result_message(
            &["printf sample".to_owned()],
            "/fixture/project",
            &result,
            cancelled,
            todo.as_ref(),
        );

        assert!(is_command_result_message(&message));
    }
}
