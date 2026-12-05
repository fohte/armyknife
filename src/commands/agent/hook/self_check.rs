use std::path::Path;

use anyhow::{Result, ensure};

use super::side_effects::SideEffects;
use super::{HookEvent, ProcessResult, parse_stdin_json, process_hook_event_impl_with_env};
use crate::commands::agent::types::Engine;
use crate::shared::env_var::EnvVars;

pub(crate) fn process(sessions_dir: &Path, working_dir: &Path) -> Result<()> {
    let payload = serde_json::json!({
        "session_id": uuid::Uuid::new_v4().to_string(),
        "cwd": working_dir,
    });
    let mut input = parse_stdin_json(&payload.to_string())?;
    input.engine = Engine::Codex;

    let result = process_hook_event_impl_with_env(
        HookEvent::UserPromptSubmit,
        input,
        sessions_dir,
        &SideEffects::none(),
        None,
        EnvVars::default(),
    )?;
    ensure!(
        result == ProcessResult::SessionSaved,
        "representative hook event did not save the session"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::process;

    #[test]
    fn user_prompt_hook_processes_in_a_temporary_session_directory() {
        let sessions_dir = tempfile::TempDir::new().expect("session directory should be created");
        let working_dir = tempfile::TempDir::new().expect("working directory should be created");

        let result = process(sessions_dir.path(), working_dir.path());

        assert_eq!(result.map_err(|_| ()), Ok(()));
    }
}
