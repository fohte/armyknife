#[cfg(target_os = "linux")]
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::fs;
use std::path::Path;

use super::identity::{ProcessIdentity, process_identity};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProcessInfo {
    pub(crate) parent_pid: u32,
    pub(crate) argv: Vec<String>,
}

impl ProcessInfo {
    /// Basename of `argv[0]`. On Linux this can differ from the kernel `comm`
    /// that `ps -o comm=` shows.
    pub(crate) fn name(&self) -> Option<&str> {
        Path::new(self.argv.first()?).file_name()?.to_str()
    }
}

fn process_info_if_stable(
    before: ProcessIdentity,
    argv: Vec<String>,
    after: ProcessIdentity,
) -> Option<ProcessInfo> {
    (before == after).then_some(ProcessInfo {
        parent_pid: before.parent_pid,
        argv,
    })
}

/// Reads a process's parent PID and argv without spawning a process.
pub(crate) fn get_process_info(pid: u32) -> Option<ProcessInfo> {
    #[cfg(target_os = "linux")]
    {
        let before = process_identity(pid)?;
        let cmdline = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let argv = parse_linux_process_argv(&cmdline)?;
        let after = process_identity(pid)?;
        process_info_if_stable(before, argv, after)
    }

    #[cfg(target_os = "macos")]
    {
        let process_pid = libc::pid_t::try_from(pid).ok()?;
        let before = process_identity(pid)?;
        let argv = process_argv(process_pid)?;
        let after = process_identity(pid)?;
        process_info_if_stable(before, argv, after)
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

/// Returns a lookup for the direct children of a PID, without spawning a process.
/// It may be a snapshot taken by this call (Linux), so create a new one for each walk.
pub(crate) fn child_pid_lookup() -> impl FnMut(u32) -> Vec<u32> {
    #[cfg(target_os = "linux")]
    {
        // `/proc/{pid}/task/*/children` needs `CONFIG_PROC_CHILDREN`, so group
        // every process by its parent PID instead.
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        let pids = fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok());
        for pid in pids {
            if let Some(identity) = process_identity(pid) {
                children.entry(identity.parent_pid).or_default().push(pid);
            }
        }
        move |pid| children.get(&pid).cloned().unwrap_or_default()
    }

    #[cfg(not(target_os = "linux"))]
    {
        list_child_pids
    }
}

#[cfg(target_os = "macos")]
fn list_child_pids(pid: u32) -> Vec<u32> {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return Vec::new();
    };
    // Without a buffer, this returns a count large enough for every process on the system.
    // SAFETY: a null buffer of size 0 only asks for that count.
    let capacity = unsafe { libc::proc_listchildpids(pid, std::ptr::null_mut(), 0) };
    let mut children: Vec<libc::pid_t> = vec![0; usize::try_from(capacity).unwrap_or(0)];
    // SAFETY: `children` provides the writable bytes passed as the buffer size.
    let count = unsafe {
        libc::proc_listchildpids(
            pid,
            children.as_mut_ptr().cast(),
            std::mem::size_of_val(children.as_slice()) as libc::c_int,
        )
    };
    // Unlike `proc_listpids`, this returns a number of PIDs rather than of bytes.
    children.truncate(usize::try_from(count).unwrap_or(0));
    children
        .into_iter()
        .filter_map(|child| u32::try_from(child).ok())
        .collect()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn list_child_pids(_pid: u32) -> Vec<u32> {
    Vec::new()
}

#[cfg(target_os = "macos")]
pub(super) fn process_argv(pid: libc::pid_t) -> Option<Vec<String>> {
    parse_macos_process_argv(&process_args(pid)?)
}

/// Returns the `KERN_PROCARGS2` area of `pid`. It holds the environment too,
/// which can contain secrets.
#[cfg(target_os = "macos")]
pub(super) fn process_args(pid: libc::pid_t) -> Option<Vec<u8>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size = 0;
    // SAFETY: `mib` contains the sysctl key and `size` is a valid output pointer.
    let result = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if result != 0 || size == 0 {
        return None;
    }

    let mut args = vec![0; size];
    let mut actual_size = args.len();
    // SAFETY: `mib` is valid and `args` provides `actual_size` writable bytes.
    let result = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            args.as_mut_ptr().cast(),
            &mut actual_size,
            std::ptr::null_mut(),
            0,
        )
    };
    if result != 0 || actual_size > args.len() {
        return None;
    }
    args.truncate(actual_size);
    Some(args)
}

/// Splits a `KERN_PROCARGS2` area into `argc` and the NUL-terminated strings
/// after the executable path: `argc` arguments, then the environment up to an
/// empty string. A process that rewrote its title can leave more empty strings
/// before the environment.
#[cfg(any(target_os = "macos", test))]
pub(super) fn split_macos_process_args(
    args: &[u8],
) -> Option<(usize, impl Iterator<Item = &[u8]> + Clone)> {
    let argc_size = std::mem::size_of::<i32>();
    let argc = i32::from_ne_bytes(args.get(..argc_size)?.try_into().ok()?);
    if argc <= 0 {
        return None;
    }
    let argc = usize::try_from(argc).ok()?;

    let mut offset = argc_size;
    let executable_path_len = args.get(offset..)?.iter().position(|&byte| byte == 0)?;
    offset += executable_path_len + 1;
    while args.get(offset) == Some(&0) {
        offset += 1;
    }

    let strings = args
        .get(offset..)?
        .split_inclusive(|&byte| byte == 0)
        .map_while(|string| string.strip_suffix(b"\0"));
    Some((argc, strings))
}

