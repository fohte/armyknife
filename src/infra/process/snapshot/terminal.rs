//! The processes that have a given terminal as their controlling one.

use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Returns their PIDs. Fails on systems other than macOS and Linux.
pub(crate) fn terminal_pids(tty: &Path) -> io::Result<Vec<u32>> {
    pids_of_device(std::fs::metadata(tty)?.rdev())
}

#[cfg(target_os = "macos")]
fn pids_of_device(device: u64) -> io::Result<Vec<u32>> {
    // From `sys/proc_info.h`; `libc` lacks it.
    const PROC_TTY_ONLY: u32 = 3;
    // shortcut: at most 64 are listed, enough to tell an idle shell from a
    // busy terminal; grow the buffer if a caller needs all of them.
    let mut pids: [libc::pid_t; 64] = [0; 64];
    // SAFETY: `pids` provides the writable bytes passed as the buffer size.
    let bytes = unsafe {
        libc::proc_listpids(
            PROC_TTY_ONLY,
            // `dev_t` is 32 bits wide.
            device as u32,
            pids.as_mut_ptr().cast(),
            std::mem::size_of_val(&pids) as libc::c_int,
        )
    };
    let bytes = usize::try_from(bytes).map_err(|_| io::Error::last_os_error())?;
    Ok(pids
        .iter()
        .take(bytes / std::mem::size_of::<libc::pid_t>())
        .filter_map(|&pid| u32::try_from(pid).ok())
        .collect())
}

#[cfg(target_os = "linux")]
fn pids_of_device(device: u64) -> io::Result<Vec<u32>> {
    let wanted = (libc::major(device), libc::minor(device));
    Ok(std::fs::read_dir("/proc")?
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        // A process that exited after it was listed is no longer on the terminal.
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/stat"))
                .is_ok_and(|stat| stat_terminal(&stat) == Some(wanted))
        })
        .collect())
}

/// Returns the `(major, minor)` of `tty_nr` in `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
fn stat_terminal(stat: &[u8]) -> Option<(u32, u32)> {
    // The command name before the last `)` may hold spaces and parentheses.
    let stat = String::from_utf8_lossy(stat);
    let tty = stat
        .rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(4)?
        .parse::<i32>()
        .ok()? as u32;
    Some(((tty >> 8) & 0xfff, (tty & 0xff) | ((tty >> 12) & 0xfff00)))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn pids_of_device(_device: u64) -> io::Result<Vec<u32>> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, OsStr};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;

    use rstest::rstest;

    use super::*;

    #[rstest]
    fn lists_the_processes_of_the_terminal() {
        let (mut master, mut slave) = (0, 0);
        // SAFETY: both pointers are writable, and the optional arguments are null.
        let opened = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(opened, 0, "openpty failed");
        // SAFETY: `openpty` returned new descriptors that nothing else owns.
        let (_master, slave) =
            unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        let mut name = [0; 128];
        // SAFETY: `name` provides the writable bytes passed as its length.
        let named = unsafe { libc::ttyname_r(slave.as_raw_fd(), name.as_mut_ptr(), name.len()) };
        assert_eq!(named, 0, "ttyname_r failed");
        // SAFETY: `ttyname_r` wrote a NUL-terminated name.
        let path = unsafe { CStr::from_ptr(name.as_ptr()) };
        let path = Path::new(OsStr::from_bytes(path.to_bytes()));
        let (mut ready, child_ready) = std::io::pipe().expect("pipe");

        // SAFETY: the child only makes system calls before it is killed.
        let child = unsafe { libc::fork() };
        if child == 0 {
            // SAFETY: `slave` and `child_ready` are open in the child.
            unsafe {
                libc::login_tty(slave.as_raw_fd());
                libc::write(child_ready.as_raw_fd(), b"x".as_ptr().cast(), 1);
                libc::pause();
                libc::_exit(0);
            }
        }
        assert!(child > 0, "fork failed");
        let waited = std::io::Read::read_exact(&mut ready, &mut [0]);
        let listed = terminal_pids(path);
        // SAFETY: `child` is our unreaped child, and a null status is allowed.
        unsafe {
            libc::kill(child, libc::SIGKILL);
            libc::waitpid(child, std::ptr::null_mut(), 0);
        }

        waited.expect("child ready");
        assert_eq!(listed.expect("terminal pids"), vec![child as u32]);
    }
}
