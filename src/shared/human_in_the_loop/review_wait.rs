//! Waits for a review to signal completion, or for the shpool shell running its editor to exit.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::time::{Duration, Instant};

use super::{HumanInTheLoopError, Result, open_fifo_writer, try_read_fifo_byte};
use crate::infra::process::{FdWake, wait_for_exit_or_readable_fd};

/// The floating pane's shpool client creates the editor session shortly after
/// the pane opens.
const SESSION_STARTUP_TIMEOUT: Duration = Duration::from_secs(10);
const SESSION_LOOKUP_INTERVAL: Duration = Duration::from_secs(2);
const MAX_CONSECUTIVE_SESSION_LOOKUP_FAILURES: usize = 3;

pub(super) fn wait_for_fifo_signal_or_session_exit(
    file: File,
    fifo_path: &Path,
    session: &str,
    resolve_shell_pid: impl FnMut(&str) -> Result<Option<u32>>,
) -> Result<u8> {
    wait_with_timing(
        file,
        fifo_path,
        session,
        SESSION_LOOKUP_INTERVAL,
        SESSION_STARTUP_TIMEOUT,
        resolve_shell_pid,
    )
}

fn wait_with_timing(
    mut file: File,
    fifo_path: &Path,
    session: &str,
    lookup_interval: Duration,
    startup_timeout: Duration,
    mut resolve_shell_pid: impl FnMut(&str) -> Result<Option<u32>>,
) -> Result<u8> {
    // Once every writer has closed, the FIFO is at end of file, which can end each following wait
    // at once. Holding a writer prevents that.
    let _writer = open_fifo_writer(fifo_path)?;
    let fd = file.as_raw_fd();
    let startup_deadline = Instant::now() + startup_timeout;
    let mut consecutive_check_failures = 0;

    let shell_pid = loop {
        match resolve_shell_pid(session) {
            Ok(Some(pid)) => break pid,
            Ok(None) if Instant::now() < startup_deadline => consecutive_check_failures = 0,
            Ok(None) => return signal_or_session_closed(&mut file),
            Err(error) => {
                consecutive_check_failures += 1;
                tracing::warn!(
                    session,
                    consecutive_check_failures,
                    max_consecutive_failures = MAX_CONSECUTIVE_SESSION_LOOKUP_FAILURES,
                    error = %error,
                    "Review session liveness check failed"
                );
                if consecutive_check_failures >= MAX_CONSECUTIVE_SESSION_LOOKUP_FAILURES {
                    return Err(error);
                }
            }
        }
        // The review can complete before its session shows up in the listing.
        wait_for_exit_or_readable_fd(&[], fd, Some(lookup_interval));
        if let Some(signal) = try_read_fifo_byte(&mut file)? {
            return Ok(signal);
        }
    };

    loop {
        match wait_for_exit_or_readable_fd(&[shell_pid], fd, None) {
            // A signal sent just before the shell exited still completes the review.
            FdWake::Exited => return signal_or_session_closed(&mut file),
            FdWake::Readable | FdWake::TimedOut => {
                if let Some(signal) = try_read_fifo_byte(&mut file)? {
                    return Ok(signal);
                }
            }
        }
    }
}

