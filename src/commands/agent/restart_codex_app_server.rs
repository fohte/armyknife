use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail};
use clap::Args;

use crate::commands::agent::codex_steer::{self, Client};
use crate::commands::agent::store;
use crate::commands::agent::types::{Engine, SessionStatus};
use crate::infra::process::Wake;
use crate::infra::{launchd, process};

const FIRST_SHUTDOWN_GRACE: Duration = Duration::from_secs(60);
const SECOND_SHUTDOWN_GRACE: Duration = Duration::from_secs(10);
const TURN_RECORDING_BUDGET: Duration = Duration::from_secs(10);
const CONTROL_SOCKET_WAIT: Duration = Duration::from_secs(60);
const SIGTERM: i32 = libc::SIGTERM;
const SIGKILL: i32 = libc::SIGKILL;
const CONTINUATION_MESSAGE: &str = "The server restarted and interrupted the previous turn. Continue the unfinished work from the saved conversation. Check the current state before repeating actions that may already have completed.";

#[derive(Args, Clone, Debug, PartialEq, Eq)]
pub struct RestartCodexAppServerArgs {
    /// launchd job label
    #[arg(long)]
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TurnToContinue {
    session_id: String,
    turn_id: String,
}

#[derive(Default)]
struct TurnRecording {
    turns: Vec<TurnToContinue>,
    failures: Vec<String>,
}

trait RestartBackend {
    fn send_signal(&mut self, signal: i32) -> anyhow::Result<bool>;
    fn wait_for_exit(&mut self, timeout: Duration) -> anyhow::Result<bool>;
    fn loaded_threads_exist(&self) -> anyhow::Result<bool>;
    fn record_turns(&mut self, timeout: Duration) -> TurnRecording;
    fn wait_for_control_socket(&mut self, timeout: Duration) -> bool;
    fn latest_turn(&mut self, session_id: &str) -> anyhow::Result<Option<(String, String)>>;
    fn continue_thread(&mut self, session_id: &str, message: &str) -> anyhow::Result<()>;
}

pub fn run(args: &RestartCodexAppServerArgs) -> anyhow::Result<()> {
    let target = format!("gui/{}/{}", unsafe { libc::getuid() }, args.label);
    let output = launchd::print(&target)?;
    let pid = parse_job_pid(&output)
        .with_context(|| format!("launchd job {:?} is not running or has no PID", args.label))?;
    let start_time = process::process_start_time(pid)
        .with_context(|| format!("could not read start time for launchd job PID {pid}"))?;
    let mut backend = SystemRestartBackend { pid, start_time };
    restart(&mut backend)
}

fn parse_job_pid(output: &str) -> Option<u32> {
    output.lines().find_map(|line| {
        let (key, value) = line.trim().split_once('=')?;
        let pid = value.trim().parse::<u32>().ok()?;
        (key.trim() == "pid" && pid > 0).then_some(pid)
    })
}

fn restart(backend: &mut impl RestartBackend) -> anyhow::Result<()> {
    if !backend.send_signal(SIGTERM)? {
        bail!("Codex app-server process exited before the initial SIGTERM");
    }

    let mut forced = false;
    let mut recording = TurnRecording::default();
    if !backend.wait_for_exit(FIRST_SHUTDOWN_GRACE)? {
        let loaded_threads = match backend.loaded_threads_exist() {
            Ok(exists) => exists,
            Err(error) => {
                recording.failures.push(format!(
                    "could not inspect loaded-threads.json; skipped turn recovery: {error:#}"
                ));
                true
            }
        };
        if !loaded_threads {
            recording = backend.record_turns(TURN_RECORDING_BUDGET);
        }

        if backend.send_signal(SIGTERM)? {
            forced = true;
            if !backend.wait_for_exit(SECOND_SHUTDOWN_GRACE)? && backend.send_signal(SIGKILL)? {
                forced = true;
            }
        }
    }

    let mut continued = 0;
    let mut failures = recording.failures;
    if !recording.turns.is_empty() {
        if backend.wait_for_control_socket(CONTROL_SOCKET_WAIT) {
            for turn in recording.turns {
                let latest = backend.latest_turn(&turn.session_id);
                match latest {
                    Ok(Some((turn_id, status)))
                        if turn_id == turn.turn_id
                            && status != "completed"
                            && status != "failed" =>
                    {
                        match backend.continue_thread(&turn.session_id, CONTINUATION_MESSAGE) {
                            Ok(()) => continued += 1,
                            Err(error) => failures.push(format!(
                                "{}: could not send continuation: {error:#}",
                                turn.session_id
                            )),
                        }
                    }
                    Ok(_) => {}
                    Err(error) => failures.push(format!(
                        "{}: could not check latest turn: {error:#}",
                        turn.session_id
                    )),
                }
            }
        } else {
            failures.extend(recording.turns.into_iter().map(|turn| {
                format!(
                    "{}: Codex app-server control socket did not become available",
                    turn.session_id
                )
            }));
        }
    }

    println!(
        "Codex app-server restart finished: forced termination {}, continued {} turn(s)",
        if forced { "used" } else { "not used" },
        continued
    );
    if !failures.is_empty() {
        bail!(
            "Codex app-server restart completed with recovery failures: {}",
            failures.join("; ")
        );
    }
    Ok(())
}

struct SystemRestartBackend {
    pid: u32,
    start_time: String,
}

impl RestartBackend for SystemRestartBackend {
    fn send_signal(&mut self, signal: i32) -> anyhow::Result<bool> {
        process::send_signal_to_process(self.pid, &self.start_time, signal).with_context(|| {
            format!(
                "could not send signal {signal} to recorded process {}",
                self.pid
            )
        })
    }

