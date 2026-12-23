use std::collections::HashSet;

/// Whether every requested command is written in `message`, either as whole
/// consecutive lines or as the content of an inline code span.
///
/// This deliberately does not parse Markdown blocks: the web UI does, and any
/// disagreement between two parsers would make a shown command unrunnable.
pub(super) fn commands_are_candidates(message: &str, commands: &[String]) -> bool {
    // Markers are removed only from the message: a command is executed as
    // requested, so a `>` it adds on its own would be an unwritten redirect.
    let lines: Vec<Vec<&str>> = message.lines().map(line_readings).collect();
    let inline = inline_readings(message);

    commands.iter().all(|command| {
        let command_lines: Vec<&str> = command.lines().map(str::trim).collect();
        // `windows` panics on zero.
        if command_lines.is_empty() {
            return false;
        }
        lines.windows(command_lines.len()).any(|window| {
            window
                .iter()
                .zip(&command_lines)
                .all(|(readings, line)| readings.contains(line))
        }) || (command_lines.len() == 1 && inline.contains(command.trim()))
    })
}

/// Every command the inline code spans of a message can stand for.
fn inline_readings(message: &str) -> HashSet<String> {
    let paragraphs = paragraphs(message);
    message
        .lines()
        // A span may wrap across the lines of a paragraph.
        .chain(paragraphs.iter().map(String::as_str))
        .flat_map(inline_codes)
        // A table cell writes a pipe as `\|`.
        .flat_map(|code| [code.to_string(), code.replace(r"\|", "|")])
        .flat_map(|code| [code.trim().to_string(), strip_prompt(&code).to_string()])
        .collect()
}

/// Joins each paragraph into one line, without its quote markers. Fence lines
/// are dropped so that two fences cannot pair into a span around a block.
fn paragraphs(message: &str) -> Vec<String> {
    let lines: Vec<&str> = message
        .lines()
        .map(|line| {
            line.trim_start_matches(|c: char| c == '>' || c.is_whitespace())
                .trim_end()
        })
        .collect();
    lines
        .split(|line| line.is_empty() || line.starts_with("```") || line.starts_with("~~~"))
        .map(|paragraph| paragraph.join(" "))
        .collect()
}

/// Every command a message line can stand for. A leading `>` is either a
/// blockquote marker or part of the command, so each depth is kept.
fn line_readings(line: &str) -> Vec<&str> {
    let mut readings = Vec::new();
    let mut rest = line.trim();
    loop {
        readings.extend([rest, strip_prompt(rest)]);
        let Some(unquoted) = rest.strip_prefix('>') else {
            return readings;
        };
        rest = unquoted.trim_start();
    }
}

fn strip_prompt(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix("! ")
        .or_else(|| text.strip_prefix("$ "))
        .unwrap_or(text)
        .trim()
}

