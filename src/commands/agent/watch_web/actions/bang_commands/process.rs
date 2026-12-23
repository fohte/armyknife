use std::io::ErrorKind;
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use super::super::CommandResult;
use crate::infra::process::{
    DrainDeadlineCheck, OutputTail, OutputTailOptions, read_output_tail, set_nonblocking,
};
use crate::shared::command;

const OUTPUT_TAIL_BYTES: usize = 8 * 1024;
// Detached descendants may keep inherited output pipes open after cleanup.
const OUTPUT_DRAIN_TIMEOUT: Duration = Duration::from_millis(100);
// shortcut: the process and its pipes are polled for as long as the command runs; wait on events
// instead if commands that sit idle for minutes become common.
const PROCESS_CHECK_INTERVAL: Duration = Duration::from_millis(25);

pub(in crate::commands::agent::watch_web::actions) fn execute_command(
    cwd: &std::path::Path,
    command_text: &str,
    timeout: Duration,
) -> Result<CommandResult> {
    let shell = std::env::var_os("SHELL").context("SHELL is not set")?;
    let mut process = command::new(shell);
    process
        .arg("-lc")
        .arg(command_text)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        process.process_group(0);
    }
    let mut child = process.spawn().context("failed to start login shell")?;
    let stdout = child
        .stdout
        .take()
        .context("shell stdout was not captured")?;
    let stderr = child
        .stderr
        .take()
        .context("shell stderr was not captured")?;
    if let Err(error) = set_nonblocking(&stdout).and_then(|()| set_nonblocking(&stderr)) {
        terminate_process(&mut child);
        let _ = child.wait();
        return Err(error).context("failed to make output pipe nonblocking");
    }

    let stop_reading = Arc::new(AtomicBool::new(false));
    let output_tail_options = OutputTailOptions {
        max_bytes: OUTPUT_TAIL_BYTES,
        poll_interval: PROCESS_CHECK_INTERVAL,
        drain_timeout: OUTPUT_DRAIN_TIMEOUT,
        drain_deadline_check: DrainDeadlineCheck::AfterRead,
        retry_interrupted: false,
    };
    let stdout_stop_reading = Arc::clone(&stop_reading);
    let stderr_stop_reading = Arc::clone(&stop_reading);
    let stdout_reader = thread::spawn(move || {
        read_output_tail(stdout, stdout_stop_reading, output_tail_options).map(format_output_tail)
    });
    let stderr_reader = thread::spawn(move || {
        read_output_tail(stderr, stderr_stop_reading, output_tail_options).map(format_output_tail)
    });
    let (status, timed_out) = wait_for_process(&mut child, timeout)?;
    stop_reading.store(true, Ordering::Release);
    let stdout = stdout_reader
        .join()
        .map_err(|_| anyhow::anyhow!("stdout reader panicked"))??;
    let stderr = stderr_reader
        .join()
        .map_err(|_| anyhow::anyhow!("stderr reader panicked"))??;

    Ok(CommandResult {
        exit_code: if timed_out {
            124
        } else {
            status.code().unwrap_or(1)
        },
        stdout,
        stderr,
        timed_out,
    })
}

fn wait_for_process(
    child: &mut Child,
    timeout: Duration,
) -> Result<(std::process::ExitStatus, bool)> {
    #[cfg(unix)]
    {
        let process_id = match libc::pid_t::try_from(child.id()) {
            Ok(process_id) => process_id,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error).context("child PID is out of range");
            }
        };
        let started = Instant::now();
        wait_for_completion(
            timeout,
            || started.elapsed(),
            || child_has_exited_without_reaping(process_id).map_err(Into::into),
            || {
                terminate_process(child);
                child.wait().context("failed to stop login shell")
            },
        )
    }
    #[cfg(not(unix))]
    {
        let mut observed_status = None;
        let started = Instant::now();
        wait_for_completion(
            timeout,
            || started.elapsed(),
            || {
                observed_status = child.try_wait().context("failed to wait for login shell")?;
                Ok(observed_status.is_some())
            },
            || {
                if let Some(status) = observed_status {
                    Ok(status)
                } else {
                    terminate_process(child);
                    child.wait().context("failed to stop timed out login shell")
                }
            },
        )
    }
}

