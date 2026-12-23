use std::collections::HashSet;

/// Whether every requested command is written in `message`, either as whole
/// consecutive lines or as the content of an inline code span.
///
/// This deliberately does not parse Markdown blocks: the web UI does, and any
/// disagreement between two parsers would make a shown command unrunnable.
pub(super) fn commands_are_candidates(message: &str, commands: &[String]) -> bool {
    let lines: Vec<&str> = message.lines().map(normalize_line).collect();
    let inline: HashSet<&str> = message
        .lines()
        .flat_map(inline_codes)
        .map(strip_prompt)
        .collect();

    commands.iter().all(|command| {
        let command_lines: Vec<&str> = command.lines().map(normalize_line).collect();
        // Markers alone normalize to nothing, which would match any blank line.
        if command_lines.iter().all(|line| line.is_empty()) {
            return false;
        }
        lines
            .windows(command_lines.len())
            .any(|window| window == command_lines)
            || (command_lines.len() == 1 && inline.contains(strip_prompt(command)))
    })
}

/// Drops indentation and blockquote markers in addition to the prompt marker.
fn normalize_line(line: &str) -> &str {
    strip_prompt(line.trim_start_matches(|c: char| c == '>' || c.is_whitespace()))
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

    #[rstest]
    #[case::bang_line(indoc! {"
        ```sh
        ! printf first
        ! printf second
        ```
    "}, &["printf first", "printf second"])]
    #[case::bang_inline("Run `! printf safe` now.", &["printf safe"])]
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
    "}, &["cat <<'EOF' > notes.txt\nfirst\n\n> quoted\nEOF\nprintf '%s\\n' \\\n  --flag\n"])]
    #[case::block_without_language(indoc! {"
        ```
        printf first
        printf second
        ```
    "}, &["printf first\nprintf second"])]
    #[case::block_in_nested_list(indoc! {"
        - outer
            - inner

                ```sh
                if true; then
                  printf safe
                fi
                ```
    "}, &["if true; then\n  printf safe\nfi"])]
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
    #[case::indented_block("    ! printf safe", &["printf safe"])]
    #[case::inline_code("Run `printf safe` now.", &["printf safe"])]
    #[case::inline_code_with_dollar("Run `$ printf safe` now.", &["printf safe"])]
    #[case::second_inline_code("Run `printf a`, then `` printf `date` ``.", &["printf `date`"])]
    #[case::same_command_twice("Run `printf safe`.", &["printf safe", "printf safe"])]
    fn accepts_commands_written_in_the_message(#[case] message: &str, #[case] commands: &[&str]) {
        let commands: Vec<String> = commands.iter().map(ToString::to_string).collect();
        assert!(commands_are_candidates(message, &commands));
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
    #[case::skipped_line(indoc! {"
        printf a
        printf b
        printf c
    "}, &["printf a\nprintf c"])]
    #[case::multiline_from_inline_codes("Run `printf a` and `printf b`.", &["printf a\nprintf b"])]
    #[case::only_a_marker(indoc! {"
        first

        second
    "}, &[">"])]
    fn rejects_commands_not_written_in_the_message(
        #[case] message: &str,
        #[case] commands: &[&str],
    ) {
        let commands: Vec<String> = commands.iter().map(ToString::to_string).collect();
        assert!(!commands_are_candidates(message, &commands));
    }
}
