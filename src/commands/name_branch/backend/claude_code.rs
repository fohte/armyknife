use std::io::Write;

use anyhow::Context;

use super::{Backend, check_command_status};
use crate::commands::name_branch::error::Result;
use crate::infra::external_tool::ExternalTool;
use crate::shared::structured_output;

/// Claude Code backend using `claude --model haiku --print`
pub struct ClaudeCode;

impl Backend for ClaudeCode {
    fn generate(&self, prompt: &str, field_name: &str, pattern: &str) -> Result<String> {
        let schema = structured_output::json_schema(field_name, pattern);
        let mut child = ExternalTool::Claude
            .command()
            .args([
                "--model",
                "haiku",
                "--print",
                "--safe-mode",
                "--tools",
                "",
                "--output-format",
                "json",
                "--json-schema",
            ])
            .arg(&schema)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .context("Failed to spawn claude")?;

        let mut stdin = child
            .stdin
            .take()
            .context("Failed to get stdin handle for claude process")?;
        stdin
            .write_all(prompt.as_bytes())
            .context("Failed to write to stdin")?;
        drop(stdin);

        let output = child
            .wait_with_output()
            .context("Failed to wait for claude")?;

        check_command_status(&output, "claude")?;
        structured_output::parse_claude_response(&output.stdout, field_name, pattern)
    }
}
