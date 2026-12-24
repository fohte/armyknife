//! Blocking wait for a process exit or a readable descriptor.

#[cfg(target_os = "macos")]
use std::io;
use std::os::fd::RawFd;
use std::thread;
use std::time::{Duration, Instant};

use super::FALLBACK_POLL_INTERVAL;
#[cfg(target_os = "macos")]
use super::{
    new_kevent, new_kqueue, register_kevent, register_process_exit_watches, wait_for_kqueue_events,
};
use crate::infra::process::is_process_alive;

/// What ended a [`wait_for_exit_or_readable_fd`].
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FdWake {
    /// One of the pids exited. A pid that is already gone counts as exited, as does an unreaped
    /// child, which stays unreaped.
    Exited,
    Readable,
    TimedOut,
}

/// Blocks until one of `pids` exits, `fd` becomes readable, or `timeout` elapses (`None` waits
/// indefinitely). `fd` must stay open during the call.
///
/// An exit wins when both are pending, so read `fd` once more before treating the exit as final.
/// End of file can count as `Readable`, so a FIFO needs a writer held open, as a reader from
/// `open_fifo_reader` does itself.
pub(crate) fn wait_for_exit_or_readable_fd(
    pids: &[u32],
    fd: RawFd,
    timeout: Option<Duration>,
) -> FdWake {
    #[cfg(target_os = "macos")]
    {
        // Polling reaches the same answer later, so it covers a kqueue failure.
        if let Ok(wake) = wait_with_kqueue(pids, fd, timeout) {
            return wake;
        }
    }
    poll_for_exit_or_readable_fd(pids, fd, timeout)
}

#[cfg(target_os = "macos")]
fn wait_with_kqueue(pids: &[u32], fd: RawFd, timeout: Option<Duration>) -> io::Result<FdWake> {
    use std::os::fd::AsRawFd;

    let kq = new_kqueue()?;
    register_kevent(
        kq.as_raw_fd(),
        &new_kevent(fd as libc::uintptr_t, libc::EVFILT_READ, libc::EV_ADD, 0),
    )?;
    if !register_process_exit_watches(kq.as_raw_fd(), pids)?.is_empty() {
        return Ok(FdWake::Exited);
    }
    let events = wait_for_kqueue_events(kq.as_raw_fd(), pids.len() + 1, timeout)?;
    Ok(
        if events.iter().any(|event| event.filter == libc::EVFILT_PROC) {
            FdWake::Exited
        } else if events.is_empty() {
            FdWake::TimedOut
        } else {
            FdWake::Readable
        },
    )
}

fn poll_for_exit_or_readable_fd(pids: &[u32], fd: RawFd, timeout: Option<Duration>) -> FdWake {
    let deadline = timeout.map(|timeout| Instant::now() + timeout);
    loop {
        if pids
            .iter()
            .any(|&pid| !is_process_alive(pid) || is_unreaped_exit(pid))
        {
            return FdWake::Exited;
        }
        let remaining = deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
        let wait = remaining.map_or(FALLBACK_POLL_INTERVAL, |remaining| {
            remaining.min(FALLBACK_POLL_INTERVAL)
        });
        // Rounded up so that a sub-millisecond remainder does not spin.
        let wait_ms = i32::try_from(wait.as_nanos().div_ceil(1_000_000)).unwrap_or(i32::MAX);
        let mut descriptor = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `descriptor` points to one initialized pollfd for the duration of the call.
        let ready = unsafe { libc::poll(&mut descriptor, 1, wait_ms) };
        if ready > 0 && descriptor.revents & libc::POLLIN != 0 {
            return FdWake::Readable;
        }
        if remaining == Some(Duration::ZERO) {
            return FdWake::TimedOut;
        }
        if ready != 0 {
            // A hangup or a failed poll returns at once, so this sleeps to avoid spinning.
            // ast-grep-ignore: no-polling-timer
            thread::sleep(wait);
        }
    }
}