fn wait_for_completion<T>(
    timeout: Duration,
    mut elapsed: impl FnMut() -> Duration,
    mut has_exited: impl FnMut() -> Result<bool>,
    stop: impl FnOnce() -> Result<T>,
) -> Result<(T, bool)> {
    loop {
        match has_exited() {
            Ok(true) => return stop().map(|status| (status, false)),
            Ok(false) => {}
            Err(error) => {
                let _ = stop();
                return Err(error);
            }
        }
        if elapsed() >= timeout {
            return stop().map(|status| (status, true));
        }
        // This polls child status through try_wait; a child-exit notification and deadline timer can wake it.
        // ast-grep-ignore: no-polling-timer
        thread::sleep(PROCESS_CHECK_INTERVAL);
    }
}

#[cfg(unix)]
fn child_has_exited_without_reaping(pid: libc::pid_t) -> std::io::Result<bool> {
    // WNOWAIT keeps the process-group ID from being reused before cleanup.
    // SAFETY: the structure is initialized by waitid before si_pid is read.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: pid is the direct child and info is a writable siginfo_t.
    let result = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if result == -1 {
        let error = std::io::Error::last_os_error();
        if error.kind() == ErrorKind::Interrupted {
            return Ok(false);
        }
        return Err(error);
    }
    // SAFETY: waitid initialized siginfo_t on success.
    Ok(unsafe { info.si_pid() } != 0)
}

fn terminate_process(child: &mut Child) {
    #[cfg(unix)]
    {
        let Ok(process_id) = libc::pid_t::try_from(child.id()) else {
            let _ = child.kill();
            return;
        };
        let process_group = -process_id;
        // The shell may have started child processes that still hold output pipes open.
        // SAFETY: the command was started in the process group matching its PID.
        let _ = unsafe { libc::kill(process_group, libc::SIGKILL) };
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
    }
}

fn format_output_tail(tail: OutputTail) -> String {
    let output = String::from_utf8_lossy(&tail.bytes).into_owned();
    if tail.truncated {
        format!("[earlier output omitted]\n{output}")
    } else {
        output
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rstest::rstest;

    use super::{format_output_tail, wait_for_completion};
    use crate::infra::process::OutputTail;

    #[rstest]
    #[case::within_limit(b"plain output", false, "plain output")]
    #[case::truncated(b"second", true, "[earlier output omitted]\nsecond")]
    fn formats_output_with_the_existing_truncation_marker(
        #[case] bytes: &[u8],
        #[case] truncated: bool,
        #[case] expected: &str,
    ) {
        assert_eq!(
            format_output_tail(OutputTail {
                bytes: bytes.to_vec(),
                truncated,
            }),
            expected,
        );
    }

    #[rstest]
    #[case::finished_past_thirty_seconds(&[31], 2, false)]
    #[case::still_running_at_the_deadline(&[599, 600], usize::MAX, true)]
    fn stops_after_completion_or_deadline(
        #[case] elapsed_seconds: &[u64],
        #[case] exits_on_check: usize,
        #[case] expected_timed_out: bool,
    ) {
        let mut elapsed = elapsed_seconds.iter().copied().map(Duration::from_secs);
        let mut checks = 0;
        let mut stopped = false;
        let result = wait_for_completion(
            Duration::from_secs(600),
            || elapsed.next().unwrap(),
            || {
                checks += 1;
                Ok(checks == exits_on_check)
            },
            || {
                stopped = true;
                Ok(23)
            },
        )
        .unwrap();

        assert_eq!((result, stopped), ((23, expected_timed_out), true));
    }
}
