use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Child, Output, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use thiserror::Error;

#[cfg(any(target_os = "linux", target_os = "macos"))]
use crate::infra::process::wait_for_process_exit_event;

pub(super) const SELF_CHECK_TIMEOUT: Duration = Duration::from_secs(120);
pub(super) const PROCESS_TERMINATION_WAIT: Duration = Duration::from_secs(1);
const PROCESS_POLL_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Debug, Error)]
#[error("{message}")]
pub(super) struct SelfCheckRejected {
    message: String,
}

impl SelfCheckRejected {
    pub(super) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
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
    let started_at = Instant::now();
    let outcome = wait_for_child(&mut child, started_at).map_err(|error| {
        rejection(
            binary,
            format!("could not wait for `doctor --self-check`: {error}"),
        )
    })?;

    let status = match outcome {
        ChildWaitOutcome::Exited(status) => status,
        ChildWaitOutcome::TimedOut {
            termination,
            exit_status,
        } => {
            let termination_message =
                timeout_termination_message(&termination, exit_status.is_some());
            let stdout = if exit_status.is_some() {
                read_capture(stdout_reader).unwrap_or_default()
            } else {
                Vec::new()
            };
            let stderr = if exit_status.is_some() {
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

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ChildWaitOutcome<T> {
    Exited(T),
    TimedOut {
        termination: std::result::Result<(), String>,
        exit_status: Option<T>,
    },
}

fn wait_for_child(
    child: &mut Child,
    started_at: Instant,
) -> io::Result<ChildWaitOutcome<std::process::ExitStatus>> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        wait_for_child_with_fallback(
            child,
            |child| {
                wait_for_child_with_events(
                    child,
                    SELF_CHECK_TIMEOUT,
                    PROCESS_TERMINATION_WAIT,
                    |child, timeout| wait_for_process_exit_event(child.id(), None, Some(timeout)),
                    Child::kill,
                    Child::wait,
                )
            },
            |child| {
                wait_for_child_with(
                    child,
                    SELF_CHECK_TIMEOUT,
                    PROCESS_TERMINATION_WAIT,
                    || started_at.elapsed(),
                    Child::try_wait,
                    Child::kill,
                    std::thread::sleep,
                )
            },
        )
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        wait_for_child_with(
            child,
            SELF_CHECK_TIMEOUT,
            PROCESS_TERMINATION_WAIT,
            || started_at.elapsed(),
            Child::try_wait,
            Child::kill,
            std::thread::sleep,
        )
    }
}

fn wait_for_child_with_fallback<P, T>(
    process: &mut P,
    wait_for_exit_event: impl FnOnce(&mut P) -> io::Result<T>,
    fallback: impl FnOnce(&mut P) -> io::Result<T>,
) -> io::Result<T> {
    match wait_for_exit_event(process) {
        Err(error) if process_exit_event_unavailable(&error) => fallback(process),
        result => result,
    }
}

fn process_exit_event_unavailable(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::Unsupported
        || error
            .raw_os_error()
            .is_some_and(|code| code == libc::ENOSYS || code == libc::EPERM)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn wait_for_child_with_events<P, T, W, K, R>(
    process: &mut P,
    timeout: Duration,
    termination_wait: Duration,
    mut wait_for_exit: W,
    mut terminate: K,
    mut reap: R,
) -> io::Result<ChildWaitOutcome<T>>
where
    W: FnMut(&mut P, Duration) -> io::Result<bool>,
    K: FnMut(&mut P) -> io::Result<()>,
    R: FnMut(&mut P) -> io::Result<T>,
{
    if wait_for_exit(process, timeout)? {
        return Ok(ChildWaitOutcome::Exited(reap(process)?));
    }

    let termination = terminate(process).map_err(|error| error.to_string());
    let exit_status = wait_for_exit(process, termination_wait)?
        .then(|| reap(process))
        .transpose()?;
    Ok(ChildWaitOutcome::TimedOut {
        termination,
        exit_status,
    })
}

pub(super) fn wait_for_child_with<P, T, N, W, K, S>(
    process: &mut P,
    timeout: Duration,
    termination_wait: Duration,
    mut elapsed: N,
    mut try_wait: W,
    mut terminate: K,
    mut sleep: S,
) -> io::Result<ChildWaitOutcome<T>>
where
    N: FnMut() -> Duration,
    W: FnMut(&mut P) -> io::Result<Option<T>>,
    K: FnMut(&mut P) -> io::Result<()>,
    S: FnMut(Duration),
{
    // Child has no timed wait API, so retain it while checking its exit state in bounded intervals.
    let started_at = elapsed();
    loop {
        if let Some(status) = try_wait(process)? {
            return Ok(ChildWaitOutcome::Exited(status));
        }
        let remaining = timeout.saturating_sub(elapsed().saturating_sub(started_at));
        if remaining.is_zero() {
            break;
        }
        // ast-grep-ignore: no-polling-timer
        sleep(PROCESS_POLL_INTERVAL.min(remaining));
    }

    let termination = terminate(process).map_err(|error| error.to_string());
    let termination_started_at = elapsed();
    loop {
        if let Some(status) = try_wait(process)? {
            return Ok(ChildWaitOutcome::TimedOut {
                termination,
                exit_status: Some(status),
            });
        }
        let remaining =
            termination_wait.saturating_sub(elapsed().saturating_sub(termination_started_at));
        if remaining.is_zero() {
            return Ok(ChildWaitOutcome::TimedOut {
                termination,
                exit_status: None,
            });
        }
        // ast-grep-ignore: no-polling-timer
        sleep(PROCESS_POLL_INTERVAL.min(remaining));
    }
}

fn timeout_termination_message(
    termination: &std::result::Result<(), String>,
    process_exited: bool,
) -> String {
    match (termination, process_exited) {
        (Ok(()), true) => "the candidate process was terminated".to_string(),
        (Ok(()), false) => "termination was sent; process exit was not confirmed".to_string(),
        (Err(error), true) => {
            format!("the candidate exited as the timeout elapsed; termination failed: {error}")
        }
        (Err(error), false) => format!("failed to terminate the candidate process: {error}"),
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
    anyhow::Error::new(SelfCheckRejected::new(format!(
        "update rejected for {}: {message}\nUse `a update --to <version> --force` to switch anyway.",
        binary.display()
    )))
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::{fixture, rstest};

    use super::{
        ChildWaitOutcome, is_self_check_unsupported_result, process_exit_event_unavailable,
        should_skip_self_check, validate_self_check_result, wait_for_child_with,
        wait_for_child_with_events, wait_for_child_with_fallback,
    };
    use std::cell::Cell;
    use std::time::Duration;

    struct FakeChild {
        termination_requested: bool,
    }

    #[fixture]
    fn child() -> FakeChild {
        FakeChild {
            termination_requested: false,
        }
    }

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
            .trim_end()
            .to_string()),
        );
    }

    #[rstest]
    fn returns_when_the_child_exits_before_timeout(mut child: FakeChild) {
        let elapsed = Cell::new(Duration::ZERO);
        let outcome = wait_for_child_with(
            &mut child,
            Duration::from_secs(1),
            Duration::from_millis(100),
            || elapsed.get(),
            |_child| Ok(Some(23_u8)),
            |child| {
                child.termination_requested = true;
                Ok(())
            },
            |duration| elapsed.set(elapsed.get() + duration),
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            (outcome, child.termination_requested, elapsed.get()),
            (Ok(ChildWaitOutcome::Exited(23)), false, Duration::ZERO,),
        );
    }

    #[rstest]
    fn timeout_terminates_the_child_and_bounds_exit_wait(mut child: FakeChild) {
        let elapsed = Cell::new(Duration::ZERO);
        let outcome = wait_for_child_with(
            &mut child,
            Duration::from_secs(1),
            Duration::from_millis(100),
            || elapsed.get(),
            |_child| Ok(None::<u8>),
            |child| {
                child.termination_requested = true;
                Ok(())
            },
            |duration| elapsed.set(elapsed.get() + duration),
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            (outcome, child.termination_requested, elapsed.get(),),
            (
                Ok(ChildWaitOutcome::TimedOut {
                    termination: Ok(()),
                    exit_status: None,
                }),
                true,
                Duration::from_millis(1_100),
            ),
        );
    }

    #[rstest]
    #[case::already_exited(
        vec![true],
        Ok(()),
        Ok(ChildWaitOutcome::Exited(23)),
        false,
        1,
        vec![Duration::from_secs(120)],
    )]
    #[case::terminated_after_timeout(
        vec![false, true],
        Ok(()),
        Ok(ChildWaitOutcome::TimedOut {
            termination: Ok(()),
            exit_status: Some(23),
        }),
        true,
        1,
        vec![Duration::from_secs(120), Duration::from_secs(1)],
    )]
    #[case::exit_not_confirmed(
        vec![false, false],
        Ok(()),
        Ok(ChildWaitOutcome::TimedOut {
            termination: Ok(()),
            exit_status: None,
        }),
        true,
        0,
        vec![Duration::from_secs(120), Duration::from_secs(1)],
    )]
    #[case::termination_failed(
        vec![false, false],
        Err("synthetic termination failure"),
        Ok(ChildWaitOutcome::TimedOut {
            termination: Err("synthetic termination failure".to_owned()),
            exit_status: None,
        }),
        true,
        0,
        vec![Duration::from_secs(120), Duration::from_secs(1)],
    )]
    fn event_wait_handles_exit_and_timeout_branches(
        #[case] waits: Vec<bool>,
        #[case] termination_result: Result<(), &'static str>,
        #[case] expected_outcome: Result<ChildWaitOutcome<u8>, String>,
        #[case] expected_termination_request: bool,
        #[case] expected_reap_count: usize,
        #[case] expected_wait_timeouts: Vec<Duration>,
    ) {
        struct FakeChild {
            waits: Vec<bool>,
            termination_requested: bool,
            termination_result: Result<(), &'static str>,
            reap_count: usize,
        }

        let mut child = FakeChild {
            waits,
            termination_requested: false,
            termination_result,
            reap_count: 0,
        };
        let mut wait_timeouts = Vec::new();
        let outcome = wait_for_child_with_events(
            &mut child,
            Duration::from_secs(120),
            Duration::from_secs(1),
            |child, timeout| {
                wait_timeouts.push(timeout);
                Ok(child.waits.remove(0))
            },
            |child| {
                child.termination_requested = true;
                child.termination_result.map_err(std::io::Error::other)
            },
            |child| {
                child.reap_count += 1;
                Ok(23)
            },
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            (
                outcome,
                child.termination_requested,
                child.reap_count,
                wait_timeouts,
            ),
            (
                expected_outcome,
                expected_termination_request,
                expected_reap_count,
                expected_wait_timeouts,
            ),
        );
    }

    #[rstest]
    #[case::unsupported_kind(std::io::Error::new(std::io::ErrorKind::Unsupported, "unsupported"))]
    #[case::missing_syscall(std::io::Error::from_raw_os_error(libc::ENOSYS))]
    #[case::permission_denied(std::io::Error::from_raw_os_error(libc::EPERM))]
    fn retries_child_wait_with_polling_when_event_wait_is_unavailable(
        mut child: FakeChild,
        #[case] event_error: std::io::Error,
    ) {
        let event_calls = Cell::new(0);
        let fallback_calls = Cell::new(0);
        let outcome = wait_for_child_with_fallback(
            &mut child,
            |_| {
                event_calls.set(event_calls.get() + 1);
                Err(event_error)
            },
            |_| {
                fallback_calls.set(fallback_calls.get() + 1);
                Ok(23_u8)
            },
        )
        .map_err(|error| error.kind());

        assert_eq!(
            (outcome, event_calls.get(), fallback_calls.get()),
            (Ok(23), 1, 1),
        );
    }

    #[rstest]
    #[case::unsupported_kind(
        std::io::Error::new(std::io::ErrorKind::Unsupported, "unsupported"),
        true
    )]
    #[case::missing_syscall(std::io::Error::from_raw_os_error(libc::ENOSYS), true)]
    #[case::permission_denied(std::io::Error::from_raw_os_error(libc::EPERM), true)]
    #[case::other_error(std::io::Error::from_raw_os_error(libc::EIO), false)]
    fn only_falls_back_for_unavailable_exit_events(
        #[case] error: std::io::Error,
        #[case] expected: bool,
    ) {
        assert_eq!(process_exit_event_unavailable(&error), expected);
    }
}
