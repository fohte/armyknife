//! Builds the snapshot from `ps` output, for platforms without the libproc reader.

use std::collections::HashMap;

use super::{ProcessRow, ProcessSnapshot};
#[cfg(not(target_os = "macos"))]
use crate::shared::command;

#[cfg(not(target_os = "macos"))]
impl ProcessSnapshot {
    /// Captures process topology via `ps -A`.
    /// Returns `None` if `ps` fails.
    pub fn capture() -> Option<Self> {
        let text = run_ps(&["-A", "-o", "pid=,ppid=,comm="])?;
        Some(Self::from_ps_output(&text))
    }

    /// Captures process topology and command lines for session-id lookups.
    pub(crate) fn capture_with_command_lines() -> Option<Self> {
        let processes = run_ps(&["-A", "-o", "pid=,ppid=,comm="])?;
        let args = run_ps(&PS_ARGS)?;
        let mut snapshot = Self::from_ps_output(&processes);
        snapshot.set_command_lines(parse_ps_args_output(&args));
        Some(snapshot)
    }

    /// Captures command arguments for checks that distinguish subcommands sharing one executable.
    pub(super) fn capture_with_command_lines_and_groups() -> Option<Self> {
        let processes = run_ps(&["-A", "-o", "pid=,ppid=,pgid=,comm="])?;
        let args = run_ps(&PS_ARGS)?;
        let mut snapshot = Self::from_process_table(&processes, true);
        snapshot.set_command_lines(parse_ps_args_output(&args));
        Some(snapshot)
    }
}

/// `-ww` keeps `ps` from truncating the arguments to the terminal width.
#[cfg(not(target_os = "macos"))]
const PS_ARGS: [&str; 4] = ["-A", "-ww", "-o", "pid=,args="];

#[cfg(not(target_os = "macos"))]
fn run_ps(args: &[&str]) -> Option<String> {
    let output = command::new("ps").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

impl ProcessSnapshot {
    pub(super) fn from_ps_output(text: &str) -> Self {
        Self::from_process_table(text, false)
    }

    #[cfg(test)]
    pub(crate) fn from_ps_outputs_with_groups(processes: &str, args: &str) -> Self {
        let mut snapshot = Self::from_process_table(processes, true);
        snapshot.set_command_lines(parse_ps_args_output(args));
        snapshot
    }

    fn from_process_table(text: &str, includes_groups: bool) -> Self {
        let rows = text.lines().filter_map(|line| {
            let mut columns = line.split_whitespace();
            let pid = columns.next()?.parse::<u32>().ok()?;
            let ppid = columns.next()?.parse::<u32>().ok()?;
            let pgid = if includes_groups {
                let pgid = columns.next()?.parse::<libc::pid_t>().ok()?;
                Some(pgid)
            } else {
                None
            };
            let comm = columns.collect::<Vec<_>>().join(" ");
            if comm.is_empty() {
                return None;
            }
            Some(ProcessRow {
                pid,
                ppid,
                comm,
                pgid,
            })
        });
        Self::from_process_rows(rows)
    }
}

fn parse_ps_args_output(text: &str) -> HashMap<u32, String> {
    text.lines()
        .filter_map(|line| {
            let mut columns = line.split_whitespace();
            let pid = columns.next()?.parse::<u32>().ok()?;
            let args = columns.collect::<Vec<_>>().join(" ");
            (!args.is_empty()).then_some((pid, args))
        })
        .collect()
}
