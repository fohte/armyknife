use std::io;

#[cfg(any(target_os = "linux", target_os = "macos"))]
use super::process_start_time_matches;

/// Sends a signal only while the PID still identifies the recorded process.
pub(crate) fn send_signal_to_process(
    pid: u32,
    expected_start_time: &str,
    signal: i32,
) -> io::Result<bool> {
    #[cfg(target_os = "linux")]
    {
        send_signal_with_pidfd(pid, expected_start_time, signal)
    }
    #[cfg(target_os = "macos")]
    {
        send_signal_with_kill(pid, expected_start_time, signal)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (pid, expected_start_time, signal);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "identity-checked process signaling is not supported on this platform",
        ))
    }
}

#[cfg(target_os = "linux")]
fn send_signal_with_pidfd(pid: u32, expected_start_time: &str, signal: i32) -> io::Result<bool> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::ptr;

    let pid = libc::pid_t::try_from(pid)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "PID is out of range"))?;
    // SAFETY: pidfd_open takes a PID and flags and returns a new descriptor or -1.
    let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if raw == -1 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(false);
        }
        return Err(error);
    }
    let raw = libc::c_int::try_from(raw)
        .map_err(|_| io::Error::other("pidfd descriptor is out of range"))?;
    // SAFETY: pidfd_open returned a new descriptor owned by this function.
    let pidfd = unsafe { OwnedFd::from_raw_fd(raw) };
    if !process_start_time_matches(pid as u32, expected_start_time) {
        return Ok(false);
    }
    loop {
        // SAFETY: pidfd_send_signal uses the stable process handle and a null siginfo pointer.
        let result = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                pidfd.as_raw_fd(),
                signal,
                ptr::null::<libc::siginfo_t>(),
                0,
            )
        };
        if result != -1 {
            return Ok(true);
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(false);
        }
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(target_os = "macos")]
fn send_signal_with_kill(pid: u32, expected_start_time: &str, signal: i32) -> io::Result<bool> {
    let pid = libc::pid_t::try_from(pid)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "PID is out of range"))?;
    if !process_start_time_matches(pid as u32, expected_start_time) {
        return Ok(false);
    }
    // SAFETY: the process start token was checked immediately before signaling.
    if unsafe { libc::kill(pid, signal) } == 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        return Ok(false);
    }
    Err(error)
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::send_signal_to_process;
    use crate::infra::process::process_start_time;

    #[test]
    fn identity_checked_signal_accepts_the_current_process_without_delivering_a_signal() {
        let pid = std::process::id();
        let start_time = process_start_time(pid).expect("current process identity is available");

        assert_eq!(
            send_signal_to_process(pid, &start_time, 0).map_err(|error| error.to_string()),
            Ok(true),
        );
    }
}
