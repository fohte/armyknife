use std::time::Duration;

use anyhow::{Context, Result};

use super::super::ObservedFailureRecord;
use crate::infra::process::{
    process_start_time_matches, send_signal_to_process, wait_for_process_exit_event,
};

const TERMINATE_WAIT: Duration = Duration::from_secs(5);
const EXIT_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProcessSignal {
    Terminate,
    Kill,
}

trait ProcessControl {
    fn start_time_matches(&self, pid: u32, expected_start: &str) -> bool;
    fn send_signal(&self, pid: u32, expected_start: &str, signal: ProcessSignal) -> Result<bool>;
    fn wait_for_exit(&self, pid: u32, expected_start: &str, timeout: Duration) -> Result<bool>;
}

struct SystemProcessControl;

impl ProcessControl for SystemProcessControl {
    fn start_time_matches(&self, pid: u32, expected_start: &str) -> bool {
        process_start_time_matches(pid, expected_start)
    }

    fn send_signal(&self, pid: u32, expected_start: &str, signal: ProcessSignal) -> Result<bool> {
        #[cfg(unix)]
        let signal = match signal {
            ProcessSignal::Terminate => libc::SIGTERM,
            ProcessSignal::Kill => libc::SIGKILL,
        };
        #[cfg(not(unix))]
        let signal = {
            let _ = signal;
            anyhow::bail!("process signaling is not supported on this platform");
        };
        send_signal_to_process(pid, expected_start, signal)
            .context("failed to signal the hung process")
    }

    fn wait_for_exit(&self, pid: u32, expected_start: &str, timeout: Duration) -> Result<bool> {
        wait_for_process_exit_event(pid, Some(expected_start), Some(timeout))
            .context("failed to wait for the hung process to exit")
    }
}

