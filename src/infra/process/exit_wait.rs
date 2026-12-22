//! Blocking waits for a process exit, a directory change, or a readable descriptor, event-driven
//! where the OS allows it.

use std::fs;
use std::io;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use super::is_process_alive;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use super::process_start_time_matches;

mod readable_fd;

pub(crate) use readable_fd::{FdWake, wait_for_exit_or_readable_fd};

/// How late the polling fallback may notice an event. Coarse on purpose:
/// callers that need prompt wake-ups run on macOS, where kqueue is used.
const FALLBACK_POLL_INTERVAL: Duration = Duration::from_millis(500);

/// What ended a [`wait_for_exit_or_dir_change`].
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Wake {
    /// These pids exited. A pid that is already gone counts as exited, so a process that
    /// dies before the wait starts is never missed.
    Exited(Vec<u32>),
    /// The entry names of the directory no longer equal the ones the caller knew.
    DirChanged,
    TimedOut,
}

pub(crate) fn process_exit_event_unavailable(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::Unsupported
        || error
            .raw_os_error()
            .is_some_and(|code| code == libc::ENOSYS || code == libc::EPERM)
}

/// Waits for one process to exit through kqueue or pidfd, without repeatedly checking its PID.
pub(crate) fn wait_for_process_exit_event(
    pid: u32,
    expected_start_time: Option<&str>,
    timeout: Option<Duration>,
) -> io::Result<bool> {
    #[cfg(target_os = "macos")]
    {
        wait_for_process_exit_with_kqueue(pid, expected_start_time, timeout)
    }
    #[cfg(target_os = "linux")]
    {
        wait_for_process_exit_with_pidfd(pid, expected_start_time, timeout)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (pid, expected_start_time, timeout);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "event-driven process exit waiting is not supported on this platform",
        ))
    }
}

#[cfg(target_os = "macos")]
fn wait_for_process_exit_with_kqueue(
    pid: u32,
    expected_start_time: Option<&str>,
    timeout: Option<Duration>,
) -> io::Result<bool> {
    use std::os::fd::AsRawFd;
    use std::ptr;

    let pid = libc::pid_t::try_from(pid)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "PID is out of range"))?;
    let kq = new_kqueue()?;
    let change = new_kevent(
        pid as libc::uintptr_t,
        libc::EVFILT_PROC,
        libc::EV_ADD | libc::EV_ONESHOT,
        libc::NOTE_EXIT,
    );
    if let Err(error) = register_kevent(kq.as_raw_fd(), &change) {
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(true);
        }
        return Err(error);
    }
    if expected_start_time
        .is_some_and(|start_time| !process_start_time_matches(pid as u32, start_time))
    {
        return Ok(true);
    }
    let mut event = new_kevent(0, 0, 0, 0);
    let timespec = timeout.map(|timeout| libc::timespec {
        tv_sec: libc::time_t::try_from(timeout.as_secs()).unwrap_or(libc::time_t::MAX),
        tv_nsec: libc::c_long::from(timeout.subsec_nanos()),
    });
    // SAFETY: `event` has room for one event and `timespec` outlives the call.
    let ready = unsafe {
        libc::kevent(
            kq.as_raw_fd(),
            ptr::null(),
            0,
            &mut event,
            1,
            timespec.as_ref().map_or(ptr::null(), ptr::from_ref),
        )
    };
    if ready == -1 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            return wait_for_process_exit_with_kqueue(pid as u32, expected_start_time, timeout);
        }
        return Err(error);
    }
    Ok(ready != 0)
}

