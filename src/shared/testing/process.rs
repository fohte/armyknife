//! Real child processes for tests that wait on a process exit.

use std::thread::{self, JoinHandle};

/// Forks a child that exits after `delay_ms`. A thread reaps it, because `kill(pid, 0)` reports an
/// unreaped child as alive.
pub(crate) fn spawn_exiting_child(delay_ms: libc::c_int) -> (u32, JoinHandle<()>) {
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
    let reaper = thread::spawn(move || {
        // SAFETY: this thread is the only one that waits for the child.
        unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) };
    });
    (
        u32::try_from(pid).expect("child pid should fit in u32"),
        reaper,
    )
}
