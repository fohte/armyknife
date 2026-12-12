use std::collections::{HashMap, HashSet};

use super::ProcessSnapshot;
use super::command_line::is_codex_exec_command_line;

impl ProcessSnapshot {
    pub(super) fn from_ps_args_output(text: &str) -> Self {
        let mut children: HashMap<u32, Vec<(u32, String)>> = HashMap::new();
        let mut parents: HashMap<u32, u32> = HashMap::new();
        let mut comms: HashMap<u32, String> = HashMap::new();
        let mut command_lines = HashMap::new();
        for line in text.lines() {
            let mut columns = line.split_whitespace();
            let Some(pid) = columns.next().and_then(|value| value.parse::<u32>().ok()) else {
                continue;
            };
            let Some(ppid) = columns.next().and_then(|value| value.parse::<u32>().ok()) else {
                continue;
            };
            let command_line = columns.collect::<Vec<_>>().join(" ");
            let Some(executable) = command_line.split_whitespace().next() else {
                continue;
            };
            let comm = executable.to_string();
            children.entry(ppid).or_default().push((pid, comm.clone()));
            parents.insert(pid, ppid);
            comms.insert(pid, comm);
            command_lines.insert(pid, command_line);
        }
        let mut snapshot = Self {
            children,
            parents,
            comms,
            command_lines,
            resume_processes: HashMap::new(),
            forked_resume_processes: HashMap::new(),
            pgids: HashMap::new(),
        };
        snapshot.index_resume_processes();
        snapshot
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