#[cfg(target_os = "linux")]
fn wait_for_process_exit_with_pidfd(
    pid: u32,
    expected_start_time: Option<&str>,
    timeout: Option<Duration>,
) -> io::Result<bool> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    let pid = libc::pid_t::try_from(pid)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "PID is out of range"))?;
    // SAFETY: pidfd_open takes a PID and flags and returns a new descriptor or -1.
    let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if raw == -1 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(true);
        }
        return Err(error);
    }
    let raw = libc::c_int::try_from(raw)
        .map_err(|_| io::Error::other("pidfd descriptor is out of range"))?;
    // SAFETY: pidfd_open returned a new descriptor owned by this function.
    let pidfd = unsafe { OwnedFd::from_raw_fd(raw) };
    if expected_start_time
        .is_some_and(|start_time| !process_start_time_matches(pid as u32, start_time))
    {
        return Ok(true);
    }
    let timeout_ms = timeout.map_or(-1, |timeout| {
        i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX)
    });
    let mut descriptor = libc::pollfd {
        fd: pidfd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        // SAFETY: `descriptor` points to one initialized pollfd for the duration of the call.
        let ready = unsafe { libc::poll(&mut descriptor, 1, timeout_ms) };
        if ready >= 0 {
            return Ok(ready != 0);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Sorted entry names of `dir`; a missing directory has none.
pub(crate) fn dir_entry_names(dir: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut names = entries
        .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

/// Blocks until one of `pids` exits, the entries of `dir` stop matching `known_entries` (as
/// listed by [`dir_entry_names`]), or `timeout` elapses (`None` waits indefinitely).
///
/// `known_entries` is what the caller last looked at, so a change between that look and this
/// call is reported instead of lost. `dir` should exist: without it the wait is not event-driven.
pub(crate) fn wait_for_exit_or_dir_change(
    pids: &[u32],
    dir: &Path,
    known_entries: &[String],
    timeout: Option<Duration>,
) -> Wake {
    #[cfg(target_os = "macos")]
    {
        // kqueue can fail (descriptor exhaustion, a pid we may not observe, a directory we
        // cannot open); polling reaches the same answer later, so it is a safe fallback.
        if let Ok(wake) = wait_with_kqueue(pids, dir, known_entries, timeout) {
            return wake;
        }
    }
    poll_for_exit_or_dir_change(pids, dir, known_entries, timeout)
}

/// An unreadable directory never counts as changed, so it cannot wake the caller in a loop.
fn dir_changed(dir: &Path, known_entries: &[String]) -> bool {
    dir_entry_names(dir).is_ok_and(|names| names != known_entries)
}

fn wake_for_observed_changes(exited: Vec<u32>, directory_changed: bool) -> Option<Wake> {
    if !exited.is_empty() {
        Some(Wake::Exited(exited))
    } else if directory_changed {
        Some(Wake::DirChanged)
    } else {
        None
    }
}

fn poll_for_exit_or_dir_change(
    pids: &[u32],
    dir: &Path,
    known_entries: &[String],
    timeout: Option<Duration>,
) -> Wake {
    let deadline = timeout.map(|timeout| Instant::now() + timeout);
    loop {
        let exited = pids
            .iter()
            .copied()
            .filter(|&pid| !is_process_alive(pid))
            .collect::<Vec<_>>();
        if let Some(wake) = wake_for_observed_changes(exited, dir_changed(dir, known_entries)) {
            return wake;
        }
        let sleep = match deadline {
            Some(deadline) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Wake::TimedOut;
                }
                remaining.min(FALLBACK_POLL_INTERVAL)
            }
            None => FALLBACK_POLL_INTERVAL,
        };
        // This polls PID and directory state on non-macOS platforms or when kqueue cannot watch the target.
        // ast-grep-ignore: no-polling-timer
        thread::sleep(sleep);
    }
}

#[cfg(target_os = "macos")]
fn new_kevent(ident: libc::uintptr_t, filter: i16, flags: u16, fflags: u32) -> libc::kevent {
    libc::kevent {
        ident,
        filter,
        flags,
        fflags,
        data: 0,
        udata: std::ptr::null_mut(),
    }
}

#[cfg(target_os = "macos")]
fn new_kqueue() -> io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::{FromRawFd, OwnedFd};

    // SAFETY: `kqueue` takes no arguments and returns a new descriptor or -1.
    let raw = unsafe { libc::kqueue() };
    if raw == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` was just created and nothing else owns it; `OwnedFd` closes it.
    Ok(unsafe { OwnedFd::from_raw_fd(raw) })
}

#[cfg(target_os = "macos")]
fn register_kevent(kq: std::os::fd::RawFd, change: &libc::kevent) -> io::Result<()> {
    // SAFETY: `change` is a valid one-element changelist and no eventlist is requested.
    let result = unsafe { libc::kevent(kq, change, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Watches each pid for exit and returns the pids that are already gone.
#[cfg(target_os = "macos")]
fn register_process_exit_watches(kq: std::os::fd::RawFd, pids: &[u32]) -> io::Result<Vec<u32>> {
    let mut exited = Vec::new();
    for &pid in pids {
        // Mirrors `is_process_alive`: an unrepresentable or zero pid is not a live process.
        if pid == 0 || libc::pid_t::try_from(pid).is_err() {
            exited.push(pid);
            continue;
        }
        let change = new_kevent(
            pid as libc::uintptr_t,
            libc::EVFILT_PROC,
            libc::EV_ADD | libc::EV_ONESHOT,
            libc::NOTE_EXIT,
        );
        match register_kevent(kq, &change) {
            Ok(()) => {}
            // ESRCH means the process exited before it could be registered.
            Err(error) if error.raw_os_error() == Some(libc::ESRCH) => exited.push(pid),
            Err(error) => return Err(error),
        }
    }
    Ok(exited)
}

/// Returns the events `kq` reports next, or none once `timeout` elapses.
#[cfg(target_os = "macos")]
fn wait_for_kqueue_events(
    kq: std::os::fd::RawFd,
    capacity: usize,
    timeout: Option<Duration>,
) -> io::Result<Vec<libc::kevent>> {
    let mut events = vec![new_kevent(0, 0, 0, 0); capacity];
    let capacity = libc::c_int::try_from(events.len()).unwrap_or(libc::c_int::MAX);
    let deadline = timeout.map(|timeout| Instant::now() + timeout);
    loop {
        let timespec = deadline.map(|deadline| {
            let remaining = deadline.saturating_duration_since(Instant::now());
            libc::timespec {
                tv_sec: libc::time_t::try_from(remaining.as_secs()).unwrap_or(libc::time_t::MAX),
                tv_nsec: libc::c_long::from(remaining.subsec_nanos()),
            }
        });
        // SAFETY: `events` has room for `capacity` events, and `timespec` outlives the call.
        let ready = unsafe {
            libc::kevent(
                kq,
                std::ptr::null(),
                0,
                events.as_mut_ptr(),
                capacity,
                timespec
                    .as_ref()
                    .map_or(std::ptr::null(), std::ptr::from_ref),
            )
        };
        if ready >= 0 {
            events.truncate(ready as usize);
            return Ok(events);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(target_os = "macos")]
fn wait_with_kqueue(
    pids: &[u32],
    dir: &Path,
    known_entries: &[String],
    timeout: Option<Duration>,
) -> io::Result<Wake> {
    use std::fs::File;
    use std::os::fd::AsRawFd;

    let kq = new_kqueue()?;

    // The directory is registered before `known_entries` is compared below, so an entry added
    // after the caller listed it either shows up in that comparison or fires this watch.
    // Closing the handle on return drops the registration.
    let dir_handle = File::open(dir)?;
    register_kevent(
        kq.as_raw_fd(),
        &new_kevent(
            dir_handle.as_raw_fd() as libc::uintptr_t,
            libc::EVFILT_VNODE,
            libc::EV_ADD,
            libc::NOTE_WRITE | libc::NOTE_DELETE | libc::NOTE_RENAME | libc::NOTE_REVOKE,
        ),
    )?;

    let exited = register_process_exit_watches(kq.as_raw_fd(), pids)?;
    if let Some(wake) = wake_for_observed_changes(exited, dir_changed(dir, known_entries)) {
        return Ok(wake);
    }

    // Room for one event per pid plus the directory, so a batch of exits is reported together.
    let events = wait_for_kqueue_events(kq.as_raw_fd(), pids.len() + 1, timeout)?;
    if events.is_empty() {
        return Ok(Wake::TimedOut);
    }
    let exited = events
        .iter()
        .filter(|event| event.filter == libc::EVFILT_PROC)
        .map(|event| event.ident as u32)
        .collect::<Vec<_>>();
    // Only the directory watch is left when no process exited.
    let directory_changed = exited.is_empty();
    Ok(wake_for_observed_changes(exited, directory_changed).unwrap_or(Wake::TimedOut))
}

#[cfg(test)]
mod tests {
    use std::{fs, io};

    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::{Wake, dir_entry_names, process_exit_event_unavailable, wake_for_observed_changes};

    #[fixture]
    fn dir() -> TempDir {
        TempDir::new().expect("temporary directory should be created")
    }

    #[rstest]
    #[case::process_exit(vec![19], false, Some(Wake::Exited(vec![19])))]
    #[case::directory_change(vec![], true, Some(Wake::DirChanged))]
    #[case::no_change(vec![], false, None)]
    fn reports_only_observed_changes(
        #[case] exited: Vec<u32>,
        #[case] directory_changed: bool,
        #[case] expected: Option<Wake>,
    ) {
        assert_eq!(
            wake_for_observed_changes(exited, directory_changed),
            expected
        );
    }

    #[rstest]
    #[case::unsupported_kind(io::Error::new(io::ErrorKind::Unsupported, "unsupported"), true)]
    #[case::missing_syscall(io::Error::from_raw_os_error(libc::ENOSYS), true)]
    #[case::permission_denied(io::Error::from_raw_os_error(libc::EPERM), true)]
    #[case::other_error(io::Error::from_raw_os_error(libc::EIO), false)]
    fn classifies_unavailable_process_exit_events(
        #[case] error: io::Error,
        #[case] expected: bool,
    ) {
        assert_eq!(process_exit_event_unavailable(&error), expected);
    }

    #[rstest]
    #[case::sorted_entries(&["b", "a"], "", Ok(vec!["a".to_string(), "b".to_string()]))]
    #[case::missing_directory_has_none(&[], "absent", Ok(Vec::new()))]
    fn lists_entry_names(
        dir: TempDir,
        #[case] files: &[&str],
        #[case] subdir: &str,
        #[case] expected: Result<Vec<String>, io::ErrorKind>,
    ) {
        for file in files {
            fs::write(dir.path().join(file), "").unwrap();
        }

        assert_eq!(
            dir_entry_names(&dir.path().join(subdir)).map_err(|error| error.kind()),
            expected,
        );
    }
}
