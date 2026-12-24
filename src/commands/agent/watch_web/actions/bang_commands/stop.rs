use std::io;
use std::time::{Duration, Instant};

use crate::commands::agent::close::SIGTERM_GRACE_PERIOD;
use crate::infra::process::{
    child_pid_lookup, process_start_time, send_signal_to_process, wait_for_process_exit_event,
};

/// How a cancelled command is stopped.
#[derive(Clone, Copy)]
pub(super) struct Stop {
    pub(super) grace: Duration,
    pub(super) send_signal: fn(u32, &str, i32) -> io::Result<bool>,
}

impl Default for Stop {
    fn default() -> Self {
        Self {
            grace: SIGTERM_GRACE_PERIOD,
            send_signal: send_signal_to_process,
        }
    }
}

struct Process {
    pid: u32,
    start_time: String,
}

impl Stop {
    /// Sends SIGTERM to the shell's process group and to its descendants outside the group,
    /// waits for them, then sends SIGKILL to the descendants that are left. The caller kills
    /// the rest of the group, and must not have reaped the shell, so that the group ID cannot
    /// have been reused.
    pub(super) fn stop_tree(&self, shell_pid: u32) {
        let Ok(group) = libc::pid_t::try_from(shell_pid) else {
            return;
        };
        // Collected before any signal: once a parent exits, its children cannot be found.
        let mut tree = process_tree(vec![shell_pid]);
        // SAFETY: the shell was started in the process group matching its PID.
        let _ = unsafe { libc::kill(-group, libc::SIGTERM) };
        for process in &tree {
            let outside_group = libc::pid_t::try_from(process.pid)
                // SAFETY: getpgid only reads the group of a PID.
                .is_ok_and(|pid| unsafe { libc::getpgid(pid) } != group);
            if outside_group {
                self.signal(process, libc::SIGTERM);
            }
        }
        let deadline = Instant::now() + self.grace;
        tree.retain(|process| {
            let remaining = deadline.saturating_duration_since(Instant::now());
            !wait_for_process_exit_event(process.pid, Some(&process.start_time), Some(remaining))
                .unwrap_or(false)
        });
        // The ones left may have started more processes since the first walk.
        for process in process_tree(tree.iter().map(|process| process.pid).collect()) {
            self.signal(&process, libc::SIGKILL);
        }
    }

    fn signal(&self, process: &Process, signal: i32) {
        if let Err(error) = (self.send_signal)(process.pid, &process.start_time, signal) {
            tracing::warn!(pid = process.pid, signal, %error, "failed to stop a command process");
        }
    }
}

/// `pids` and all of their descendants that are still there.
fn process_tree(mut pids: Vec<u32>) -> Vec<Process> {
    let mut children = child_pid_lookup();
    let mut next = 0;
    while let Some(&pid) = pids.get(next) {
        next += 1;
        for child in children(pid) {
            if !pids.contains(&child) {
                pids.push(child);
            }
        }
    }
    pids.into_iter()
        .filter_map(|pid| {
            Some(Process {
                pid,
                start_time: process_start_time(pid)?,
            })
        })
        .collect()
}
