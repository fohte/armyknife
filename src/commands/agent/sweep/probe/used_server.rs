//! Tells whether a session runs a server that something outside the session is
//! connected to.

use std::collections::HashSet;
use std::process::{Command, Output};
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::infra::external_tool::ExternalTool;
use crate::infra::process::run_with_timeout;

const LSOF_TIMEOUT: Duration = Duration::from_secs(5);

/// Returns whether one of `pids` serves a connection from outside them.
pub(in super::super) fn serves_outside_client(
    pids: &[u32],
    run: impl FnOnce(Command) -> std::io::Result<Output>,
) -> Result<bool> {
    if pids.is_empty() {
        return Ok(false);
    }
    let pids = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let mut command = ExternalTool::Lsof.command();
    command.args([
        "-nP",
        // A warning on stderr would make an exit status of 1 read as a failure.
        "-w",
        "-a",
        "-p",
        &pids,
        "-iTCP",
        "-sTCP:LISTEN,ESTABLISHED",
        "-Fpn",
    ]);
    Ok(has_outside_client(&lsof_output(command, run)?))
}

/// Returns what `command`, an `lsof` run, printed, unless it failed.
pub(in super::super) fn lsof_output(
    command: Command,
    run: impl FnOnce(Command) -> std::io::Result<Output>,
) -> Result<String> {
    let output = run(command).context("failed to run lsof")?;
    // lsof also exits 1, after printing what it found, when one of the pids has
    // no matching file or has exited.
    let complete =
        output.status.success() || (output.status.code() == Some(1) && output.stderr.is_empty());
    if !complete {
        bail!(
            "lsof failed: {} {}",
            output.status,
            String::from_utf8_lossy(&output.stderr),
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(in super::super) fn run_lsof(command: Command) -> std::io::Result<Output> {
    run_with_timeout(command, LSOF_TIMEOUT)
}

/// Reads `lsof -Fn` names: `address` for a listener, `local->remote` for a
/// connection. An outside client is a connection to a listening port whose
/// other end is not listed.
fn has_outside_client(output: &str) -> bool {
    let mut listening_ports = HashSet::new();
    // A server's connections all share its local address.
    let mut connections = HashSet::new();
    for name in output.lines().filter_map(|line| line.strip_prefix('n')) {
        match name.split_once("->") {
            Some(ends) => {
                connections.insert(ends);
            }
            None => {
                listening_ports.insert(port(name));
            }
        }
    }
    connections.iter().any(|&(local, remote)| {
        listening_ports.contains(port(local)) && !connections.contains(&(remote, local))
    })
}

fn port(address: &str) -> &str {
    address.rsplit_once(':').map_or(address, |(_, port)| port)
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    use indoc::indoc;
    use rstest::rstest;

    use super::*;

    const OUTSIDE_CLIENT: &str = indoc! {"
        p20
        f3
        n127.0.0.1:3000
        f4
        n127.0.0.1:3000->127.0.0.1:51000
    "};

    #[rstest]
    #[case::outside_client(OUTSIDE_CLIENT, true)]
    #[case::wildcard_listener(
        indoc! {"
            p20
            n*:3000
            n[::1]:3000->[::1]:51000
        "},
        true,
    )]
    #[case::listener_only(
        indoc! {"
            p20
            n127.0.0.1:3000
        "},
        false,
    )]
    #[case::client_in_the_session(
        indoc! {"
            p20
            n127.0.0.1:3000
            n127.0.0.1:3000->127.0.0.1:51000
            p21
            n127.0.0.1:51000->127.0.0.1:3000
        "},
        false,
    )]
    #[case::clients_in_and_outside_the_session(
        indoc! {"
            p20
            n127.0.0.1:3000
            n127.0.0.1:3000->127.0.0.1:51000
            n127.0.0.1:3000->127.0.0.1:52000
            p21
            n127.0.0.1:52000->127.0.0.1:3000
        "},
        true,
    )]
    #[case::outgoing_connection(
        indoc! {"
            p20
            n127.0.0.1:51000->127.0.0.1:5432
        "},
        false,
    )]
    #[case::nothing("", false)]
    fn finds_clients_from_outside_the_session(#[case] output: &str, #[case] expected: bool) {
        assert_eq!(has_outside_client(output), expected);
    }

    #[rstest]
    #[case::success(0, "", Some(true))]
    #[case::some_pid_without_a_socket(1, "", Some(true))]
    #[case::error(1, "lsof: sample error", None)]
    #[case::other_exit_code(2, "", None)]
    fn reads_the_output_only_of_a_complete_run(
        #[case] exit_code: i32,
        #[case] stderr: &str,
        #[case] expected: Option<bool>,
    ) {
        let used = serves_outside_client(&[20, 21], |_| {
            Ok(Output {
                status: ExitStatus::from_raw(exit_code << 8),
                stdout: OUTSIDE_CLIENT.into(),
                stderr: stderr.into(),
            })
        });

        assert_eq!(used.ok(), expected);
    }

    #[rstest]
    fn does_not_run_lsof_without_processes() {
        let used = serves_outside_client(&[], |_| Err(std::io::Error::other("lsof was run")));

        assert_eq!(used.ok(), Some(false));
    }
}