    fn wait_for_exit(&mut self, timeout: Duration) -> anyhow::Result<bool> {
        match process::wait_for_process_exit_event(self.pid, Some(&self.start_time), Some(timeout))
        {
            Ok(exited) => Ok(exited),
            Err(error) if process::process_exit_event_unavailable(&error) => {
                if !process::process_start_time_matches(self.pid, &self.start_time) {
                    return Ok(true);
                }
                Ok(process::wait_for_process_exit(self.pid, timeout)
                    || !process::process_start_time_matches(self.pid, &self.start_time))
            }
            Err(error) => Err(error.into()),
        }
    }

    fn loaded_threads_exist(&self) -> anyhow::Result<bool> {
        let path = crate::shared::dirs::codex_home_dir()
            .context("could not determine CODEX_HOME")?
            .join("app-server-daemon")
            .join("loaded-threads.json");
        path.try_exists()
            .with_context(|| format!("could not inspect {}", path.display()))
    }

    fn record_turns(&mut self, timeout: Duration) -> TurnRecording {
        let mut recording = TurnRecording::default();
        let deadline = Instant::now() + timeout;
        let candidates = match store::list_sessions() {
            Ok(sessions) => sessions
                .into_iter()
                .filter(|session| {
                    session.engine == Engine::Codex
                        && matches!(
                            session.status,
                            SessionStatus::Running | SessionStatus::WaitingInput
                        )
                })
                .collect::<Vec<_>>(),
            Err(error) => {
                recording
                    .failures
                    .push(format!("could not list Codex sessions: {error:#}"));
                return recording;
            }
        };
        if candidates.is_empty() {
            return recording;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            recording
                .failures
                .extend(candidates.into_iter().map(|session| {
                    format!(
                        "{}: turn recording exceeded its 10 second budget",
                        session.session_id
                    )
                }));
            return recording;
        }
        let mut client = match Client::connect_with_timeout(remaining) {
            Ok(client) => client,
            Err(error) => {
                recording
                    .failures
                    .extend(candidates.into_iter().map(|session| {
                    format!(
                        "{}: could not connect to Codex app-server to record its turn: {error:#}",
                        session.session_id
                    )
                }));
                return recording;
            }
        };
        for session in candidates {
            if Instant::now() >= deadline {
                recording.failures.push(format!(
                    "{}: turn recording exceeded its 10 second budget",
                    session.session_id
                ));
                continue;
            }
            match client.latest_turn_details_until(&session.session_id, deadline) {
                Ok(Some((turn_id, status))) if status == "inProgress" => {
                    recording.turns.push(TurnToContinue {
                        session_id: session.session_id,
                        turn_id,
                    });
                }
                Ok(_) => {}
                Err(error) => recording.failures.push(format!(
                    "{}: could not record latest turn: {error:#}",
                    session.session_id
                )),
            }
        }
        recording
    }