fn signal_or_session_closed(file: &mut File) -> Result<u8> {
    try_read_fifo_byte(file)?.ok_or(HumanInTheLoopError::ReviewSessionClosed)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs::OpenOptions;
    use std::path::PathBuf;
    use std::thread;

    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::super::{create_fifo_with_suffix, open_fifo_reader, try_signal_fifo_with_byte};
    use super::*;
    use crate::shared::testing::spawn_exiting_child;

    const SESSION_CLOSED: &str = "Review editor session ended before the review completed";

    struct FifoReader {
        _temp: TempDir,
        path: PathBuf,
        reader: File,
    }

    #[fixture]
    fn fifo_reader() -> FifoReader {
        let temp = TempDir::new().expect("temporary directory should be created");
        let document = temp.path().join("review.md");
        std::fs::write(&document, "").expect("document should be created");
        let path =
            create_fifo_with_suffix(&document, ".done").expect("done fifo should be created");
        let reader = open_fifo_reader(&path).expect("fifo reader should open");
        FifoReader {
            _temp: temp,
            path,
            reader,
        }
    }

    fn signal_fifo(path: &Path) {
        try_signal_fifo_with_byte(path, b'0').expect("signal should be written");
    }

    #[derive(Clone, Copy)]
    enum Lookup {
        Fails,
        Missing,
        /// Signals the FIFO and reports a running shell.
        Finds,
    }

    #[rstest]
    #[case::session_appears_late(
        &[Lookup::Missing, Lookup::Finds],
        SESSION_STARTUP_TIMEOUT,
        (Ok(b'0'), 2),
    )]
    #[case::success_resets_the_failure_count(
        &[Lookup::Fails, Lookup::Missing, Lookup::Fails, Lookup::Fails, Lookup::Finds],
        SESSION_STARTUP_TIMEOUT,
        (Ok(b'0'), 5),
    )]
    #[case::third_consecutive_failure_gives_up(
        &[Lookup::Fails, Lookup::Fails, Lookup::Fails],
        SESSION_STARTUP_TIMEOUT,
        (Err("Command failed: shpool unavailable".to_string()), 3),
    )]
    #[case::session_never_appears(
        &[Lookup::Missing],
        Duration::ZERO,
        (Err(SESSION_CLOSED.to_string()), 1),
    )]
    fn looks_up_the_session_until_it_appears_or_gives_up(
        fifo_reader: FifoReader,
        #[case] lookups: &[Lookup],
        #[case] startup_timeout: Duration,
        #[case] expected: (std::result::Result<u8, String>, usize),
    ) {
        let checks = Cell::new(0);
        let path = fifo_reader.path.clone();

        let result = wait_with_timing(
            fifo_reader.reader,
            &fifo_reader.path,
            "review-session",
            Duration::ZERO,
            startup_timeout,
            |_| {
                let lookup = lookups[checks.get()];
                checks.set(checks.get() + 1);
                match lookup {
                    Lookup::Fails => Err(HumanInTheLoopError::CommandFailed(
                        "shpool unavailable".into(),
                    )),
                    Lookup::Missing => Ok(None),
                    Lookup::Finds => {
                        signal_fifo(&path);
                        Ok(Some(std::process::id()))
                    }
                }
            },
        )
        .map_err(|error| error.to_string());

        assert_eq!((result, checks.get()), expected);
    }

    #[rstest]
    #[case::without_a_signal(false, Err(SESSION_CLOSED.to_string()))]
    #[case::signaled_before_exiting(true, Ok(b'0'))]
    fn reads_the_signal_before_reporting_a_closed_session(
        fifo_reader: FifoReader,
        #[case] signaled: bool,
        #[case] expected: std::result::Result<u8, String>,
    ) {
        let path = fifo_reader.path.clone();

        let result = wait_for_fifo_signal_or_session_exit(
            fifo_reader.reader,
            &fifo_reader.path,
            "review-session",
            |_| {
                if signaled {
                    signal_fifo(&path);
                }
                Ok(Some(u32::MAX))
            },
        )
        .map_err(|error| error.to_string());

        assert_eq!(result, expected);
    }

    fn wait_counting_lookups(
        fifo_reader: FifoReader,
        shell_pid: u32,
    ) -> (std::result::Result<u8, String>, usize) {
        let lookups = Cell::new(0);
        let result = wait_with_timing(
            fifo_reader.reader,
            &fifo_reader.path,
            "review-session",
            // Short, so that a lookup repeated during the wait shows in the count.
            Duration::from_millis(10),
            SESSION_STARTUP_TIMEOUT,
            |_| {
                lookups.set(lookups.get() + 1);
                Ok(Some(shell_pid))
            },
        )
        .map_err(|error| error.to_string());
        (result, lookups.get())
    }

    #[rstest]
    fn reports_a_closed_session_when_the_shell_exits_during_the_wait(fifo_reader: FifoReader) {
        let (pid, reaper) = spawn_exiting_child(250);

        let outcome = wait_counting_lookups(fifo_reader, pid);
        reaper.join().expect("reaper should finish");

        assert_eq!(outcome, (Err(SESSION_CLOSED.to_string()), 1));
    }

    #[rstest]
    fn returns_a_signal_sent_while_the_shell_runs(fifo_reader: FifoReader) {
        let path = fifo_reader.path.clone();
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            signal_fifo(&path);
        });

        let outcome = wait_counting_lookups(fifo_reader, std::process::id());
        writer.join().expect("writer should finish");

        assert_eq!(outcome, (Ok(b'0'), 1));
    }

    #[rstest]
    fn keeps_waiting_after_an_empty_writer_closes(fifo_reader: FifoReader) {
        let checks = Cell::new(0);
        let path = fifo_reader.path.clone();
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            let empty_writer = OpenOptions::new()
                .write(true)
                .open(&path)
                .expect("empty FIFO writer should open");
            drop(empty_writer);
            thread::sleep(Duration::from_millis(50));
            signal_fifo(&path);
        });
        let started = Instant::now();

        let result = wait_for_fifo_signal_or_session_exit(
            fifo_reader.reader,
            &fifo_reader.path,
            "review-session",
            |_| {
                checks.set(checks.get() + 1);
                Ok(None)
            },
        )
        .map_err(|error| error.to_string());
        // Without the held writer, the polling fallback sleeps a whole interval on the hangup.
        let signal_arrived_promptly = started.elapsed() < Duration::from_millis(450);
        writer.join().expect("writer should finish");

        assert_eq!(
            (result, checks.get(), signal_arrived_promptly),
            (Ok(b'0'), 1, true),
        );
    }
}