#[cfg(any(target_os = "macos", test))]
fn parse_macos_process_argv(args: &[u8]) -> Option<Vec<String>> {
    let (argc, strings) = split_macos_process_args(args)?;
    // A truncated argument area still identifies the process by `argv[0]`.
    let argv = strings
        .take(argc)
        .map(|arg| String::from_utf8_lossy(arg).into_owned())
        .collect::<Vec<_>>();
    argv.first()
        .is_some_and(|argv0| !argv0.is_empty())
        .then_some(argv)
}

/// Looks up the parent PID of `pid` without spawning a process.
pub fn get_parent_pid(pid: u32) -> Option<u32> {
    process_identity(pid).map(|identity| identity.parent_pid)
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_process_argv(cmdline: &[u8]) -> Option<Vec<String>> {
    let argv = cmdline
        .strip_suffix(b"\0")
        .unwrap_or(cmdline)
        .split(|&byte| byte == 0)
        .map(|arg| String::from_utf8_lossy(arg).into_owned())
        .collect::<Vec<_>>();
    argv.first()
        .is_some_and(|argv0| !argv0.is_empty())
        .then_some(argv)
}

#[cfg(test)]
mod tests {
    use super::super::identity::{ProcessIdentity, ProcessStartTime};
    use super::{ProcessInfo, process_info_if_stable};
    use rstest::rstest;

    #[rstest]
    #[case::stable_identity(
        ProcessIdentity { parent_pid: 7, start_time: ProcessStartTime::Linux(42) },
        ProcessIdentity { parent_pid: 7, start_time: ProcessStartTime::Linux(42) },
        Some(ProcessInfo { parent_pid: 7, argv: vec!["claude".to_string()] }),
    )]
    #[case::reused_pid(
        ProcessIdentity { parent_pid: 7, start_time: ProcessStartTime::Linux(42) },
        ProcessIdentity { parent_pid: 7, start_time: ProcessStartTime::Linux(43) },
        None,
    )]
    #[case::changed_parent(
        ProcessIdentity { parent_pid: 7, start_time: ProcessStartTime::Linux(42) },
        ProcessIdentity { parent_pid: 8, start_time: ProcessStartTime::Linux(42) },
        None,
    )]
    fn process_info_requires_stable_identity(
        #[case] before: ProcessIdentity,
        #[case] after: ProcessIdentity,
        #[case] expected: Option<ProcessInfo>,
    ) {
        assert_eq!(
            process_info_if_stable(before, vec!["claude".to_string()], after),
            expected,
        );
    }

    #[test]
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn get_parent_pid_reads_the_current_process_parent() {
        // SAFETY: `getppid` has no preconditions and does not access memory through pointers.
        let parent_pid = unsafe { libc::getppid() };
        assert_eq!(
            super::get_parent_pid(std::process::id()),
            u32::try_from(parent_pid).ok(),
        );
    }

    #[test]
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn get_process_info_reads_the_current_process_argv() {
        let expected_argv = std::env::args_os()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            super::get_process_info(std::process::id()).map(|info| info.argv),
            Some(expected_argv),
        );
    }

    #[test]
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn child_pid_lookup_lists_the_current_process_under_its_parent() {
        let current_pid = std::process::id();
        // SAFETY: `getppid` has no preconditions and does not access memory through pointers.
        let parent_pid = unsafe { libc::getppid() };
        let listed = super::child_pid_lookup()(u32::try_from(parent_pid).expect("parent pid"))
            .into_iter()
            // The test runner may have other children at the same time.
            .filter(|&pid| pid == current_pid)
            .collect::<Vec<_>>();
        assert_eq!(listed, vec![current_pid]);
    }
}

#[cfg(test)]
mod linux_tests {
    use super::parse_linux_process_argv;
    use rstest::rstest;

    #[rstest]
    #[case::bare_name(b"claude\0--flag\0", Some(vec!["claude", "--flag"]))]
    #[case::path_name(b"/agent/bin/codex\0--flag\0", Some(vec!["/agent/bin/codex", "--flag"]))]
    #[case::argument_with_spaces(b"codex\0two words\0", Some(vec!["codex", "two words"]))]
    #[case::empty_cmdline(b"", None)]
    #[case::empty_argv0(b"\0claude\0", None)]
    fn parse_linux_process_argv_cases(#[case] cmdline: &[u8], #[case] expected: Option<Vec<&str>>) {
        assert_eq!(
            parse_linux_process_argv(cmdline),
            expected.map(|argv| argv.into_iter().map(str::to_string).collect()),
        );
    }
}

#[cfg(test)]
mod macos_tests {
    use super::parse_macos_process_argv;
    use rstest::rstest;

    #[rstest]
    #[case::skips_exec_path_padding_and_environment(
        b"\x02\0\0\0/agent/versions/1.2.3\0\0/agent/bin/claude\0--flag\0KEY=value\0",
        Some(vec!["/agent/bin/claude", "--flag"])
    )]
    #[case::fewer_arguments_than_argc(b"\x02\0\0\0x\0a\0", Some(vec!["a"]))]
    #[case::unterminated_last_argument(b"\x02\0\0\0x\0a\0--fl", Some(vec!["a"]))]
    #[case::missing_argc(b"", None)]
    #[case::nonpositive_argc(b"\0\0\0\0", None)]
    #[case::unterminated_exec_path(b"\x01\0\0\0x", None)]
    #[case::missing_argv0(b"\x01\0\0\0x\0", None)]
    #[case::unterminated_argv0(b"\x01\0\0\0x\0a", None)]
    fn parse_macos_process_argv_cases(#[case] args: &[u8], #[case] expected: Option<Vec<&str>>) {
        assert_eq!(
            parse_macos_process_argv(args),
            expected.map(|argv| argv.into_iter().map(str::to_string).collect()),
        );
    }
}
