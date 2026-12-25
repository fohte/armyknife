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
        use super::super::ancestry::{process_args, split_macos_process_args};

        let Some(args) = libc::pid_t::try_from(pid).ok().and_then(process_args) else {
            return Vec::new();
        };
        split_macos_process_args(&args)
            .map(|(argc, strings)| {
                session_ids(strings.skip(argc).take_while(|entry| !entry.is_empty()))
            })
            .unwrap_or_default()
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        Vec::new()
    }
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

    use super::session_id_env;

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
            .stdout(Stdio::null());
        let mut child = command.spawn().expect("spawn test binary");

        let ids = session_id_env(child.id());
        drop(child.stdin.take());
        child.wait().expect("wait for test binary");

        assert_eq!(ids, vec!["sample-codex", "sample-outer"]);
    }
}
