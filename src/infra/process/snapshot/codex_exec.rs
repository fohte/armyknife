use std::collections::HashSet;

use super::command_line::is_codex_exec_command_line;
use super::{ProcessRow, ProcessSnapshot};

impl ProcessSnapshot {
    /// Builds process topology from args output for Codex hook ancestry checks.
    pub(super) fn from_ancestor_args_output(text: &str) -> Self {
        let rows = text.lines().filter_map(|line| {
            let mut columns = line.split_whitespace();
            let pid = columns.next()?.parse::<u32>().ok()?;
            let ppid = columns.next()?.parse::<u32>().ok()?;
            let command_line = columns.collect::<Vec<_>>().join(" ");
            let executable = command_line.split_whitespace().next()?;
            Some(ProcessRow {
                pid,
                ppid,
                comm: executable.to_string(),
                command_line,
                pgid: None,
            })
        });
        Self::from_process_rows(rows)
    }

    /// Returns whether the nearest `codex` ancestor is running its exec command.
    pub(crate) fn has_codex_exec_ancestor(&self, pid: u32) -> bool {
        let mut current = pid;
        let mut visited = HashSet::from([pid]);
        while let Some(&parent) = self.parents.get(&current) {
            if !visited.insert(parent) {
                break;
            }
            if self.comm_basename(parent) == Some("codex") {
                return self
                    .command_line(parent)
                    .is_some_and(is_codex_exec_command_line);
            }
            current = parent;
        }
        false
    }
}