pub(super) fn stop_hung_processes(processes: &[ObservedFailureRecord]) -> Result<()> {
    let control = SystemProcessControl;
    let mut errors = Vec::new();
    for process in processes {
        if let Err(error) =
            stop_hung_process_with(process.pid, process.process_start_time.as_deref(), &control)
        {
            errors.push(format!("process {}: {error:#}", process.pid));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        anyhow::bail!("{}", errors.join("; "))
    }
}

fn stop_hung_process_with(
    pid: u32,
    expected_start: Option<&str>,
    control: &impl ProcessControl,
) -> Result<()> {
    let Some(expected_start) = expected_start else {
        anyhow::bail!("process {pid} has no recorded start identity");
    };
    if !control.start_time_matches(pid, expected_start) {
        return Ok(());
    }
    if !control.send_signal(pid, expected_start, ProcessSignal::Terminate)? {
        return Ok(());
    }
    if control.wait_for_exit(pid, expected_start, TERMINATE_WAIT)? {
        return Ok(());
    }
    if !control.start_time_matches(pid, expected_start) {
        return Ok(());
    }
    if !control.send_signal(pid, expected_start, ProcessSignal::Kill)? {
        return Ok(());
    }
    if !control.wait_for_exit(pid, expected_start, EXIT_WAIT)? {
        anyhow::bail!("hung process {pid} did not exit after SIGKILL");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::time::Duration;

    use rstest::rstest;

    use super::{EXIT_WAIT, ProcessControl, ProcessSignal, TERMINATE_WAIT, stop_hung_process_with};

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum ProcessCall {
        Match {
            pid: u32,
            start: String,
        },
        Signal {
            pid: u32,
            start: String,
            signal: ProcessSignal,
        },
        Wait {
            pid: u32,
            start: String,
            timeout: Duration,
        },
    }

    #[derive(Default)]
    struct MockProcessControl {
        identity_matches: RefCell<VecDeque<bool>>,
        signals: RefCell<VecDeque<Result<bool, &'static str>>>,
        waits: RefCell<VecDeque<Result<bool, &'static str>>>,
        calls: RefCell<Vec<ProcessCall>>,
    }

    impl ProcessControl for MockProcessControl {
        fn start_time_matches(&self, pid: u32, expected_start: &str) -> bool {
            self.calls.borrow_mut().push(ProcessCall::Match {
                pid,
                start: expected_start.to_owned(),
            });
            self.identity_matches
                .borrow_mut()
                .pop_front()
                .unwrap_or(true)
        }

        fn send_signal(
            &self,
            pid: u32,
            expected_start: &str,
            signal: ProcessSignal,
        ) -> anyhow::Result<bool> {
            self.calls.borrow_mut().push(ProcessCall::Signal {
                pid,
                start: expected_start.to_owned(),
                signal,
            });
            self.signals
                .borrow_mut()
                .pop_front()
                .unwrap_or(Ok(true))
                .map_err(anyhow::Error::msg)
        }

        fn wait_for_exit(
            &self,
            pid: u32,
            expected_start: &str,
            timeout: Duration,
        ) -> anyhow::Result<bool> {
            self.calls.borrow_mut().push(ProcessCall::Wait {
                pid,
                start: expected_start.to_owned(),
                timeout,
            });
            self.waits
                .borrow_mut()
                .pop_front()
                .unwrap_or(Ok(true))
                .map_err(anyhow::Error::msg)
        }
    }

    #[rstest]
    #[case::pid_reused(
        vec![false],
        vec![],
        vec![],
        Ok(()),
        vec![ProcessCall::Match { pid: 19, start: "fixture-process-start".to_owned() }]
    )]
    #[case::graceful_exit(
        vec![true],
        vec![Ok(true)],
        vec![Ok(true)],
        Ok(()),
        vec![
            ProcessCall::Match { pid: 19, start: "fixture-process-start".to_owned() },
            ProcessCall::Signal { pid: 19, start: "fixture-process-start".to_owned(), signal: ProcessSignal::Terminate },
            ProcessCall::Wait { pid: 19, start: "fixture-process-start".to_owned(), timeout: TERMINATE_WAIT },
        ]
    )]
    #[case::forced_exit(
        vec![true, true],
        vec![Ok(true), Ok(true)],
        vec![Ok(false), Ok(true)],
        Ok(()),
        vec![
            ProcessCall::Match { pid: 19, start: "fixture-process-start".to_owned() },
            ProcessCall::Signal { pid: 19, start: "fixture-process-start".to_owned(), signal: ProcessSignal::Terminate },
            ProcessCall::Wait { pid: 19, start: "fixture-process-start".to_owned(), timeout: TERMINATE_WAIT },
            ProcessCall::Match { pid: 19, start: "fixture-process-start".to_owned() },
            ProcessCall::Signal { pid: 19, start: "fixture-process-start".to_owned(), signal: ProcessSignal::Kill },
            ProcessCall::Wait { pid: 19, start: "fixture-process-start".to_owned(), timeout: EXIT_WAIT },
        ]
    )]
    #[case::kill_timeout(
        vec![true, true],
        vec![Ok(true), Ok(true)],
        vec![Ok(false), Ok(false)],
        Err("hung process 19 did not exit after SIGKILL".to_owned()),
        vec![
            ProcessCall::Match { pid: 19, start: "fixture-process-start".to_owned() },
            ProcessCall::Signal { pid: 19, start: "fixture-process-start".to_owned(), signal: ProcessSignal::Terminate },
            ProcessCall::Wait { pid: 19, start: "fixture-process-start".to_owned(), timeout: TERMINATE_WAIT },
            ProcessCall::Match { pid: 19, start: "fixture-process-start".to_owned() },
            ProcessCall::Signal { pid: 19, start: "fixture-process-start".to_owned(), signal: ProcessSignal::Kill },
            ProcessCall::Wait { pid: 19, start: "fixture-process-start".to_owned(), timeout: EXIT_WAIT },
        ]
    )]
    fn stops_only_the_recorded_hung_process(
        #[case] identities: Vec<bool>,
        #[case] signals: Vec<Result<bool, &'static str>>,
        #[case] waits: Vec<Result<bool, &'static str>>,
        #[case] expected_result: Result<(), String>,
        #[case] expected_calls: Vec<ProcessCall>,
    ) {
        let control = MockProcessControl {
            identity_matches: RefCell::new(identities.into()),
            signals: RefCell::new(signals.into()),
            waits: RefCell::new(waits.into()),
            calls: RefCell::new(Vec::new()),
        };

        let result = stop_hung_process_with(19, Some("fixture-process-start"), &control)
            .map_err(|error| error.to_string());

        assert_eq!(
            (result, control.calls.borrow().clone()),
            (expected_result, expected_calls)
        );
    }
}
