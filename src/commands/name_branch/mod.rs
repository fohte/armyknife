mod backend;
mod error;

pub use backend::{Backend, detect_backend};
pub use error::{Error, Result};

use std::io::IsTerminal;

use clap::Args;
use indicatif::{ProgressBar, ProgressStyle};
use indoc::formatdoc;

/// Branch prefix for new branches
pub const BRANCH_PREFIX: &str = "fohte/";

#[derive(Args, Clone, PartialEq, Eq)]
pub struct NameBranchArgs {
    /// Task description to generate a branch name from
    pub description: String,
}

impl NameBranchArgs {
    pub fn run(&self) -> Result<()> {
        let backend = detect_backend();

        let spinner = if std::io::stderr().is_terminal() {
            let s = ProgressBar::new_spinner();
            s.set_style(
                ProgressStyle::default_spinner()
                    .tick_chars("⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏ ")
                    .template("{spinner} {msg}")
                    .unwrap_or(ProgressStyle::default_spinner()),
            );
            s.set_message("Generating branch name...");
            s.enable_steady_tick(std::time::Duration::from_millis(80));
            s
        } else {
            ProgressBar::hidden()
        };

        let name = generate_branch_name(&self.description, backend.as_ref());

        spinner.finish_and_clear();

        let name = name?;
        println!("{BRANCH_PREFIX}{name}");
        Ok(())
    }
}

/// Generate a branch name from a description using the specified backend.
///
/// Returns only the generated name part (without prefix).
/// The caller is responsible for adding the prefix if needed.
pub fn generate_branch_name(
    description: &str,
    backend: &(impl Backend + ?Sized),
) -> Result<String> {
    let prompt = build_prompt(description);
    let name = backend.generate(&prompt, "branch_name", r"^[a-z0-9]+(-[a-z0-9]+){1,5}$")?;
    let name = sanitize_branch_name(&name);
    validate_branch_name(&name)?;
    Ok(name)
}

fn build_prompt(description: &str) -> String {
    formatdoc! {r#"
        Task: Convert the following user task description to a git branch name.

        Requirements:
        - 2-4 words separated by hyphens (e.g., "fix-auth-timeout", "add-user-dashboard")
        - All lowercase
        - Use hyphens between words, never concatenate words

        <user-task-description>
        {description}
        </user-task-description>"#
    }
}

fn sanitize_branch_name(name: &str) -> String {
    let name = name.trim().to_lowercase();
    let mut result = String::with_capacity(name.len());
    let mut last_was_sep = true;

    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            result.push(ch);
            last_was_sep = false;
        } else if !last_was_sep {
            result.push('-');
            last_was_sep = true;
        }
    }

    if result.ends_with('-') {
        result.pop();
    }

    result
}

fn validate_branch_name(name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(Error::InvalidBranchName("generated name is empty".to_string()).into());
    }

    if !name
        .chars()
        .next()
        .map(|c| c.is_ascii_alphanumeric())
        .unwrap_or(false)
    {
        return Err(Error::InvalidBranchName(format!(
            "'{name}' must start with an alphanumeric character"
        ))
        .into());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::structured_output;
    use indoc::indoc;
    use rstest::rstest;

    struct JsonResponseBackend(&'static str);

    impl Backend for JsonResponseBackend {
        fn generate(&self, _prompt: &str, field_name: &str, pattern: &str) -> Result<String> {
            structured_output::parse_json_field(self.0.as_bytes(), field_name, pattern)
        }
    }

    #[rstest]
    #[case::valid_json(r#"{"branch_name":"sample-task"}"#, Some("sample-task"))]
    #[case::json_with_slash(r#"{"branch_name":"sample/task"}"#, None)]
    #[case::prefatory_text("A branch suggestion: sample-task", None)]
    #[case::code_block(indoc! {r#"
        ```json
        {"branch_name":"sample-task"}
        ```"#}, None)]
    #[case::task_name_prefix("タスク名: sample-task", None)]
    fn generate_branch_name_validates_structured_values(
        #[case] response: &'static str,
        #[case] expected: Option<&str>,
    ) {
        let backend = JsonResponseBackend(response);

        let result = generate_branch_name("Add a sample feature", &backend);

        assert_eq!(result.ok(), expected.map(str::to_string));
    }

    #[rstest]
    #[case::simple("fix-login", "fix-login")]
    #[case::with_whitespace("  fix-login  ", "fix-login")]
    #[case::with_uppercase("Fix-Login", "fix-login")]
    #[case::with_invalid_chars("fix/login@bug", "fix-login-bug")]
    #[case::with_spaces("fix login bug", "fix-login-bug")]
    #[case::with_newline("fix-login\n", "fix-login")]
    #[case::leading_separator("/fix-login", "fix-login")]
    #[case::trailing_separator("fix-login/", "fix-login")]
    #[case::with_backticks("`fix-login`", "fix-login")]
    #[case::code_block_style(indoc! {"
        ```
        fix-login
        ```"}, "fix-login")]
    fn test_sanitize_branch_name(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(sanitize_branch_name(input), expected);
    }

    #[rstest]
    #[case::valid("fix-login", true)]
    #[case::valid_with_numbers("fix123", true)]
    #[case::empty("", false)]
    #[case::starts_with_dash("-fix", false)]
    fn test_validate_branch_name(#[case] name: &str, #[case] should_succeed: bool) {
        let result = validate_branch_name(name);
        assert_eq!(result.is_ok(), should_succeed);
    }
}
