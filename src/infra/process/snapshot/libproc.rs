//! Builds the snapshot from libproc and sysctl without spawning `ps`, keeping
//! the `comm` and `args` values that macOS `ps` prints.

use std::collections::HashMap;

use super::super::ancestry::process_argv;
use super::{ProcessRow, ProcessSnapshot};

impl ProcessSnapshot {
    /// Captures process topology.
    /// Returns `None` if the processes cannot be listed.
    pub fn capture() -> Option<Self> {
        let (rows, _) = read_process_table(&list_pids()?)?;
        Some(Self::from_process_rows(rows))
    }

    /// Captures process topology and command lines for session-id lookups.
    pub(crate) fn capture_with_command_lines() -> Option<Self> {
        Self::capture_pids_with_command_lines(&list_pids()?)
    }

    fn capture_pids_with_command_lines(pids: &[libc::pid_t]) -> Option<Self> {
        let (rows, command_lines) = read_process_table(pids)?;
        let mut snapshot = Self::from_process_rows(rows);
        snapshot.set_command_lines(command_lines);
        Some(snapshot)
    }

    /// Process groups come with every row, so this is the same capture.
    pub(super) fn capture_with_command_lines_and_groups() -> Option<Self> {
        Self::capture_with_command_lines()
    }
}

fn read_process_table(pids: &[libc::pid_t]) -> Option<(Vec<ProcessRow>, HashMap<u32, String>)> {
    // SAFETY: `geteuid` has no preconditions.
    let euid = unsafe { libc::geteuid() };
    let mut rows = Vec::new();
    let mut command_lines = HashMap::new();
    for &pid in pids {
        // `ps -A` omits the kernel's pid 0.
        let Some(unsigned_pid) = u32::try_from(pid).ok().filter(|&pid| pid != 0) else {
            continue;
        };
        let info = match read_short_info(pid) {
            Ok(info) => info,
            // The process exited after it was listed.
            Err(error) if error.raw_os_error() == Some(libc::ESRCH) => continue,
            // A partial table would hide processes from the deletion safety checks.
            Err(_) => return None,
        };
        let zombie = info.pbsi_status == libc::SZOMB;
        let argv = if zombie { None } else { process_argv(pid) };
        let (comm, command_line) = ps_names(
            zombie,
            argv.as_deref(),
            &process_name(&info.pbsi_comm),
            info.pbsi_uid != euid,
        );
        command_lines.insert(unsigned_pid, command_line);
        rows.push(ProcessRow {
            pid: unsigned_pid,
            ppid: info.pbsi_ppid,
            comm,
            pgid: libc::pid_t::try_from(info.pbsi_pgid).ok(),
        });
    }
    Some((rows, command_lines))
}

fn list_pids() -> Option<Vec<libc::pid_t>> {
    // SAFETY: a null buffer of size 0 only asks for the number of processes.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    // Leaves room for processes started between the two calls.
    let mut pids: Vec<libc::pid_t> = vec![0; usize::try_from(count).ok()? * 2];
    // SAFETY: `pids` provides the writable bytes passed as the buffer size.
    let count = unsafe {
        libc::proc_listallpids(
            pids.as_mut_ptr().cast(),
            std::mem::size_of_val(pids.as_slice()) as libc::c_int,
        )
    };
    let count = usize::try_from(count).ok().filter(|&count| count > 0)?;
    pids.truncate(count);
    // Lookups take the first matching sibling, and `ps` lists a terminal's processes by pid.
    pids.sort_unstable();
    Some(pids)
}

/// Unlike `PROC_PIDTBSDINFO`, this flavor can also read other users' processes.
fn read_short_info(pid: libc::pid_t) -> std::io::Result<libc::proc_bsdshortinfo> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdshortinfo>::zeroed();
    let size = std::mem::size_of::<libc::proc_bsdshortinfo>() as libc::c_int;
    // SAFETY: `info` points to writable storage of `size` bytes. An `arg` of 1
    // includes zombies.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDT_SHORTBSDINFO,
            1,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if written != size {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `proc_pidinfo` filled the entire struct as checked above.
    Ok(unsafe { info.assume_init() })
}

