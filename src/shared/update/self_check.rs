use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use thiserror::Error;

const SELF_CHECK_TIMEOUT: Duration = Duration::from_secs(120);
const PROCESS_TERMINATION_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug, Error)]
#[error("{message}")]
pub(super) struct SelfCheckRejected {
    message: String,
}

pub(super) fn should_skip_self_check(explicit_target: bool, force: bool) -> bool {
    explicit_target && force
}

pub(super) fn check_candidate(binary: &Path, explicit_target: bool, force: bool) -> Result<()> {
    if should_skip_self_check(explicit_target, force) {
        eprintln!(
            "Warning: skipping `doctor --self-check` for {} because `--force` was specified.",
            binary.display()
        );
        return Ok(());
    }

    let output = self_check_output(binary)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let result = validate_self_check_result(
        output.status.success(),
        output.status.code(),
        &stdout,
        &stderr,
    );
    result.map_err(|message| rejection(binary, message))
}

fn self_check_output(binary: &Path) -> Result<Output> {
    let stdout_file = tempfile::tempfile().context("failed to create self-check stdout file")?;
    let stderr_file = tempfile::tempfile().context("failed to create self-check stderr file")?;
    let stdout_reader = stdout_file.try_clone()?;
    let stderr_reader = stderr_file.try_clone()?;
    let mut child = crate::shared::command::new(binary)
        .args(["doctor", "--self-check"])
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout_file))
        .stderr(Stdio::from(stderr_file))
        .spawn()
        .map_err(|error| {
            rejection(
                binary,
                format!("could not start `doctor --self-check`: {error}"),
            )
        })?;
    let process_id = child.id();
    let (status_sender, status_receiver) = mpsc::channel();
    if let Err(error) = thread::Builder::new()
        .name("armyknife-self-check-wait".to_string())
        .spawn(move || {
            let _ = status_sender.send(child.wait());
        })
    {
        let termination = kill_child_process(process_id);
        return Err(rejection(
            binary,
            format!(
                "could not start the self-check wait thread: {error}; {}",
                termination_message(&termination)
            ),
        ));
    }

    let status = match status_receiver.recv_timeout(SELF_CHECK_TIMEOUT) {
        Ok(Ok(status)) => status,
        Ok(Err(error)) => {
            return Err(rejection(
                binary,
                format!("could not wait for `doctor --self-check`: {error}"),
            ));
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            return Err(rejection(
                binary,
                "self-check process status was not received".to_string(),
            ));
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            let termination = kill_child_process(process_id);
            let wait_result = status_receiver.recv_timeout(PROCESS_TERMINATION_WAIT);
            let process_exit_confirmed = wait_result.is_ok();
            let termination_message = match (&termination, wait_result) {
                (Ok(()), Ok(_)) => "the candidate process was terminated".to_string(),
                (Ok(()), Err(_)) => "SIGKILL was sent; process exit was not confirmed".to_string(),
                (Err(_), Ok(_)) => {
                    "the candidate process exited as the timeout elapsed".to_string()
                }
                (Err(error), Err(_)) => {
                    format!("failed to terminate the candidate process: {error}")
                }
            };
            let stdout = if process_exit_confirmed {
                read_capture(stdout_reader).unwrap_or_default()
            } else {
                Vec::new()
            };
            let stderr = if process_exit_confirmed {
                read_capture(stderr_reader).unwrap_or_default()
            } else {
                Vec::new()
            };
            let details = diagnostic_text(&stdout, &stderr);
            return Err(rejection(
                binary,
                format!(
                    "`doctor --self-check` timed out after {} seconds; {termination_message}.{}",
                    SELF_CHECK_TIMEOUT.as_secs(),
                    diagnostic_suffix(&details),
                ),
            ));
        }
    };

    let stdout = read_capture(stdout_reader)
        .map_err(|error| rejection(binary, format!("could not read self-check stdout: {error}")))?;
    let stderr = read_capture(stderr_reader)
        .map_err(|error| rejection(binary, format!("could not read self-check stderr: {error}")))?;
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