fn inline_codes(line: &str) -> Vec<&str> {
    let mut codes = Vec::new();
    let mut index = 0;
    let bytes = line.as_bytes();
    while index < bytes.len() {
        if bytes[index] != b'`' {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len() && bytes[index] == b'`' {
            index += 1;
        }
        let delimiter_length = index - start;
        let mut close = index;
        while close < bytes.len() {
            if bytes[close] != b'`' {
                close += 1;
                continue;
            }
            let close_start = close;
            while close < bytes.len() && bytes[close] == b'`' {
                close += 1;
            }
            if close - close_start == delimiter_length {
                codes.push(&line[index..close_start]);
                // Resume after the closing run so it cannot open the next span.
                index = close;
                break;
            }
        }
    }
    codes
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::rstest;

    use super::commands_are_candidates;

    fn requested(message: &str, commands: &[&str]) -> bool {
        let commands: Vec<String> = commands.iter().map(ToString::to_string).collect();
        commands_are_candidates(message, &commands)
    }

    #[rstest]
    #[case::bang_line(indoc! {"
        ```sh
        ! printf first
        ! printf second
        ```
    "}, &["printf first", "printf second"])]
    #[case::bang_inline("Run `! printf safe` now.", &["printf safe"])]
    #[case::redirect_after_a_marker("Run `! > out.log` now.", &["> out.log"])]
    #[case::redirect_line_after_a_marker("! > out.log", &["> out.log"])]
    #[case::dollar_line(indoc! {"
        ```sh
        $ printf safe
        ```
    "}, &["printf safe"])]
    #[case::whole_sh_block(indoc! {r"
        ```sh
        cat <<'EOF' > notes.txt
        first

        > quoted
        EOF
        printf '%s\n' \
          --flag
        ```
    "}, &[indoc! {r"
        cat <<'EOF' > notes.txt
        first

        > quoted
        EOF
        printf '%s\n' \
          --flag
    "}])]
    #[case::block_without_language(indoc! {"
        ```
        printf first
        printf second
        ```
    "}, &[indoc! {"
        printf first
        printf second
    "}])]
    #[case::block_in_nested_list(indoc! {"
        - outer
            - inner

                ```sh
                if true; then
                  printf safe
                fi
                ```
    "}, &[indoc! {"
        if true; then
          printf safe
        fi
    "}])]
    #[case::block_in_quote(indoc! {"
        > ```sh
        > printf first
        >
        > printf second
        > ```
    "}, &[indoc! {"
        printf first

        printf second
    "}])]
    #[case::quoted_line_in_a_quoted_block(indoc! {"
        > ```sh
        > cat <<'EOF'
        > > quoted
        > EOF
        > ```
    "}, &[indoc! {"
        cat <<'EOF'
        > quoted
        EOF
    "}])]
    #[case::indented_block("    ! printf safe", &["printf safe"])]
    #[case::inline_code("Run `printf safe` now.", &["printf safe"])]
    #[case::inline_code_with_dollar("Run `$ printf safe` now.", &["printf safe"])]
    #[case::second_inline_code("Run `printf a`, then `` printf `date` ``.", &["printf `date`"])]
    #[case::same_command_twice("Run `printf safe`.", &["printf safe", "printf safe"])]
    #[case::pipe_in_a_table_cell(r"| `ps aux \| grep node` |", &["ps aux | grep node"])]
    #[case::escaped_pipe_as_written(r"Run `grep 'a\|b' notes.txt`.", &[r"grep 'a\|b' notes.txt"])]
    #[case::wrapped_inline_code(indoc! {"
        Run `gh pr checks
        --watch`.
    "}, &["gh pr checks --watch"])]
    #[case::wrapped_inline_code_in_a_quote(indoc! {"
        > Run `gh pr checks
        > --watch`.
    "}, &["gh pr checks --watch"])]
    #[case::inline_code_after_a_stray_backtick(indoc! {"
        A stray ` mark.
        Run `printf safe`.
    "}, &["printf safe"])]
    fn accepts_commands_written_in_the_message(#[case] message: &str, #[case] commands: &[&str]) {
        assert!(requested(message, commands));
    }

    #[rstest]
    #[case::absent("Run `printf safe`.", &["printf unsafe"])]
    #[case::one_of_several_absent("Run `printf safe`.", &["printf safe", "printf unsafe"])]
    #[case::part_of_a_line(indoc! {"
        ```
        printf safe --force
        ```
    "}, &["printf safe"])]
    #[case::part_of_inline_code("Run `printf safe --force`.", &["printf safe"])]
    #[case::prose_between_inline_codes("Use `a` or else `b`.", &["or else"])]
    #[case::inline_code_split_by_a_blank_line(indoc! {"
        Run `printf a

        printf b`.
    "}, &["printf a printf b"])]
    #[case::block_lines_read_as_one_command(indoc! {"
        Run:
        ```
        printf a
        printf b
        ```
    "}, &["printf a printf b"])]
    #[case::redirect_added_to_a_line("notes.txt", &["> notes.txt"])]
    #[case::redirect_added_to_inline_code("Open `notes.txt`.", &["> notes.txt"])]
    #[case::skipped_line(indoc! {"
        printf a
        printf b
        printf c
    "}, &[indoc! {"
        printf a
        printf c
    "}])]
    #[case::multiline_from_inline_codes("Run `printf a` and `printf b`.", &[indoc! {"
        printf a
        printf b
    "}])]
    #[case::only_a_marker(indoc! {"
        first

        second
    "}, &[">"])]
    fn rejects_commands_not_written_in_the_message(
        #[case] message: &str,
        #[case] commands: &[&str],
    ) {
        assert!(!requested(message, commands));
    }
}