    fn wait_for_control_socket(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let Some(socket_dir) = crate::shared::dirs::codex_home_dir()
            .map(|codex_home| codex_home.join("app-server-control"))
        else {
            return false;
        };
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            if process::process_start_time_matches(self.pid, &self.start_time)
                && process::is_process_alive(self.pid)
            {
                match self.wait_for_exit(remaining) {
                    Ok(true) => continue,
                    Ok(false) | Err(_) => return false,
                }
            }
            let Ok(known_entries) = process::dir_entry_names(&socket_dir) else {
                return false;
            };
            if Client::connect_with_timeout(remaining).is_ok() {
                return true;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            match process::wait_for_exit_or_dir_change(
                &[],
                &socket_dir,
                &known_entries,
                Some(remaining),
            ) {
                Wake::DirChanged => {}
                Wake::TimedOut | Wake::Exited(_) => return false,
            }
        }
    }

    fn latest_turn(&mut self, session_id: &str) -> anyhow::Result<Option<(String, String)>> {
        let mut client = Client::connect()?;
        client.latest_turn_details_until(session_id, Instant::now() + Duration::from_secs(30))
    }

    fn continue_thread(&mut self, session_id: &str, message: &str) -> anyhow::Result<()> {
        codex_steer::send_message(session_id, message).map_err(|error| anyhow!(error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[derive(Default)]
    struct FakeBackend {
        events: Vec<String>,
        first_wait_exits: bool,
        second_wait_exits: bool,
        loaded_threads: bool,
        recording: TurnRecording,
        control_socket_ready: bool,
        latest: Option<(String, String)>,
        signal_results: Vec<bool>,
    }

    impl RestartBackend for FakeBackend {
        fn send_signal(&mut self, signal: i32) -> anyhow::Result<bool> {
            self.events.push(format!("signal:{signal}"));
            if self.signal_results.is_empty() {
                Ok(true)
            } else {
                Ok(self.signal_results.remove(0))
            }
        }

        fn wait_for_exit(&mut self, timeout: Duration) -> anyhow::Result<bool> {
            self.events.push(format!("wait:{}", timeout.as_secs()));
            Ok(if timeout == FIRST_SHUTDOWN_GRACE {
                self.first_wait_exits
            } else {
                self.second_wait_exits
            })
        }

        fn loaded_threads_exist(&self) -> anyhow::Result<bool> {
            Ok(self.loaded_threads)
        }

        fn record_turns(&mut self, timeout: Duration) -> TurnRecording {
            self.events.push(format!("record:{}", timeout.as_secs()));
            std::mem::take(&mut self.recording)
        }

        fn wait_for_control_socket(&mut self, timeout: Duration) -> bool {
            self.events.push(format!("socket:{}", timeout.as_secs()));
            self.control_socket_ready
        }

        fn latest_turn(&mut self, session_id: &str) -> anyhow::Result<Option<(String, String)>> {
            self.events.push(format!("latest:{session_id}"));
            Ok(self.latest.clone())
        }

        fn continue_thread(&mut self, session_id: &str, message: &str) -> anyhow::Result<()> {
            self.events.push(format!("continue:{session_id}:{message}"));
            Ok(())
        }
    }

    fn active_turn() -> TurnRecording {
        TurnRecording {
            turns: vec![TurnToContinue {
                session_id: "session-a".to_owned(),
                turn_id: "turn-a".to_owned(),
            }],
            failures: Vec::new(),
        }
    }

    #[rstest]
    #[case::finishes_within_grace(true, false, false, vec!["signal:15", "wait:60"])]
    #[case::exits_after_second_signal(false, false, true, vec!["signal:15", "wait:60", "record:10", "signal:15", "wait:10"])]
    #[case::escalates_to_kill(false, false, false, vec!["signal:15", "wait:60", "record:10", "signal:15", "wait:10", "signal:9"])]
    #[case::loaded_threads_prevent_continuation(false, true, false, vec!["signal:15", "wait:60", "signal:15", "wait:10", "signal:9"])]
    fn restart_escalates_only_after_grace_and_records_before_force(
        #[case] first_wait_exits: bool,
        #[case] loaded_threads: bool,
        #[case] second_wait_exits: bool,
        #[case] expected: Vec<&str>,
    ) {
        let mut backend = FakeBackend {
            first_wait_exits,
            loaded_threads,
            second_wait_exits,
            ..FakeBackend::default()
        };
        assert!(restart(&mut backend).is_ok());
        assert_eq!(backend.events, expected);
    }

    #[test]
    fn interrupted_turn_is_continued_once_when_latest_turn_is_unchanged() {
        let mut backend = FakeBackend {
            recording: active_turn(),
            control_socket_ready: true,
            latest: Some(("turn-a".to_owned(), "inProgress".to_owned())),
            ..FakeBackend::default()
        };
        assert!(restart(&mut backend).is_ok());
        assert_eq!(
            backend.events,
            vec![
                "signal:15",
                "wait:60",
                "record:10",
                "signal:15",
                "wait:10",
                "signal:9",
                "socket:60",
                "latest:session-a",
                "continue:session-a:The server restarted and interrupted the previous turn. Continue the unfinished work from the saved conversation. Check the current state before repeating actions that may already have completed.",
            ]
        );
    }

    #[rstest]
    #[case::newer_turn(Some(("turn-b".to_owned(), "inProgress".to_owned())))]
    #[case::completed(Some(("turn-a".to_owned(), "completed".to_owned())))]
    #[case::failed(Some(("turn-a".to_owned(), "failed".to_owned())))]
    fn does_not_continue_changed_or_terminal_turns(#[case] latest: Option<(String, String)>) {
        let mut backend = FakeBackend {
            recording: active_turn(),
            control_socket_ready: true,
            latest,
            ..FakeBackend::default()
        };
        assert!(restart(&mut backend).is_ok());
        assert!(
            !backend
                .events
                .iter()
                .any(|event| event.starts_with("continue:session-a:"))
        );
    }

    #[test]
    fn recording_failures_do_not_prevent_forced_restart() {
        let mut backend = FakeBackend {
            recording: TurnRecording {
                turns: Vec::new(),
                failures: vec!["session-a: read failed".to_owned()],
            },
            ..FakeBackend::default()
        };
        let result = restart(&mut backend);
        assert!(result.is_err());
        assert_eq!(
            backend.events,
            vec![
                "signal:15",
                "wait:60",
                "record:10",
                "signal:15",
                "wait:10",
                "signal:9"
            ]
        );
    }

    #[test]
    fn missing_initial_process_stops_without_escalation() {
        let mut backend = FakeBackend {
            signal_results: vec![false],
            ..FakeBackend::default()
        };
        assert!(restart(&mut backend).is_err());
        assert_eq!(backend.events, vec!["signal:15"]);
    }

    #[rstest]
    #[case::valid("state = running\n pid = 42\n", Some(42))]
    #[case::missing("state = waiting\n", None)]
    #[case::invalid("pid = not-a-pid\n", None)]
    fn parses_launchd_job_pid(#[case] output: &str, #[case] expected: Option<u32>) {
        assert_eq!(parse_job_pid(output), expected);
    }
}
