use std::path::{Path, PathBuf};

use super::super::types::Engine;

pub(super) fn for_hook(
    engine: Engine,
    agent_id: Option<&str>,
    incoming: Option<&Path>,
    existing: Option<&Path>,
) -> Option<PathBuf> {
    let incoming = if engine == Engine::Codex && agent_id.is_some() {
        None
    } else {
        incoming
    };

    incoming.or(existing).map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use rstest::rstest;

    use super::for_hook;
    use crate::commands::agent::types::Engine;

    #[rstest]
    #[case::parent_then_subagents(
        Engine::Codex,
        None,
        Some("/fixture/parent.jsonl"),
        Some("/fixture/parent.jsonl"),
        Some("/fixture/parent.jsonl")
    )]
    #[case::codex_subagent_keeps_parent_path(
        Engine::Codex,
        Some("fixture-agent-a"),
        Some("/fixture/child.jsonl"),
        Some("/fixture/parent.jsonl"),
        Some("/fixture/parent.jsonl")
    )]
    #[case::codex_subagent_first_has_no_path(
        Engine::Codex,
        Some("fixture-agent-a"),
        Some("/fixture/child.jsonl"),
        None,
        None
    )]
    #[case::claude_keeps_existing_behavior(
        Engine::Claude,
        Some("fixture-agent-a"),
        Some("/fixture/child.jsonl"),
        Some("/fixture/parent.jsonl"),
        Some("/fixture/child.jsonl")
    )]
    fn selects_transcript_path_for_hook(
        #[case] engine: Engine,
        #[case] agent_id: Option<&str>,
        #[case] incoming: Option<&str>,
        #[case] existing: Option<&str>,
        #[case] expected: Option<&str>,
    ) {
        let selected = for_hook(
            engine,
            agent_id,
            incoming.map(Path::new),
            existing.map(Path::new),
        )
        .map(|path| path.to_string_lossy().into_owned());

        assert_eq!(selected.as_deref(), expected);
    }
}
