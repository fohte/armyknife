//! Real child processes for tests that wait on a process exit.

use std::thread::{self, JoinHandle};

/// Forks a child that exits after `delay_ms`, and leaves reaping it to the caller.
pub(crate) fn fork_exiting_child(delay_ms: libc::c_int) -> u32 {
    // SAFETY: the forked child only calls `poll` and `_exit`, which do not touch Rust runtime
    // state inherited from the multithreaded test process.
    let pid = unsafe { libc::fork() };
    assert!(pid >= 0, "child process should fork");
    if pid == 0 {
        // SAFETY: `poll` without descriptors only sleeps.
        unsafe {
            libc::poll(std::ptr::null_mut(), 0, delay_ms);
            libc::_exit(0);
        }
    }
    u32::try_from(pid).expect("child pid should fit in u32")
}

/// Forks a child that exits after `delay_ms`. A thread reaps it, because `kill(pid, 0)` reports an
/// unreaped child as alive.
pub(crate) fn spawn_exiting_child(delay_ms: libc::c_int) -> (u32, JoinHandle<()>) {
    let child = fork_exiting_child(delay_ms);
    let pid = libc::pid_t::try_from(child).expect("child pid should fit in pid_t");
    let reaper = thread::spawn(move || {
        // SAFETY: this thread is the only one that waits for the child.
        unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) };
    });
    (child, reaper)
}

/// Blocks until the child `pid` exits, leaving it unreaped.
pub(crate) fn wait_until_zombie(pid: u32) {
    // SAFETY: all zeroes is a valid `siginfo_t`.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: `info` outlives the call.
    let waited =
        unsafe { libc::waitid(libc::P_PID, pid, &mut info, libc::WEXITED | libc::WNOWAIT) };
    assert_eq!(waited, 0, "child should exit");
}
