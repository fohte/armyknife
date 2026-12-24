use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use anyhow::Context;
use axum::Json;
use axum::extract::State;
use serde::Serialize;

use super::{ActionState, ApiError, run_blocking};
use crate::shared::command::is_executable;

const PATH_MARKER: &str = "__armyknife_path__";
const SHELL_BUILTINS: [&str; 6] = ["cd", "export", "source", ".", "eval", "exec"];
const SHELL_PATH_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Serialize)]
pub(super) struct ShellCommandsResponse {
    commands: BTreeSet<String>,
}

/// Lists the executables on the login shell's PATH and a few common builtins,
/// not every name the shell accepts. This process's own PATH differs when
/// started by launchd.
pub(super) async fn list(
    State(state): State<ActionState>,
) -> Result<Json<ShellCommandsResponse>, ApiError> {
    let runtime = state.runtime;
    let commands = run_blocking(move || {
        // The marker separates PATH from whatever the login profile prints.
        let script = format!(r#"printf '\n{PATH_MARKER}%s\n' "$PATH""#);
        let control = Default::default();
        let result =
            runtime.execute_command(Path::new("/"), &script, Some(SHELL_PATH_TIMEOUT), &control)?;
        let path = result
            .output
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix(PATH_MARKER))
            .filter(|path| !path.is_empty())
            .with_context(|| {
                format!(
                    "failed to read PATH from the login shell (exit code {}, timed out: {}): {}",
                    result.exit_code,
                    result.timed_out,
                    result.output.trim(),
                )
            })?;
        Ok(command_names(path))
    })
    .await?;
    Ok(Json(ShellCommandsResponse { commands }))
}

fn command_names(path: &str) -> BTreeSet<String> {
    std::env::split_paths(path)
        // Relative entries depend on the directory a command later runs in.
        .filter(|directory| directory.is_absolute())
        .filter_map(|directory| std::fs::read_dir(directory).ok())
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| is_executable(&entry.path()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .chain(SHELL_BUILTINS.map(String::from))
        .collect()
}
