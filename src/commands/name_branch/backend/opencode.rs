use anyhow::Context;

use super::{Backend, check_command_status};
use crate::commands::name_branch::error::Result;
use crate::infra::external_tool::ExternalTool;
use crate::shared::structured_output;

/// OpenCode backend using `opencode run -m opencode/glm-4.7-free`
pub struct OpenCode;

impl Backend for OpenCode {
    fn generate(&self, prompt: &str, field_name: &str, pattern: &str) -> Result<String> {
        let schema = structured_output::json_schema(field_name, pattern);
        let prompt = [
            prompt,
            "",
            "Return only a JSON object matching this schema:",
            schema.as_str(),
        ]
        .join("\n");
        let output = ExternalTool::Opencode
            .command()
            .args(["run", "-m", "opencode/glm-4.7-free"])
            .arg(&prompt)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .output()
            .context("Failed to run opencode")?;

        check_command_status(&output, "opencode")?;
        structured_output::parse_json_field(&output.stdout, field_name, pattern)
    }
}