/// Whether `pid` is a child that exited and was not reaped, which `is_process_alive` reports as
/// alive. Leaves it unreaped.
fn is_unreaped_exit(pid: u32) -> bool {
    // SAFETY: all zeroes is a valid `siginfo_t`.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let options = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
    // SAFETY: `info` outlives the call, and `WNOWAIT` does not reap.
    let waited = unsafe { libc::waitid(libc::P_PID, pid, &mut info, options) };
    // SAFETY: the pid stays zero unless `waitid` reported an exit.
    waited == 0 && unsafe { info.si_pid() } != 0
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::OpenOptionsExt;

    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::*;
    use crate::shared::testing::{fork_exiting_child, spawn_exiting_child, wait_until_zombie};

    type Wait = fn(&[u32], RawFd, Option<Duration>) -> FdWake;

    #[cfg(target_os = "macos")]
    fn kqueue_only(pids: &[u32], fd: RawFd, timeout: Option<Duration>) -> FdWake {
        wait_with_kqueue(pids, fd, timeout).expect("kqueue should be usable in tests")
    }

    struct Fifo {
        _temp: TempDir,
        reader: File,
        writer: Option<File>,
    }

    #[fixture]
    fn fifo(#[default(true)] with_writer: bool) -> Fifo {
        let temp = TempDir::new().expect("temporary directory should be created");
        let path = temp.path().join("signal");
        let c_path = CString::new(path.as_os_str().as_bytes()).expect("path should have no NUL");
        // SAFETY: `c_path` is a NUL-terminated string that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        let reader = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&path)
            .expect("FIFO reader should open");
        let writer = with_writer.then(|| {
            OpenOptions::new()
                .write(true)
                .open(&path)
                .expect("FIFO writer should open")
        });
        Fifo {
            _temp: temp,
            reader,
            writer,
        }
    }

    fn thread_cpu_time() -> Duration {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `time` points to a valid writable timespec.
        assert_eq!(
            unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) },
            0
        );
        Duration::new(
            u64::try_from(time.tv_sec).expect("thread cpu time should be non-negative"),
            u32::try_from(time.tv_nsec).expect("nanoseconds should fit in u32"),
        )
    }

    #[rstest]
    #[case::default(wait_for_exit_or_readable_fd as Wait)]
    #[case::polling(poll_for_exit_or_readable_fd as Wait)]
    #[cfg_attr(target_os = "macos", case::kqueue(kqueue_only as Wait))]
    fn times_out_while_nothing_is_written(
        #[case] wait: Wait,
        #[values(true, false)] with_writer: bool,
    ) {
        let fifo = fifo(with_writer);

        assert_eq!(
            wait(
                &[],
                fifo.reader.as_raw_fd(),
                Some(Duration::from_millis(50))
            ),
            FdWake::TimedOut,
        );
    }

    #[rstest]
    #[case::default(wait_for_exit_or_readable_fd as Wait)]
    #[case::polling(poll_for_exit_or_readable_fd as Wait)]
    #[cfg_attr(target_os = "macos", case::kqueue(kqueue_only as Wait))]
    fn reports_written_data_as_readable(#[case] wait: Wait, fifo: Fifo) {
        fifo.writer
            .as_ref()
            .expect("FIFO writer should be open")
            .write_all(b"0")
            .expect("signal should be written");

        assert_eq!(
            wait(&[], fifo.reader.as_raw_fd(), Some(Duration::from_secs(2))),
            FdWake::Readable,
        );
    }

    #[rstest]
    #[case::default(wait_for_exit_or_readable_fd as Wait)]
    #[case::polling(poll_for_exit_or_readable_fd as Wait)]
    #[cfg_attr(target_os = "macos", case::kqueue(kqueue_only as Wait))]
    fn reports_a_pid_that_is_already_gone(#[case] wait: Wait, fifo: Fifo) {
        assert_eq!(
            wait(
                &[u32::MAX],
                fifo.reader.as_raw_fd(),
                Some(Duration::from_secs(2))
            ),
            FdWake::Exited,
        );
    }

    #[rstest]
    #[case::default(wait_for_exit_or_readable_fd as Wait)]
    #[case::polling(poll_for_exit_or_readable_fd as Wait)]
    #[cfg_attr(target_os = "macos", case::kqueue(kqueue_only as Wait))]
    fn reports_a_process_that_exits_during_the_wait(#[case] wait: Wait, fifo: Fifo) {
        let (pid, reaper) = spawn_exiting_child(100);

        let wake = wait(
            &[pid],
            fifo.reader.as_raw_fd(),
            Some(Duration::from_secs(5)),
        );
        reaper.join().expect("reaper should finish");

        assert_eq!(wake, FdWake::Exited);
    }

    #[rstest]
    #[case::default(wait_for_exit_or_readable_fd as Wait)]
    #[case::polling(poll_for_exit_or_readable_fd as Wait)]
    #[cfg_attr(target_os = "macos", case::kqueue(kqueue_only as Wait))]
    fn reports_an_unreaped_child_without_reaping_it(#[case] wait: Wait, fifo: Fifo) {
        let pid = fork_exiting_child(0);
        wait_until_zombie(pid);

        let wake = wait(
            &[pid],
            fifo.reader.as_raw_fd(),
            Some(Duration::from_secs(2)),
        );
        let child = libc::pid_t::try_from(pid).expect("child pid should fit in pid_t");
        // SAFETY: a null status is allowed.
        let reaped = unsafe { libc::waitpid(child, std::ptr::null_mut(), 0) };

        assert_eq!((wake, reaped), (FdWake::Exited, child));
    }

    #[rstest]
    fn polling_does_not_spin_on_a_hung_up_fifo(mut fifo: Fifo) {
        drop(fifo.writer.take());
        let cpu_time_before = thread_cpu_time();

        let wake = poll_for_exit_or_readable_fd(
            &[],
            fifo.reader.as_raw_fd(),
            Some(Duration::from_millis(200)),
        );

        assert_eq!(
            (
                wake,
                thread_cpu_time() - cpu_time_before < Duration::from_millis(100)
            ),
            (FdWake::TimedOut, true),
        );
    }
}
