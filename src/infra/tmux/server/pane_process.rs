//! The process a pane runs: whether it has one, what it is, and replacing it.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;

use super::super::{Result, TmuxError};
use super::{is_safe_pane_id, is_stopped_server, run_tmux_for_socket, run_tmux_output_for_socket};

/// What a pane of the default server shows about its process, its place and who
/// looks at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PaneState {
    pub dead: bool,
    pub pid: Option<u32>,
    pub tty: String,
    /// A client shows the pane's window, or tmux cannot tell.
    pub viewed: bool,
    /// The server's socket, as session records name it.
    pub socket_path: String,
    pub session_name: String,
    pub window_index: u32,
    pub pane_index: u32,
    /// The value of the agent-session option.
    pub session_id: Option<String>,
}

/// Lists every pane of the default server by its ID. A stopped server has none.
pub(crate) fn list_pane_states(
    option: &str,
    legacy_option: &str,
) -> Result<HashMap<String, PaneState>> {
    let format = format!(
        "#{{pane_id}}\t#{{pane_dead}}\t#{{pane_pid}}\t#{{pane_tty}}\t#{{window_active_clients}}\t#{{socket_path}}\t#{{session_name}}\t#{{window_index}}\t#{{pane_index}}\t#{{{option}}}\t#{{{legacy_option}}}"
    );
    match run_tmux_output_for_socket(None, &["list-panes", "-a", "-F", &format]) {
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
            let state = PaneState {
                dead: next() == "1",
                pid: next().parse().ok(),
                tty: next().to_owned(),
                viewed: next() != "0",
                socket_path: next().to_owned(),
                session_name: next().to_owned(),
                window_index: next().parse().unwrap_or_default(),
                pane_index: next().parse().unwrap_or_default(),
                session_id: [next(), next()]
                    .into_iter()
                    .find(|id| !id.is_empty())
                    .map(str::to_owned),
            };
            (pane_id, state)
        })
        .collect()
}

const PANE_KEPT: &str = "__ARMYKNIFE_PANE_KEPT__";

/// Kills a pane of the default server. Returns false, having done nothing, when
/// the pane no longer runs `pane_pid` or a client now shows its window.
pub(crate) fn kill_unviewed_pane(pane_id: &str, pane_pid: u32) -> Result<bool> {
    let args = kill_unviewed_pane_args(pane_id, pane_pid)?;
    run_tmux_output_for_socket(None, &args).map(|output| output != PANE_KEPT)
}

fn kill_unviewed_pane_args(pane_id: &str, pane_pid: u32) -> Result<Vec<String>> {
    // Read back by tmux's command parser.
    if !is_safe_pane_id(pane_id) {
        return Err(TmuxError::Internal(format!("invalid pane ID `{pane_id}`")));
    }
    Ok([
        "if-shell",
        "-F",
        "-t",
        pane_id,
        &format!("#{{&&:#{{==:#{{pane_pid}},{pane_pid}}},#{{==:#{{window_active_clients}},0}}}}"),
        &format!("kill-pane -t {pane_id}"),
        &format!("display-message -p '{PANE_KEPT}'"),
    ]
    .map(str::to_owned)
    .into())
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
    for option in ["remain-on-exit", "remain-on-exit-format"] {
        args.extend(
            [";", "set-option", "-p", "-u", "-q", "-t", pane_id, option].map(OsString::from),
        );
    }
    args
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    #[test]
    fn parses_pane_states() {
        let output = indoc! {"
            %1\t0\t7101\t/dev/ttys001\t0\t/tmp/fixture\tcedar\t1\t2\tsession-cedar\t
            %2\t1\t\t/dev/ttys002\t2\t/tmp/fixture\tmaple\t0\t0\t\tsession-maple
            %3\t0\t7103\t/dev/ttys003\t0\t/tmp/fixture\tmaple\t0\t1
        "};
        let pane = PaneState {
            dead: false,
            pid: Some(7101),
            tty: "/dev/ttys001".to_owned(),
            viewed: false,
            socket_path: "/tmp/fixture".to_owned(),
            session_name: "cedar".to_owned(),
            window_index: 1,
            pane_index: 2,
            session_id: Some("session-cedar".to_owned()),
        };

        assert_eq!(
            parse_pane_states(output),
            HashMap::from([
                ("%1".to_owned(), pane.clone()),
                (
                    "%2".to_owned(),
                    PaneState {
                        dead: true,
                        pid: None,
                        tty: "/dev/ttys002".to_owned(),
                        viewed: true,
                        session_name: "maple".to_owned(),
                        window_index: 0,
                        pane_index: 0,
                        session_id: Some("session-maple".to_owned()),
                        ..pane.clone()
                    },
                ),
                (
                    "%3".to_owned(),
                    PaneState {
                        pid: Some(7103),
                        tty: "/dev/ttys003".to_owned(),
                        session_name: "maple".to_owned(),
                        window_index: 0,
                        pane_index: 1,
                        session_id: None,
                        ..pane
                    },
                ),
            ]),
        );
    }

    #[test]
    fn kills_a_pane_only_while_it_is_unviewed_and_runs_the_same_process() {
        assert_eq!(
            kill_unviewed_pane_args("%4", 7101).map_err(|error| error.to_string()),
            Ok([
                "if-shell",
                "-F",
                "-t",
                "%4",
                "#{&&:#{==:#{pane_pid},7101},#{==:#{window_active_clients},0}}",
                "kill-pane -t %4",
                "display-message -p '__ARMYKNIFE_PANE_KEPT__'",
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
