//! Stopping processes and their descendants: SIGTERM, a grace period, then SIGKILL.

use std::io;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

use super::close::SIGTERM_GRACE_PERIOD;
use crate::infra::process::{
    child_pid_lookup, process_start_info, process_start_time, process_started_after,
    send_signal_to_process, wait_for_process_exit_event,
};

// How long a detached process has to disappear after SIGKILL.
const KILLED_PROCESS_WAIT: Duration = Duration::from_secs(1);

/// How processes are stopped.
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

pub(super) struct Process {
    pid: u32,
    start_time: String,
}

/// The process that `pid` named when it was recorded, if it is still there. One that started
/// after `recorded_at` has reused the ID.
pub(super) fn recorded_process(pid: u32, recorded_at: DateTime<Utc>) -> Option<Process> {
    // 0 and 1 would walk, and signal, every process.
    if pid <= 1 {
        return None;
    }
    let info = process_start_info(pid)?;
    (!process_started_after(info.started_at, recorded_at)).then_some(Process {
        pid,
        start_time: info.token,
    })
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
        let tree = process_tree(vec![shell_pid]);
        self.terminate(&[group], tree);
    }

    /// Like [`Stop::stop_tree`], for processes that the caller did not start. A process in
    /// `processes` that leads a group takes the group with it, in the order given. Returns
    /// whether all of them and their descendants exited.
    pub(super) fn stop_detached(&self, processes: &[Process]) -> bool {
        let groups = processes
            .iter()
            .filter_map(|process| {
                let pid = libc::pid_t::try_from(process.pid).ok()?;
                // SAFETY: getpgid only reads the group of a PID.
                (unsafe { libc::getpgid(pid) } == pid).then_some(pid)
            })
            .collect::<Vec<_>>();
        let tree = process_tree(processes.iter().map(|process| process.pid).collect());
        let killed = self.terminate(&groups, tree);
        // Members whose parent had already exited are not in the tree.
        for group in groups {
            // SAFETY: kill does not access memory. The group ID stays ours while the group has
            // members; one that emptied during the grace period is assumed not to be reused.
            let _ = unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        let deadline = Instant::now() + KILLED_PROCESS_WAIT;
        killed.iter().all(|process| exited_by(process, deadline))
    }

    /// Returns the processes that had to be sent SIGKILL.
    fn terminate(&self, groups: &[libc::pid_t], mut tree: Vec<Process>) -> Vec<Process> {
        for &group in groups {
            // SAFETY: the caller verified that `group` names the process group to stop.
            let _ = unsafe { libc::kill(-group, libc::SIGTERM) };
        }
        for process in &tree {
            let outside_groups = libc::pid_t::try_from(process.pid)
                // SAFETY: getpgid only reads the group of a PID.
                .is_ok_and(|pid| !groups.contains(&unsafe { libc::getpgid(pid) }));
            if outside_groups {
                self.signal(process, libc::SIGTERM);
            }
        }
        let deadline = Instant::now() + self.grace;
        tree.retain(|process| !exited_by(process, deadline));
        // The ones left may have started more processes since the first walk.
        let left = process_tree(tree.iter().map(|process| process.pid).collect());
        for process in &left {
            self.signal(process, libc::SIGKILL);
        }
        left
    }

    fn signal(&self, process: &Process, signal: i32) {
        if let Err(error) = (self.send_signal)(process.pid, &process.start_time, signal) {
            tracing::warn!(pid = process.pid, signal, %error, "failed to stop a command process");
        }
    }
}

fn exited_by(process: &Process, deadline: Instant) -> bool {
    let remaining = deadline.saturating_duration_since(Instant::now());
    wait_for_process_exit_event(process.pid, Some(&process.start_time), Some(remaining))
        .unwrap_or(false)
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