fn process_name(comm: &[libc::c_char]) -> String {
    let bytes = comm
        .iter()
        .map(|&byte| byte as u8)
        .take_while(|&byte| byte != 0)
        .collect::<Vec<_>>();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Returns `(comm, command line)` as `ps -o comm=` and `ps -ww -o args=` print them.
fn ps_names(
    zombie: bool,
    argv: Option<&[String]>,
    name: &str,
    other_user: bool,
) -> (String, String) {
    if zombie {
        return ("<defunct>".to_string(), "<defunct>".to_string());
    }
    match argv.and_then(|argv| Some((argv.first()?, argv))) {
        Some((argv0, argv)) => (ps_text(argv0), ps_text(&argv.join(" "))),
        // The setuid-root `ps` can read the arguments of other users' processes,
        // and the bare name is the closest to the basename it would print.
        None if other_user => (name.to_string(), name.to_string()),
        None => (format!("({name})"), format!("({name})")),
    }
}

/// `ps` prints newlines and tabs as octal escapes, and the snapshot collapses
/// the remaining whitespace.
fn ps_text(text: &str) -> String {
    text.replace('\n', "\\012")
        .replace('\t', "\\011")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::super::super::get_process_info;
    use super::*;

    type Entry = (
        Option<u32>,
        Option<String>,
        Option<String>,
        Option<libc::pid_t>,
    );

    /// `(parent pid, comm, command line, process group)` of `pid`.
    fn entry(snapshot: &ProcessSnapshot, pid: libc::pid_t) -> Entry {
        let pid = pid as u32;
        (
            snapshot.parent_pid(pid),
            snapshot.comms.get(&pid).cloned(),
            snapshot.command_line(pid).map(str::to_string),
            snapshot.pgid(pid),
        )
    }

    fn expected_entry(pid: libc::pid_t) -> Entry {
        let info = get_process_info(pid as u32).expect("process info");
        // SAFETY: `getpgid` does not access memory through pointers.
        let pgid = unsafe { libc::getpgid(pid) };
        (
            Some(info.parent_pid),
            info.argv.first().map(|argv0| ps_text(argv0)),
            Some(ps_text(&info.argv.join(" "))),
            Some(pgid),
        )
    }

    fn current_and_parent() -> [libc::pid_t; 2] {
        // SAFETY: `getpid` and `getppid` have no preconditions.
        unsafe { [libc::getpid(), libc::getppid()] }
    }

    #[rstest]
    fn lists_the_current_process_and_its_parent_in_pid_order() {
        let mut expected = current_and_parent();
        expected.sort_unstable();

        let listed = list_pids()
            .expect("pids")
            .into_iter()
            .filter(|pid| expected.contains(pid))
            .collect::<Vec<_>>();

        assert_eq!(listed, expected);
    }

    #[rstest]
    fn captures_the_current_process_and_its_parent() {
        let pids = current_and_parent();
        let snapshot = ProcessSnapshot::capture_pids_with_command_lines(&pids).expect("snapshot");

        assert_eq!(
            pids.map(|pid| entry(&snapshot, pid)),
            pids.map(expected_entry),
        );
    }

    #[rstest]
    fn captures_a_zombie_as_defunct() {
        // SAFETY: the child only calls `_exit`, which is async-signal-safe.
        let child = unsafe { libc::fork() };
        if child == 0 {
            // SAFETY: `_exit` has no preconditions.
            unsafe { libc::_exit(0) };
        }
        assert!(child > 0, "fork failed");
        let mut status = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
        // SAFETY: `status` is writable; `WNOWAIT` leaves the exited child as a zombie.
        let waited = unsafe {
            libc::waitid(
                libc::P_PID,
                child as libc::id_t,
                status.as_mut_ptr(),
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        let snapshot = ProcessSnapshot::capture_pids_with_command_lines(&[child]);
        // SAFETY: `child` is our unreaped child, and a null status is allowed.
        unsafe { libc::waitpid(child, std::ptr::null_mut(), 0) };

        let (parent, comm, command_line, _) = entry(&snapshot.expect("snapshot"), child);
        assert_eq!(
            (waited, parent, comm, command_line),
            (
                0,
                Some(std::process::id()),
                Some("<defunct>".to_string()),
                Some("<defunct>".to_string()),
            ),
        );
    }

    #[rstest]
    #[case::argv(
        false,
        Some(vec!["/opt/tools/claude", "--resume", "session-alpha"]),
        false,
        ("/opt/tools/claude", "/opt/tools/claude --resume session-alpha"),
    )]
    #[case::control_characters_and_spaces(
        false,
        Some(vec!["/opt/My  Tools/codex", "first\nsecond\tthird", ""]),
        false,
        ("/opt/My Tools/codex", "/opt/My Tools/codex first\\012second\\011third"),
    )]
    #[case::unreadable_own_process(false, None, false, ("(claude)", "(claude)"))]
    #[case::unreadable_other_user_process(false, None, true, ("claude", "claude"))]
    #[case::zombie(true, None, false, ("<defunct>", "<defunct>"))]
    fn names_processes_like_ps(
        #[case] zombie: bool,
        #[case] argv: Option<Vec<&str>>,
        #[case] other_user: bool,
        #[case] expected: (&str, &str),
    ) {
        let argv = argv.map(|argv| argv.into_iter().map(str::to_string).collect::<Vec<_>>());

        assert_eq!(
            ps_names(zombie, argv.as_deref(), "claude", other_user),
            (expected.0.to_string(), expected.1.to_string()),
        );
    }
}
