use serde::{Deserialize, Serialize};

use crate::commands::agent::types::ReasoningEffort;

/// Per-invocation `codex` defaults. Passed on the command line rather than
/// written to `~/.codex/config.toml`, so a hand-run `codex` is unaffected.
#[cfg_attr(feature = "schema-gen", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema-gen", schemars(extend("additionalProperties" = false)))]
#[derive(Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct CodexConfig {
    /// Model passed to `codex --model` when `--model` is omitted.
    #[serde(default)]
    pub model: Option<String>,

    /// Effort applied to the launched Codex session when `--reasoning-effort`
    /// is omitted.
    #[serde(default)]
    pub reasoning_effort: Option<ReasoningEffort>,
}
