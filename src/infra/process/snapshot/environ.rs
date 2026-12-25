//! Reads which session a process was started in from its environment.

use crate::shared::env_var::PROCESS_OWNER_SESSION_ID_VARS;

/// Returns the session IDs in the environment `pid` was started with, in the
/// order of `PROCESS_OWNER_SESSION_ID_VARS`. Nothing else leaves this function,
/// as the environment of another process can contain secrets.
///
/// Empty when the environment cannot be read: the process is another user's,
/// has exited, or, on macOS with SIP, is restricted like the binaries the OS
/// ships.
pub(super) fn session_id_env(pid: u32) -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read(format!("/proc/{pid}/environ"))
            .map(|environ| session_ids(environ.split(|&byte| byte == 0)))
            .unwrap_or_default()
    }

    #[cfg(target_os = "macos")]
    {
        libc::pid_t::try_from(pid)
            .ok()
            .and_then(super::super::ancestry::process_args)
            .map(|args| macos_session_ids(&args))
            .unwrap_or_default()
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        Vec::new()
    }
}

#[cfg(any(target_os = "macos", test))]
fn macos_session_ids(args: &[u8]) -> Vec<String> {
    super::super::ancestry::split_macos_process_args(args)
        .map(|(argc, strings)| {
            // A process that rewrote its title pads the rest of its arguments with NULs.
            // shortcut: a title fewer than `argc - 1` bytes shorter than the arguments
            // leaves too few, so the first variables count as arguments and are not read.
            let environ = strings.skip(argc).skip_while(|entry| entry.is_empty());
            session_ids(environ.take_while(|entry| !entry.is_empty()))
        })
        .unwrap_or_default()
}

fn session_ids<'a>(environ: impl Iterator<Item = &'a [u8]> + Clone) -> Vec<String> {
    PROCESS_OWNER_SESSION_ID_VARS
        .iter()
        .filter_map(|name| {
            let value = environ
                .clone()
                .find_map(|entry| entry.strip_prefix(name.as_bytes())?.strip_prefix(b"="))?;
            (!value.is_empty()).then(|| String::from_utf8_lossy(value).into_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::process::Stdio;

    use rstest::rstest;

    use super::{macos_session_ids, session_id_env};

    #[rstest]
    #[case::argument_naming_a_variable_is_not_read(
        "sample\0CODEX_SESSION_ID=sample-argument\0ARMYKNIFE_SESSION_ID=sample-env\0\0",
        &["sample-env"]
    )]
    #[case::nuls_left_by_a_rewritten_title(
        "title\0\0\0\0\0\0ARMYKNIFE_SESSION_ID=sample-env\0\0",
        &["sample-env"]
    )]
    #[case::stops_at_the_end_of_the_environment(
        "sample\0--flag\0PATH=/bin\0\0ARMYKNIFE_SESSION_ID=sample-after\0",
        &[]
    )]
    fn reads_the_environment_after_two_arguments(#[case] strings: &str, #[case] expected: &[&str]) {
        let args = [
            2_i32.to_ne_bytes().as_slice(),
            b"/bin/sample\0\0",
            strings.as_bytes(),
        ]
        .concat();

        assert_eq!(macos_session_ids(&args), expected);
    }

    #[rstest]
    #[ignore = "spawned as a process to read by the test below"]
    fn process_to_read() {
        let mut input = Vec::new();
        std::io::stdin()
            .read_to_end(&mut input)
            .expect("read stdin");
    }

    #[rstest]
    fn reads_only_the_session_ids_of_a_child() {
        // The test binary, as SIP hides the environment of the OS binaries.
        let mut command =
            crate::infra::process::new_command(std::env::current_exe().expect("test binary path"));
        command
            .args([
                "--exact",
                "infra::process::snapshot::environ::tests::process_to_read",
                "--ignored",
            ])
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env("ARMYKNIFE_SESSION_ID", "sample-outer")
            .env("ARMYKNIFE_ANCESTOR_SESSION_IDS", "sample-ancestor")
            .env("CODEX_SESSION_ID", "sample-codex")
            .env("SAMPLE_TOKEN", "sample-secret")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = command.spawn().expect("spawn test binary");
        // `spawn` can return before the environment of the new image is in place.
        child
            .stdout
            .as_mut()
            .expect("piped stdout")
            .read_exact(&mut [0])
            .expect("output of the test binary");

        let ids = session_id_env(child.id());
        drop(child.stdin.take());
        child.wait().expect("wait for test binary");

        assert_eq!(ids, vec!["sample-codex", "sample-outer"]);
    }
}
