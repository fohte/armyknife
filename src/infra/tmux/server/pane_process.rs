//! The process a pane runs: whether it has one, what it is, and replacing it.

use std::ffi::OsString;
use std::path::Path;

use super::super::Result;
use super::{run_tmux_for_socket, run_tmux_output_for_socket};

/// Returns whether a pane outlived its process (`remain-on-exit`). A missing pane is not dead.
pub fn is_pane_dead_for_socket(socket_path: Option<&str>, pane_id: &str) -> Result<bool> {
    run_tmux_output_for_socket(
        socket_path,
        &["display-message", "-p", "-t", pane_id, "#{pane_dead}"],
    )
    .map(|output| output == "1")
}

/// Returns a pane's current command from its recorded server. A dead pane is
/// reported as `sh`, an idle shell, so that it can be respawned.
pub fn get_pane_current_command_for_socket(
    socket_path: Option<&str>,
    pane_id: &str,
) -> Option<String> {
    let output = run_tmux_output_for_socket(
        socket_path,
        &[
            "display-message",
            "-p",
            "-t",
            pane_id,
            // tmux keeps naming the start command of a dead pane.
            "#{?pane_dead,sh,#{pane_current_command}}",
        ],
    )
    .ok()?;
    (!output.is_empty()).then_some(output)
}

/// Restarts a pane on its recorded server with `command`, and clears the pane's own
/// `remain-on-exit` settings so that the window or global ones apply again.
pub fn respawn_pane_for_socket(
    socket_path: Option<&str>,
    pane_id: &str,
    cwd: &Path,
    command: &str,
) -> Result<()> {
    run_tmux_for_socket(socket_path, &respawn_pane_args(pane_id, cwd, command))
}

fn respawn_pane_args(pane_id: &str, cwd: &Path, command: &str) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        OsString::from("respawn-pane"),
        OsString::from("-k"),
        OsString::from("-c"),
        cwd.as_os_str().to_os_string(),
        OsString::from("-t"),
        OsString::from(pane_id),
        OsString::from(command),
    ]
    .into();
    // tmux skips the chained commands when the respawn fails.
    for option in ["remain-on-exit", "remain-on-exit-format"] {
        args.extend(
            [";", "set-option", "-p", "-u", "-q", "-t", pane_id, option].map(OsString::from),
        );
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respawn_pane_uses_the_recorded_working_directory() {
        assert_eq!(
            respawn_pane_args("%fixture", Path::new("/fixture/worktree"), "a agent resume"),
            vec![
                "respawn-pane",
                "-k",
                "-c",
                "/fixture/worktree",
                "-t",
                "%fixture",
                "a agent resume",
                ";",
                "set-option",
                "-p",
                "-u",
                "-q",
                "-t",
                "%fixture",
                "remain-on-exit",
                ";",
                "set-option",
                "-p",
                "-u",
                "-q",
                "-t",
                "%fixture",
                "remain-on-exit-format",
            ],
        );
    }
}
