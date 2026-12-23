use std::collections::BTreeSet;
use std::path::Path;

use anyhow::Context;
use axum::Json;
use axum::extract::State;
use serde::Serialize;

use super::{ActionState, ApiError, run_blocking};
use crate::shared::command::is_executable;

const PATH_MARKER: &str = "__armyknife_path__";
const SHELL_BUILTINS: [&str; 6] = ["cd", "export", "source", ".", "eval", "exec"];

#[derive(Serialize)]
pub(super) struct ShellCommandsResponse {
    commands: BTreeSet<String>,
}

/// Lists the names the login shell that runs commands can execute. The PATH of
/// this process is not used because it differs when started by launchd.
pub(super) async fn list(
    State(state): State<ActionState>,
) -> Result<Json<ShellCommandsResponse>, ApiError> {
    let runtime = state.runtime;
    let commands = run_blocking(move || {
        // The marker separates PATH from whatever the login profile prints.
        let script = format!(r#"printf '\n{PATH_MARKER}%s\n' "$PATH""#);
        let output = runtime.execute_command(Path::new("/"), &script)?;
        let path = output
            .stdout
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix(PATH_MARKER))
            .filter(|path| !path.is_empty())
            .context("failed to read PATH from the login shell")?;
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
