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
    let inline: HashSet<&str> = message
        .lines()
        .flat_map(inline_codes)
        .flat_map(|code| [code.trim(), strip_prompt(code)])
        .collect();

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
