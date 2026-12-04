//! Blocking wait for a process exit or a directory change, event-driven where the OS allows it.

use std::fs;
use std::io;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use super::is_process_alive;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use super::process_start_time_matches;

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
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::ptr;

    let pid = libc::pid_t::try_from(pid)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "PID is out of range"))?;
    // SAFETY: `kqueue` takes no arguments and returns a new descriptor or -1.
    let raw = unsafe { libc::kqueue() };
    if raw == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` was just created and nothing else owns it; `OwnedFd` closes it.
    let kq = unsafe { OwnedFd::from_raw_fd(raw) };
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
        if !exited.is_empty() {
            return Wake::Exited(exited);
        }
        if dir_changed(dir, known_entries) {
            return Wake::DirChanged;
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
fn register_kevent(kq: std::os::fd::RawFd, change: &libc::kevent) -> io::Result<()> {
    // SAFETY: `change` is a valid one-element changelist and no eventlist is requested.
    let result = unsafe { libc::kevent(kq, change, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn wait_with_kqueue(
    pids: &[u32],
    dir: &Path,
    known_entries: &[String],
    timeout: Option<Duration>,
) -> io::Result<Wake> {
    use std::fs::File;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::ptr;

    // SAFETY: `kqueue` takes no arguments and returns a new descriptor or -1.
    let raw = unsafe { libc::kqueue() };
    if raw == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` was just created and nothing else owns it; `OwnedFd` closes it.
    let kq = unsafe { OwnedFd::from_raw_fd(raw) };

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
        match register_kevent(kq.as_raw_fd(), &change) {
            Ok(()) => {}
            // ESRCH means the process exited before it could be registered.
            Err(error) if error.raw_os_error() == Some(libc::ESRCH) => exited.push(pid),
            Err(error) => return Err(error),
        }
    }
    if !exited.is_empty() {
        return Ok(Wake::Exited(exited));
    }
    if dir_changed(dir, known_entries) {
        return Ok(Wake::DirChanged);
    }

    // Room for one event per pid plus the directory, so a batch of exits is reported together.
    let mut events = vec![new_kevent(0, 0, 0, 0); pids.len() + 1];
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
                kq.as_raw_fd(),
                ptr::null(),
                0,
                events.as_mut_ptr(),
                capacity,
                timespec.as_ref().map_or(ptr::null(), ptr::from_ref),
            )
        };
        match ready {
            -1 => {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
            0 => return Ok(Wake::TimedOut),
            ready => {
                let exited = events
                    .iter()
                    .take(ready as usize)
                    .filter(|event| event.filter == libc::EVFILT_PROC)
                    .map(|event| event.ident as u32)
                    .collect::<Vec<_>>();
                // Only the directory watch is left when no process exited.
                return Ok(if exited.is_empty() {
                    Wake::DirChanged
                } else {
                    Wake::Exited(exited)
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::io::Read;
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::thread::JoinHandle;

    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use crate::infra::process::process_start_time;

    use super::*;

    type Wait = fn(&[u32], &Path, &[String], Option<Duration>) -> Wake;

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn process_exit_event_wait_times_out_for_the_current_process() {
        assert_eq!(
            wait_for_process_exit_event(std::process::id(), None, Some(Duration::from_millis(10)))
                .map_err(|error| error.to_string()),
            Ok(false),
        );
    }

    const EXIT_WAIT_CHILD_ENV: &str = "ARMYKNIFE_EXIT_WAIT_CHILD";

    #[test]
    fn process_exit_event_child_waits_for_stdin() {
        if std::env::var_os(EXIT_WAIT_CHILD_ENV).is_none() {
            return;
        }
        let mut stdin = std::io::stdin().lock();
        let mut input = Vec::new();
        stdin
            .read_to_end(&mut input)
            .expect("child stdin should reach EOF");
    }

    struct HeldTestChild {
        child: Child,
        stdin: Option<ChildStdin>,
    }

    impl HeldTestChild {
        fn spawn() -> Self {
            let executable = std::env::current_exe().expect("test executable path should exist");
            let mut child = Command::new(executable)
                .arg("process_exit_event_child_waits_for_stdin")
                .env(EXIT_WAIT_CHILD_ENV, "1")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("test process should spawn");
            let stdin = child.stdin.take();
            Self { child, stdin }
        }

        fn release(&mut self) {
            drop(self.stdin.take());
        }
    }

    impl Drop for HeldTestChild {
        fn drop(&mut self) {
            self.release();
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[rstest]
    #[case::exits_while_watched(false)]
    #[case::already_exited(true)]
    fn process_exit_event_wait_reports_a_child_exit(#[case] already_exited: bool) {
        let mut child = HeldTestChild::spawn();
        let pid = child.child.id();
        let start_time =
            process_start_time(pid).expect("child process identity should be available");
        if already_exited {
            child.release();
            child.child.wait().expect("child should exit");
        }
        let releaser = if already_exited {
            None
        } else {
            let mut stdin = child.stdin.take();
            Some(thread::spawn(move || {
                thread::sleep(Duration::from_millis(50));
                drop(stdin.take());
            }))
        };

        let result =
            wait_for_process_exit_event(pid, Some(&start_time), Some(Duration::from_secs(10)))
                .map_err(|error| error.to_string());
        if let Some(releaser) = releaser {
            releaser.join().expect("child releaser should finish");
        }
        child.child.wait().expect("child should be reaped");

        assert_eq!(result, Ok(true));
    }

    #[cfg(target_os = "macos")]
    fn wait_with_kqueue_only(
        pids: &[u32],
        dir: &Path,
        known_entries: &[String],
        timeout: Option<Duration>,
    ) -> Wake {
        wait_with_kqueue(pids, dir, known_entries, timeout)
            .expect("kqueue should be usable in tests")
    }

    #[fixture]
    fn dir() -> TempDir {
        TempDir::new().expect("temporary directory should be created")
    }

    /// A `sh` child that exits once its stdin closes. A thread reaps it so the
    /// pid disappears like a normal process's instead of lingering as a zombie,
    /// which `kill(pid, 0)` still reports alive.
    struct Holdable {
        pid: u32,
        stdin: Option<ChildStdin>,
        reaper: Option<JoinHandle<io::Result<()>>>,
    }

    impl Holdable {
        // Spawns a real process: only an actual exit can trigger the OS exit notification under test.
        fn spawn() -> Self {
            let mut child: Child = Command::new("sh")
                .args(["-c", "read _"])
                .stdin(Stdio::piped())
                .spawn()
                .expect("sh should spawn");
            let pid = child.id();
            let stdin = child.stdin.take();
            Self {
                pid,
                stdin,
                reaper: Some(thread::spawn(move || child.wait().map(|_| ()))),
            }
        }

        fn release(&mut self) {
            drop(self.stdin.take());
            if let Some(reaper) = self.reaper.take() {
                reaper
                    .join()
                    .expect("reaper should not panic")
                    .expect("child should be reaped");
            }
        }
    }

    impl Drop for Holdable {
        fn drop(&mut self) {
            self.release();
        }
    }

    #[rstest]
    #[case::default(wait_for_exit_or_dir_change as Wait)]
    #[case::polling(poll_for_exit_or_dir_change as Wait)]
    #[cfg_attr(target_os = "macos", case::kqueue(wait_with_kqueue_only as Wait))]
    fn times_out_when_nothing_happens(#[case] wait: Wait, dir: TempDir) {
        let held = Holdable::spawn();

        assert_eq!(
            wait(
                &[held.pid],
                dir.path(),
                &[],
                Some(Duration::from_millis(100))
            ),
            Wake::TimedOut,
        );
    }

    #[rstest]
    #[case::default(wait_for_exit_or_dir_change as Wait)]
    #[case::polling(poll_for_exit_or_dir_change as Wait)]
    #[cfg_attr(target_os = "macos", case::kqueue(wait_with_kqueue_only as Wait))]
    fn reports_the_pid_that_exits_and_leaves_the_others_alone(#[case] wait: Wait, dir: TempDir) {
        let survivor = Holdable::spawn();
        let mut leaver = Holdable::spawn();
        let (survivor_pid, leaver_pid) = (survivor.pid, leaver.pid);
        let releaser = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            leaver.release();
        });

        let wake = wait(
            &[survivor_pid, leaver_pid],
            dir.path(),
            &[],
            Some(Duration::from_secs(30)),
        );
        releaser.join().expect("releaser should not panic");

        assert_eq!(
            (wake, is_process_alive(survivor_pid)),
            (Wake::Exited(vec![leaver_pid]), true),
        );
    }

    #[rstest]
    #[case::default(wait_for_exit_or_dir_change as Wait)]
    #[case::polling(poll_for_exit_or_dir_change as Wait)]
    #[cfg_attr(target_os = "macos", case::kqueue(wait_with_kqueue_only as Wait))]
    fn returns_immediately_for_a_pid_that_is_already_gone(#[case] wait: Wait, dir: TempDir) {
        let mut gone = Holdable::spawn();
        gone.release();

        assert_eq!(
            wait(&[gone.pid], dir.path(), &[], Some(Duration::from_secs(30))),
            Wake::Exited(vec![gone.pid]),
        );
    }

    #[rstest]
    #[case::default(wait_for_exit_or_dir_change as Wait)]
    #[case::polling(poll_for_exit_or_dir_change as Wait)]
    #[cfg_attr(target_os = "macos", case::kqueue(wait_with_kqueue_only as Wait))]
    fn returns_immediately_for_a_pid_that_cannot_be_a_process(
        #[case] wait: Wait,
        #[values(0, u32::MAX)] pid: u32,
        dir: TempDir,
    ) {
        assert_eq!(
            wait(&[pid], dir.path(), &[], Some(Duration::from_secs(30))),
            Wake::Exited(vec![pid]),
        );
    }

    #[rstest]
    #[case::default(wait_for_exit_or_dir_change as Wait)]
    #[case::polling(poll_for_exit_or_dir_change as Wait)]
    #[cfg_attr(target_os = "macos", case::kqueue(wait_with_kqueue_only as Wait))]
    fn wakes_when_an_entry_is_added_while_waiting(#[case] wait: Wait, dir: TempDir) {
        let held = Holdable::spawn();
        let new_entry = dir.path().join("4242");
        let adder = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            fs::write(new_entry, "").expect("entry should be written");
        });

        let wake = wait(&[held.pid], dir.path(), &[], Some(Duration::from_secs(30)));
        adder.join().expect("adder should not panic");

        assert_eq!(wake, Wake::DirChanged);
    }

    #[rstest]
    #[case::default(wait_for_exit_or_dir_change as Wait)]
    #[case::polling(poll_for_exit_or_dir_change as Wait)]
    #[cfg_attr(target_os = "macos", case::kqueue(wait_with_kqueue_only as Wait))]
    fn reports_a_change_made_before_the_wait_started(#[case] wait: Wait, dir: TempDir) {
        let held = Holdable::spawn();
        fs::write(dir.path().join("4242"), "").expect("entry should be written");

        assert_eq!(
            wait(&[held.pid], dir.path(), &[], Some(Duration::from_secs(30))),
            Wake::DirChanged,
        );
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
            fs::write(dir.path().join(file), "").expect("entry should be written");
        }

        assert_eq!(
            dir_entry_names(&dir.path().join(subdir)).map_err(|error| error.kind()),
            expected,
        );
    }
}
