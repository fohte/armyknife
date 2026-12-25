//! The process a pane runs: whether it has one, what it is, and replacing it.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;

use super::super::{Result, TmuxError};
use super::{is_safe_pane_id, is_stopped_server, run_tmux_for_socket, run_tmux_output_for_socket};

/// What a pane shows about its process and who looks at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PaneState {
    pub dead: bool,
    pub pid: Option<u32>,
    pub tty: String,
    /// A client shows the pane's window, or tmux cannot tell.
    pub viewed: bool,
    /// The value of the agent-session option.
    pub session_id: Option<String>,
}

/// Lists every pane of the recorded server by its ID. A stopped server has none.
pub(crate) fn list_pane_states_for_socket(
    socket_path: Option<&str>,
    option: &str,
    legacy_option: &str,
) -> Result<HashMap<String, PaneState>> {
    let format = format!(
        "#{{pane_id}}\t#{{pane_dead}}\t#{{pane_pid}}\t#{{pane_tty}}\t#{{window_active_clients}}\t#{{{option}}}\t#{{{legacy_option}}}"
    );
    match run_tmux_output_for_socket(socket_path, &["list-panes", "-a", "-F", &format]) {
        Ok(output) => Ok(parse_pane_states(&output)),
        Err(error) if is_stopped_server(&error) => Ok(HashMap::new()),
        Err(error) => Err(error),
    }
}

fn parse_pane_states(output: &str) -> HashMap<String, PaneState> {
    output
        .lines()
        .map(|line| {
            // Output trimming can eat the empty fields that end the last line.
            let mut fields = line.split('\t');
            let mut next = || fields.next().unwrap_or_default();
            let pane_id = next().to_owned();
            let dead = next() == "1";
            let pid = next().parse().ok();
            let tty = next().to_owned();
            let viewed = next() != "0";
            let session_id = [next(), next()]
                .into_iter()
                .find(|id| !id.is_empty())
                .map(str::to_owned);
            (
                pane_id,
                PaneState {
                    dead,
                    pid,
                    tty,
                    viewed,
                    session_id,
                },
            )
        })
        .collect()
}

const PANE_CHANGED: &str = "__ARMYKNIFE_PANE_PROCESS_CHANGED__";

/// Keeps the pane once its process exits, showing `message` in it. Returns
/// false, having set nothing, when the pane no longer runs `pane_pid`.
pub(crate) fn keep_dead_pane_for_socket(
    socket_path: Option<&str>,
    pane_id: &str,
    pane_pid: u32,
    message: &str,
) -> Result<bool> {
    let args = keep_dead_pane_args(pane_id, pane_pid, message)?;
    run_tmux_output_for_socket(socket_path, &args).map(|output| output != PANE_CHANGED)
}

fn keep_dead_pane_args(pane_id: &str, pane_pid: u32, message: &str) -> Result<Vec<String>> {
    // Both are read back by tmux's command parser.
    if !is_safe_pane_id(pane_id) || message.contains('\'') {
        return Err(TmuxError::Internal("invalid dead pane setting".to_string()));
    }
    Ok([
        "if-shell",
        "-F",
        "-t",
        pane_id,
        &format!("#{{==:#{{pane_pid}},{pane_pid}}}"),
        &format!(
            "set-option -p -t {pane_id} remain-on-exit on ; \
             set-option -p -t {pane_id} remain-on-exit-format '{message}'"
        ),
        &format!("display-message -p '{PANE_CHANGED}'"),
    ]
    .map(str::to_owned)
    .into())
}

/// Clears the pane's own `remain-on-exit` settings so that the window or global
/// ones apply again.
pub(crate) fn unset_keep_dead_pane_for_socket(
    socket_path: Option<&str>,
    pane_id: &str,
) -> Result<()> {
    // The first `;` has no command before it.
    run_tmux_for_socket(socket_path, &unset_keep_dead_pane_args(pane_id)[1..])
}

fn unset_keep_dead_pane_args(pane_id: &str) -> Vec<OsString> {
    ["remain-on-exit", "remain-on-exit-format"]
        .into_iter()
        .flat_map(|option| [";", "set-option", "-p", "-u", "-q", "-t", pane_id, option])
        .map(OsString::from)
        .collect()
}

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
    args.extend(unset_keep_dead_pane_args(pane_id));
    args
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    #[test]
    fn parses_pane_states() {
        let output = indoc! {"
            %1\t0\t7101\t/dev/ttys001\t0\tsession-cedar\t
            %2\t1\t\t/dev/ttys002\t2\t\tsession-maple
            %3\t0\t7103\t/dev/ttys003\t
        "};
        let pane = |dead, pid, tty: &str, viewed, session_id: Option<&str>| PaneState {
            dead,
            pid,
            tty: tty.to_owned(),
            viewed,
            session_id: session_id.map(str::to_owned),
        };

        assert_eq!(
            parse_pane_states(output),
            HashMap::from([
                (
                    "%1".to_owned(),
                    pane(
                        false,
                        Some(7101),
                        "/dev/ttys001",
                        false,
                        Some("session-cedar")
                    ),
                ),
                (
                    "%2".to_owned(),
                    pane(true, None, "/dev/ttys002", true, Some("session-maple")),
                ),
                (
                    "%3".to_owned(),
                    pane(false, Some(7103), "/dev/ttys003", true, None),
                ),
            ]),
        );
    }

    #[test]
    fn keeps_a_dead_pane_only_while_it_runs_the_same_process() {
        assert_eq!(
            keep_dead_pane_args("%4", 7101, "Resume it from `a agent watch`.")
                .map_err(|error| error.to_string()),
            Ok([
                "if-shell",
                "-F",
                "-t",
                "%4",
                "#{==:#{pane_pid},7101}",
                "set-option -p -t %4 remain-on-exit on ; \
                 set-option -p -t %4 remain-on-exit-format 'Resume it from `a agent watch`.'",
                "display-message -p '__ARMYKNIFE_PANE_PROCESS_CHANGED__'",
            ]
            .map(str::to_owned)
            .to_vec()),
        );
    }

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
