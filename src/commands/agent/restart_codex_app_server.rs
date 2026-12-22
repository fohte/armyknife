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
    /// launchd label of the Codex app-server job configured with KeepAlive
    #[arg(long)]
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TurnToContinue {
    session_id: String,
    turn_id: String,
}

#[derive(Default, Debug, PartialEq, Eq)]
struct TurnRecording {
    turns: Vec<TurnToContinue>,
    failures: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SessionCandidate {
    session_id: String,
    engine: Engine,
    status: SessionStatus,
}

fn select_turns(
    sessions: Vec<SessionCandidate>,
    timeout: Duration,
    mut latest_turn: impl FnMut(&str, Instant) -> anyhow::Result<Option<(String, String)>>,
) -> TurnRecording {
    let mut recording = TurnRecording::default();
    let candidates = sessions.into_iter().filter(|session| {
        session.engine == Engine::Codex
            && matches!(
                session.status,
                SessionStatus::Running | SessionStatus::WaitingInput
            )
    });
    let deadline = Instant::now() + timeout;
    for session in candidates {
        if Instant::now() >= deadline {
            recording.failures.push(format!(
                "{}: turn recording exceeded its 10 second budget",
                session.session_id
            ));
            continue;
        }
        match latest_turn(&session.session_id, deadline) {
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

trait RestartBackend {
    fn send_signal(&mut self, signal: i32) -> anyhow::Result<bool>;
    fn wait_for_exit(&mut self, timeout: Duration) -> anyhow::Result<bool>;
    fn loaded_threads_exist(&self) -> anyhow::Result<bool>;
    fn record_turns(&mut self, timeout: Duration) -> TurnRecording;
    fn wait_for_control_socket(&mut self, timeout: Duration) -> anyhow::Result<()>;
    fn latest_turn(&mut self, session_id: &str) -> anyhow::Result<Option<(String, String)>>;
    fn continue_thread(&mut self, session_id: &str, message: &str) -> anyhow::Result<()>;
}

fn wait_for_process_exit_with_fallback(
    process_matches: impl Fn() -> bool,
    wait_for_event: impl FnOnce() -> std::io::Result<bool>,
    wait_for_process: impl FnOnce() -> bool,
) -> bool {
    match wait_for_event() {
        Ok(exited) => exited,
        Err(_) if !process_matches() => true,
        Err(_) => wait_for_process() || !process_matches(),
    }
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
    let mut recovery_skip_reason = None;
    if !backend.wait_for_exit(FIRST_SHUTDOWN_GRACE)? {
        let loaded_threads = match backend.loaded_threads_exist() {
            Ok(exists) => exists,
            Err(error) => {
                recording.failures.push(format!(
                    "could not inspect loaded-threads.json; skipped turn recovery: {error:#}"
                ));
                recovery_skip_reason = Some("loaded-threads.json inspection failed".to_owned());
                true
            }
        };
        if loaded_threads {
            if recovery_skip_reason.is_none() {
                recovery_skip_reason = Some("loaded-threads.json exists".to_owned());
            }
        } else {
            recording = backend.record_turns(TURN_RECORDING_BUDGET);
        }

        if backend.send_signal(SIGTERM)? {
            forced = true;
            if !backend.wait_for_exit(SECOND_SHUTDOWN_GRACE)? {
                backend.send_signal(SIGKILL)?;
            }
        }
    }

    let mut continued = 0;
    let mut failures = recording.failures;
    println!(
        "Codex app-server forced termination {}",
        if forced { "used" } else { "not used" }
    );
    if !recording.turns.is_empty() {
        match backend.wait_for_control_socket(CONTROL_SOCKET_WAIT) {
            Ok(()) => {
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
            }
            Err(error) => failures.extend(recording.turns.into_iter().map(|turn| {
                format!(
                    "{}: Codex app-server control socket did not become available: {error:#}",
                    turn.session_id
                )
            })),
        }
    }

    println!(
        "Codex app-server restart finished: continued {} turn(s){}",
        continued,
        recovery_skip_reason
            .map(|reason| format!(", turn recovery skipped: {reason}"))
            .unwrap_or_default()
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
        Ok(wait_for_process_exit_with_fallback(
            || process::process_start_time_matches(self.pid, &self.start_time),
            || {
                process::wait_for_process_exit_event(
                    self.pid,
                    Some(&self.start_time),
                    Some(timeout),
                )
            },
            || process::wait_for_process_exit(self.pid, timeout),
        ))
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
        let candidates = match store::list_sessions() {
            Ok(sessions) => sessions
                .into_iter()
                .map(|session| SessionCandidate {
                    session_id: session.session_id,
                    engine: session.engine,
                    status: session.status,
                })
                .collect::<Vec<_>>(),
            Err(error) => {
                let mut recording = TurnRecording::default();
                recording
                    .failures
                    .push(format!("could not list Codex sessions: {error:#}"));
                return recording;
            }
        };
        let mut client = None;
        let mut connection_error: Option<String> = None;
        select_turns(candidates, timeout, |session_id, deadline| {
            if let Some(error) = &connection_error {
                return Err(anyhow!(error.clone()));
            }
            if client.is_none() {
                match Client::connect_with_timeout(
                    deadline.saturating_duration_since(Instant::now()),
                ) {
                    Ok(connected) => client = Some(connected),
                    Err(error) => {
                        let message = format!(
                            "could not connect to Codex app-server to record its turn: {error:#}"
                        );
                        connection_error = Some(message.clone());
                        return Err(anyhow!(message));
                    }
                }
            }
            match client.as_mut() {
                Some(client) => client.latest_turn_details_until(session_id, deadline),
                None => Err(anyhow!("Codex app-server client was not initialized")),
            }
        })
    }

    fn wait_for_control_socket(&mut self, timeout: Duration) -> anyhow::Result<()> {
        let deadline = Instant::now() + timeout;
        let Some(socket_dir) = crate::shared::dirs::codex_home_dir()
            .map(|codex_home| codex_home.join("app-server-control"))
        else {
            bail!("could not determine CODEX_HOME for the app-server control socket");
        };
        let mut last_connect_error = None;
        let mut final_connect_attempt = false;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                bail!(
                    "timed out after {} seconds; last connection error: {}",
                    timeout.as_secs(),
                    last_connect_error.unwrap_or_else(|| "none".to_owned())
                );
            }
            if process::process_start_time_matches(self.pid, &self.start_time)
                && process::is_process_alive(self.pid)
            {
                match self.wait_for_exit(remaining) {
                    Ok(true) => continue,
                    Ok(false) => bail!("recorded app-server process {} did not exit", self.pid),
                    Err(error) => {
                        return Err(error).context("could not wait for recorded app-server exit");
                    }
                }
            }
            let known_entries = process::dir_entry_names(&socket_dir)
                .with_context(|| format!("could not watch {}", socket_dir.display()))?;
            match Client::connect_with_timeout(remaining) {
                Ok(_) => return Ok(()),
                Err(error) => last_connect_error = Some(format!("{error:#}")),
            }
            if final_connect_attempt {
                bail!(
                    "timed out after {} seconds; last connection error: {}",
                    timeout.as_secs(),
                    last_connect_error.unwrap_or_else(|| "none".to_owned())
                );
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                final_connect_attempt = true;
                continue;
            }
            let margin = Duration::from_millis(50).min(remaining);
            if remaining <= margin {
                final_connect_attempt = true;
                continue;
            }
            match process::wait_for_exit_or_dir_change(
                &[],
                &socket_dir,
                &known_entries,
                Some(remaining.saturating_sub(margin).min(Duration::from_secs(1))),
            ) {
                Wake::DirChanged => {}
                Wake::TimedOut => {}
                Wake::Exited(_) => {
                    bail!("unexpected process exit while waiting for control socket")
                }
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
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use anyhow::anyhow;
    use indoc::indoc;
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
        latest_by_session: BTreeMap<String, (String, String)>,
        latest_failures: BTreeSet<String>,
        continuation_failures: BTreeSet<String>,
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

        fn wait_for_control_socket(&mut self, timeout: Duration) -> anyhow::Result<()> {
            self.events.push(format!("socket:{}", timeout.as_secs()));
            if self.control_socket_ready {
                Ok(())
            } else {
                Err(anyhow!("mock socket unavailable"))
            }
        }

        fn latest_turn(&mut self, session_id: &str) -> anyhow::Result<Option<(String, String)>> {
            if self.latest_failures.contains(session_id) {
                self.events.push(format!("latest-error:{session_id}"));
                return Err(anyhow!("mock turn lookup failed"));
            }
            self.events.push(format!("latest:{session_id}"));
            Ok(self
                .latest_by_session
                .get(session_id)
                .cloned()
                .or_else(|| self.latest.clone()))
        }

        fn continue_thread(&mut self, session_id: &str, message: &str) -> anyhow::Result<()> {
            if self.continuation_failures.contains(session_id) {
                self.events.push(format!("continue-error:{session_id}"));
                return Err(anyhow!("mock continuation failed"));
            }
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

    fn event_log(events: &[&str]) -> Vec<String> {
        events.iter().map(|event| (*event).to_owned()).collect()
    }

    #[rstest]
    #[case::finishes_within_grace(true, false, false, event_log(&["signal:15", "wait:60"]))]
    #[case::exits_after_second_signal(false, false, true, event_log(&["signal:15", "wait:60", "record:10", "signal:15", "wait:10"]))]
    #[case::escalates_to_kill(false, false, false, event_log(&["signal:15", "wait:60", "record:10", "signal:15", "wait:10", "signal:9"]))]
    #[case::loaded_threads_prevent_continuation(false, true, false, event_log(&["signal:15", "wait:60", "signal:15", "wait:10", "signal:9"]))]
    fn restart_escalates_only_after_grace_and_records_before_force(
        #[case] first_wait_exits: bool,
        #[case] loaded_threads: bool,
        #[case] second_wait_exits: bool,
        #[case] expected: Vec<String>,
    ) {
        let mut backend = FakeBackend {
            first_wait_exits,
            loaded_threads,
            second_wait_exits,
            ..FakeBackend::default()
        };
        let result = restart(&mut backend).map_err(|error| format!("{error:#}"));
        assert_eq!((result, backend.events), (Ok(()), expected));
    }

    #[rstest]
    #[case::after_sigkill("inProgress", false, event_log(&["signal:15", "wait:60", "record:10", "signal:15", "wait:10", "signal:9", "socket:60", "latest:session-a", "continue:session-a:The server restarted and interrupted the previous turn. Continue the unfinished work from the saved conversation. Check the current state before repeating actions that may already have completed."]))]
    #[case::second_sigterm_ends_unresponsive_request("inProgress", true, event_log(&["signal:15", "wait:60", "record:10", "signal:15", "wait:10", "socket:60", "latest:session-a", "continue:session-a:The server restarted and interrupted the previous turn. Continue the unfinished work from the saved conversation. Check the current state before repeating actions that may already have completed."]))]
    #[case::after_sigkill_with_interrupted_status("interrupted", false, event_log(&["signal:15", "wait:60", "record:10", "signal:15", "wait:10", "signal:9", "socket:60", "latest:session-a", "continue:session-a:The server restarted and interrupted the previous turn. Continue the unfinished work from the saved conversation. Check the current state before repeating actions that may already have completed."]))]
    fn unresponsive_request_continues_its_recorded_turn_once(
        #[case] status: &str,
        #[case] second_wait_exits: bool,
        #[case] expected_events: Vec<String>,
    ) {
        let mut backend = FakeBackend {
            second_wait_exits,
            recording: active_turn(),
            control_socket_ready: true,
            latest: Some(("turn-a".to_owned(), status.to_owned())),
            ..FakeBackend::default()
        };
        assert_eq!(
            (
                restart(&mut backend).map_err(|error| format!("{error:#}")),
                backend.events,
            ),
            (Ok(()), expected_events)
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
        assert_eq!(
            (
                restart(&mut backend).map_err(|error| format!("{error:#}")),
                backend.events,
            ),
            (
                Ok(()),
                event_log(&[
                    "signal:15",
                    "wait:60",
                    "record:10",
                    "signal:15",
                    "wait:10",
                    "signal:9",
                    "socket:60",
                    "latest:session-a",
                ]),
            )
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
        assert_eq!(
            (
                restart(&mut backend).map_err(|error| format!("{error:#}")),
                backend.events,
            ),
            (
                Err(
                    "Codex app-server restart completed with recovery failures: session-a: read failed"
                        .to_owned()
                ),
                event_log(&[
                    "signal:15",
                    "wait:60",
                    "record:10",
                    "signal:15",
                    "wait:10",
                    "signal:9"
                ]),
            )
        );
    }

    #[test]
    fn missing_initial_process_stops_without_escalation() {
        let mut backend = FakeBackend {
            signal_results: vec![false],
            ..FakeBackend::default()
        };
        let result = restart(&mut backend).map_err(|error| format!("{error:#}"));
        assert_eq!(
            (result, backend.events),
            (
                Err("Codex app-server process exited before the initial SIGTERM".to_owned()),
                event_log(&["signal:15"]),
            )
        );
    }

    #[rstest]
    #[case::still_running_after_fallback(true, true, false, false, (false, true))]
    #[case::already_gone(false, true, false, false, (true, false))]
    #[case::exits_during_fallback(true, true, false, true, (true, true))]
    #[case::event_timeout(true, false, false, false, (false, false))]
    fn process_exit_event_falls_back_only_when_it_errors(
        #[case] initially_matches: bool,
        #[case] event_errors: bool,
        #[case] fallback_exits: bool,
        #[case] exits_during_fallback: bool,
        #[case] expected: (bool, bool),
    ) {
        let process_matches = std::cell::Cell::new(initially_matches);
        let fallback_called = std::cell::Cell::new(false);
        let exited = wait_for_process_exit_with_fallback(
            || process_matches.get(),
            || {
                if event_errors {
                    Err(std::io::Error::other("event wait failed"))
                } else {
                    Ok(false)
                }
            },
            || {
                fallback_called.set(true);
                if exits_during_fallback {
                    process_matches.set(false);
                }
                fallback_exits
            },
        );
        assert_eq!((exited, fallback_called.get()), expected);
    }

    #[test]
    fn recovery_failures_do_not_block_continuation_of_remaining_turns() {
        let mut backend = FakeBackend {
            recording: TurnRecording {
                turns: ["session-a", "session-b", "session-c"]
                    .into_iter()
                    .map(|session_id| TurnToContinue {
                        session_id: session_id.to_owned(),
                        turn_id: format!("turn-{session_id}"),
                    })
                    .collect(),
                failures: Vec::new(),
            },
            control_socket_ready: true,
            latest_by_session: BTreeMap::from([
                (
                    "session-b".to_owned(),
                    ("turn-session-b".to_owned(), "interrupted".to_owned()),
                ),
                (
                    "session-c".to_owned(),
                    ("turn-session-c".to_owned(), "interrupted".to_owned()),
                ),
            ]),
            latest_failures: BTreeSet::from(["session-a".to_owned()]),
            continuation_failures: BTreeSet::from(["session-b".to_owned()]),
            ..FakeBackend::default()
        };
        let result = restart(&mut backend).map_err(|error| format!("{error:#}"));
        assert_eq!(
            (result, backend.events),
            (
                Err("Codex app-server restart completed with recovery failures: session-a: could not check latest turn: mock turn lookup failed; session-b: could not send continuation: mock continuation failed".to_owned()),
                event_log(&[
                    "signal:15",
                    "wait:60",
                    "record:10",
                    "signal:15",
                    "wait:10",
                    "signal:9",
                    "socket:60",
                    "latest-error:session-a",
                    "latest:session-b",
                    "continue-error:session-b",
                    "latest:session-c",
                    "continue:session-c:The server restarted and interrupted the previous turn. Continue the unfinished work from the saved conversation. Check the current state before repeating actions that may already have completed.",
                ]),
            )
        );
    }

    #[test]
    fn socket_failure_is_returned_for_every_recorded_turn() {
        let mut backend = FakeBackend {
            recording: active_turn(),
            ..FakeBackend::default()
        };
        let result = restart(&mut backend).map_err(|error| format!("{error:#}"));
        assert_eq!(
            (result, backend.events),
            (
                Err("Codex app-server restart completed with recovery failures: session-a: Codex app-server control socket did not become available: mock socket unavailable".to_owned()),
                event_log(&[
                    "signal:15",
                    "wait:60",
                    "record:10",
                    "signal:15",
                    "wait:10",
                    "signal:9",
                    "socket:60",
                ]),
            )
        );
    }

    #[test]
    fn turn_selection_filters_sessions_and_requires_an_in_progress_turn() {
        let sessions = vec![
            candidate("codex-running", Engine::Codex, SessionStatus::Running),
            candidate("codex-waiting", Engine::Codex, SessionStatus::WaitingInput),
            candidate("codex-completed", Engine::Codex, SessionStatus::Running),
            candidate("codex-stopped", Engine::Codex, SessionStatus::Stopped),
            candidate("other-running", Engine::Claude, SessionStatus::Running),
        ];
        let recording = select_turns(sessions, Duration::from_secs(10), |session_id, _| {
            Ok(match session_id {
                "codex-running" => Some(("turn-running".to_owned(), "inProgress".to_owned())),
                "codex-waiting" => Some(("turn-waiting".to_owned(), "inProgress".to_owned())),
                "codex-completed" => Some(("turn-completed".to_owned(), "completed".to_owned())),
                _ => Some(("turn-finished".to_owned(), "completed".to_owned())),
            })
        });
        assert_eq!(
            recording,
            TurnRecording {
                turns: vec![
                    TurnToContinue {
                        session_id: "codex-running".to_owned(),
                        turn_id: "turn-running".to_owned(),
                    },
                    TurnToContinue {
                        session_id: "codex-waiting".to_owned(),
                        turn_id: "turn-waiting".to_owned(),
                    },
                ],
                failures: Vec::new(),
            }
        );
    }

    fn candidate(session_id: &str, engine: Engine, status: SessionStatus) -> SessionCandidate {
        SessionCandidate {
            session_id: session_id.to_owned(),
            engine,
            status,
        }
    }

    #[rstest]
    #[case::valid(indoc! {"
        state = running
        pid = 42
    "}, Some(42))]
    #[case::missing("state = waiting", None)]
    #[case::invalid("pid = not-a-pid", None)]
    fn parses_launchd_job_pid(#[case] output: &str, #[case] expected: Option<u32>) {
        assert_eq!(parse_job_pid(output), expected);
    }
}