#[cfg(unix)]
fn kill_child_process(process_id: u32) -> io::Result<()> {
    // SAFETY: The process ID came from the child process started for this check.
    if unsafe { libc::kill(process_id as libc::pid_t, libc::SIGKILL) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(unix))]
fn kill_child_process(_process_id: u32) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "terminating a timed-out self-check is supported only on Unix",
    ))
}

fn termination_message(result: &io::Result<()>) -> String {
    match result {
        Ok(()) => "SIGKILL was sent to the candidate process".to_string(),
        Err(error) => format!("failed to terminate the candidate process: {error}"),
    }
}

fn read_capture(mut reader: File) -> io::Result<Vec<u8>> {
    reader.seek(SeekFrom::Start(0))?;
    let mut output = Vec::new();
    reader.read_to_end(&mut output)?;
    Ok(output)
}

fn validate_self_check_result(
    success: bool,
    exit_code: Option<i32>,
    stdout: &str,
    stderr: &str,
) -> std::result::Result<(), String> {
    if success {
        return Ok(());
    }

    if is_self_check_unsupported_result(exit_code, stderr) {
        return Err("the target does not support `doctor --self-check`".to_string());
    }

    let diagnostics = diagnostic_text(stdout.as_bytes(), stderr.as_bytes());
    Err(format!(
        "`doctor --self-check` failed.{}",
        diagnostic_suffix(&diagnostics),
    ))
}

fn is_self_check_unsupported_result(exit_code: Option<i32>, stderr: &str) -> bool {
    exit_code == Some(2) && stderr.contains("unexpected argument '--self-check'")
}

fn diagnostic_text(stdout: &[u8], stderr: &[u8]) -> String {
    [
        String::from_utf8_lossy(stdout).trim().to_owned(),
        String::from_utf8_lossy(stderr).trim().to_owned(),
    ]
    .into_iter()
    .filter(|text| !text.is_empty())
    .collect::<Vec<_>>()
    .join("\n")
}

fn diagnostic_suffix(diagnostics: &str) -> String {
    if diagnostics.is_empty() {
        String::new()
    } else {
        format!("\n{diagnostics}")
    }
}

fn rejection(binary: &Path, message: String) -> anyhow::Error {
    anyhow::Error::new(SelfCheckRejected {
        message: format!(
            "update rejected for {}: {message}\nUse `a update --to <version> --force` to switch anyway.",
            binary.display()
        ),
    })
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::rstest;

    use super::{
        is_self_check_unsupported_result, should_skip_self_check, validate_self_check_result,
    };

    #[rstest]
    #[case::automatic_update(false, false, false)]
    #[case::manual_latest(false, false, false)]
    #[case::manual_target_without_force(true, false, false)]
    #[case::forced_manual_target(true, true, true)]
    #[case::force_without_explicit_target(false, true, false)]
    fn force_only_skips_checks_for_explicit_targets(
        #[case] explicit_target: bool,
        #[case] force: bool,
        #[case] expected: bool,
    ) {
        assert_eq!(should_skip_self_check(explicit_target, force), expected);
    }

    #[rstest]
    #[case::legacy_clap_error(Some(2), "error: unexpected argument '--self-check' found", true)]
    #[case::failed_check(Some(1), "session database: failed", false)]
    #[case::other_usage_error(Some(2), "error: unexpected argument '--version' found", false)]
    fn recognizes_only_missing_self_check_flag(
        #[case] exit_code: Option<i32>,
        #[case] stderr: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(
            is_self_check_unsupported_result(exit_code, stderr),
            expected
        );
    }

    #[test]
    fn includes_the_failing_check_in_the_rejection() {
        assert_eq!(
            validate_self_check_result(
                false,
                Some(1),
                "session database: ok",
                "Error: configuration check failed: unknown key",
            ),
            Err(indoc! {"
                `doctor --self-check` failed.
                session database: ok
                Error: configuration check failed: unknown key
            "}
            .to_string()),
        );
    }
}
