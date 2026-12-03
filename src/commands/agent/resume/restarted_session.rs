use std::path::Path;
use std::time::{Duration, Instant};

use crate::commands::agent::types::{Session, resolve_session_option};
use crate::infra::process::{self, ProcessSnapshot, SHELL_COMMANDS, Wake};
use crate::infra::tmux;

use super::RespawnError;

const SHELL_PROMPT_TIMEOUT: Duration = Duration::from_secs(5);

struct RestartTiming<F> {
    timeout: Duration,
    now: F,
}

/// Restarts in the recorded pane, allowing a forced respawn only after stopping the agent.
pub(crate) fn respawn_restarted_session(
    session: &Session,
    agent_was_stopped: bool,
) -> Result<String, RespawnError> {
    let tmux_info = session.tmux_info.as_ref().ok_or(RespawnError::NoTmuxPane)?;
    let socket_path = tmux_info.socket_path.as_deref();
    let pane_id = tmux_info.pane_id.as_str();
    let mut read_session_binding = || {
        resolve_session_option(|option| {
            tmux::get_pane_option_for_socket(socket_path, pane_id, option)
        })
    };
    let mut read_current_command =
        || tmux::get_pane_current_command_for_socket(socket_path, pane_id);
    let cwd = Path::new(&session.cwd);
    let mut known_entries = process::dir_entry_names(cwd).unwrap_or_default();
    let mut watched_command: Option<String> = None;
    let mut watched_pids = Vec::new();
    let mut wait_for_shell_event = |command: &str, timeout| {
        if watched_command.as_deref() != Some(command) {
            watched_command = Some(command.to_owned());
            let pane_pid = tmux::get_pane_pid_for_socket(socket_path, pane_id)
                .ok()
                .flatten();
            watched_pids = pane_pid
                .and_then(|pane_pid| {
                    ProcessSnapshot::capture().and_then(|snapshot| {
                        snapshot.find_descendant_by_command(pane_pid, command, 64)
                    })
                })
                .into_iter()
                .collect();
        }

        match process::wait_for_exit_or_dir_change(
            &watched_pids,
            cwd,
            &known_entries,
            Some(timeout),
        ) {
            Wake::Exited(_) => {
                watched_command = None;
                true
            }
            Wake::DirChanged => {
                known_entries = process::dir_entry_names(cwd).unwrap_or_default();
                true
            }
            Wake::TimedOut => false,
        }
    };

    respawn_restarted_session_with(
        &session.session_id,
        agent_was_stopped,
        &mut read_session_binding,
        &mut read_current_command,
        RestartTiming {
            timeout: SHELL_PROMPT_TIMEOUT,
            now: Instant::now,
        },
        &mut wait_for_shell_event,
        || super::respawn_stuck_session(session),
    )
}

fn respawn_restarted_session_with(
    session_id: &str,
    agent_was_stopped: bool,
    mut read_session_binding: impl FnMut() -> Option<String>,
    mut read_current_command: impl FnMut() -> Option<String>,
    mut timing: RestartTiming<impl FnMut() -> Instant>,
    mut wait_for_event: impl FnMut(&str, Duration) -> bool,
    respawn: impl FnOnce() -> Result<String, RespawnError>,
) -> Result<String, RespawnError> {
    check_restart_pane(session_id, read_session_binding().as_deref())?;
    if agent_was_stopped {
        wait_for_shell_prompt_or_deadline(
            &mut read_current_command,
            timing.timeout,
            &mut timing.now,
            &mut wait_for_event,
        );
    } else {
        let current_command = read_current_command();
        super::check_idle_at_shell_prompt(current_command.as_deref())?;
    }
    check_restart_pane(session_id, read_session_binding().as_deref())?;
    respawn()
}

fn check_restart_pane(
    session_id: &str,
    recorded_session_id: Option<&str>,
) -> Result<(), RespawnError> {
    if recorded_session_id == Some(session_id) {
        Ok(())
    } else {
        Err(RespawnError::PaneSessionMismatch)
    }
}

/// Force restart must reach `respawn-pane -k` when the wrapper does not return in time.
fn wait_for_shell_prompt_or_deadline(
    read_current_command: &mut impl FnMut() -> Option<String>,
    timeout: Duration,
    now: &mut impl FnMut() -> Instant,
    wait_for_event: &mut impl FnMut(&str, Duration) -> bool,
) {
    let deadline = now() + timeout;
    loop {
        let current_command = read_current_command();
        if current_command
            .as_deref()
            .is_some_and(|command| SHELL_COMMANDS.contains(&command))
        {
            return;
        }

        let remaining = deadline.saturating_duration_since(now());
        if remaining.is_zero() {
            return;
        }
        if !wait_for_event(current_command.as_deref().unwrap_or_default(), remaining) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::VecDeque;

    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::matching_pane(Some("fixture-session"), Ok(()))]
    #[case::stale_pane(Some("other-session"), Err(RespawnError::PaneSessionMismatch))]
    #[case::missing_binding(None, Err(RespawnError::PaneSessionMismatch))]
    fn restart_requires_the_recorded_pane_binding(
        #[case] recorded_session_id: Option<&str>,
        #[case] expected: Result<(), RespawnError>,
    ) {
        assert_eq!(
            check_restart_pane("fixture-session", recorded_session_id),
            expected
        );
    }

    #[rstest]
    #[case::shell_returns_after_wrapper_exits(
        vec!["a", "zsh"],
        Duration::from_millis(250),
        2,
        vec![Duration::from_millis(250)],
        vec![(Duration::from_millis(100), true)],
    )]
    #[case::deadline_expires_while_wrapper_is_active(
        vec!["a"],
        Duration::from_millis(250),
        1,
        vec![Duration::from_millis(250)],
        vec![(Duration::from_millis(250), false)],
    )]
    fn restart_respawns_after_shell_return_or_deadline(
        #[case] commands: Vec<&str>,
        #[case] timeout: Duration,
        #[case] expected_command_reads: usize,
        #[case] expected_waits: Vec<Duration>,
        #[case] event_results: Vec<(Duration, bool)>,
    ) {
        let mut commands = VecDeque::from(commands);
        let mut binding_reads = 0;
        let mut command_reads = 0;
        let mut waits = Vec::new();
        let mut event_results = VecDeque::from(event_results);
        let mut respawns = Vec::new();
        let elapsed = Cell::new(Duration::ZERO);
        let start = Instant::now();

        let result = respawn_restarted_session_with(
            "fixture-session",
            true,
            || {
                binding_reads += 1;
                Some("fixture-session".to_owned())
            },
            || {
                command_reads += 1;
                commands
                    .pop_front()
                    .or_else(|| commands.back().copied())
                    .map(str::to_owned)
            },
            RestartTiming {
                timeout,
                now: || start + elapsed.get(),
            },
            |_, duration| {
                waits.push(duration);
                let (advance, has_event) = event_results.pop_front().unwrap_or((duration, false));
                elapsed.set(elapsed.get() + advance);
                has_event
            },
            || {
                respawns.push("%17".to_owned());
                Ok("%17".to_owned())
            },
        );

        assert_eq!(
            (result, binding_reads, command_reads, waits, respawns),
            (
                Ok("%17".to_owned()),
                2,
                expected_command_reads,
                expected_waits,
                vec!["%17".to_owned()],
            ),
        );
    }

    #[rstest]
    #[case::stopped_agent_forces_respawn_after_deadline(
        true,
        "nvim",
        2,
        vec![Duration::from_millis(250)],
        vec![(Duration::from_millis(250), false)],
        Ok("%17".to_owned()),
        vec!["%17".to_owned()],
    )]
    #[case::missing_agent_preserves_the_busy_pane_guard(
        false,
        "nvim",
        1,
        Vec::new(),
        Vec::new(),
        Err(RespawnError::PaneBusy("nvim".to_owned())),
        Vec::new(),
    )]
    #[case::missing_agent_respawns_from_shell_prompt(
        false,
        "zsh",
        2,
        Vec::new(),
        Vec::new(),
        Ok("%17".to_owned()),
        vec!["%17".to_owned()],
    )]
    fn restart_only_forces_respawn_after_stopping_the_agent(
        #[case] agent_was_stopped: bool,
        #[case] pane_command: &str,
        #[case] expected_binding_reads: usize,
        #[case] expected_waits: Vec<Duration>,
        #[case] event_results: Vec<(Duration, bool)>,
        #[case] expected_result: Result<String, RespawnError>,
        #[case] expected_respawns: Vec<String>,
    ) {
        let mut binding_reads = 0;
        let mut command_reads = 0;
        let mut waits = Vec::new();
        let mut event_results = VecDeque::from(event_results);
        let mut respawns = Vec::new();
        let elapsed = Cell::new(Duration::ZERO);
        let start = Instant::now();

        let result = respawn_restarted_session_with(
            "fixture-session",
            agent_was_stopped,
            || {
                binding_reads += 1;
                Some("fixture-session".to_owned())
            },
            || {
                command_reads += 1;
                Some(pane_command.to_owned())
            },
            RestartTiming {
                timeout: Duration::from_millis(250),
                now: || start + elapsed.get(),
            },
            |_, duration| {
                waits.push(duration);
                let (advance, has_event) = event_results.pop_front().unwrap_or((duration, false));
                elapsed.set(elapsed.get() + advance);
                has_event
            },
            || {
                respawns.push("%17".to_owned());
                Ok("%17".to_owned())
            },
        );

        assert_eq!(
            (result, binding_reads, command_reads, waits, respawns),
            (
                expected_result,
                expected_binding_reads,
                1,
                expected_waits,
                expected_respawns,
            ),
        );
    }

    #[test]
    fn restart_rechecks_pane_binding_after_waiting_for_shell() {
        let mut bindings = VecDeque::from([Some("fixture-session"), Some("other-session")]);
        let mut commands = VecDeque::from(["a", "zsh"]);
        let mut binding_reads = 0;
        let mut command_reads = 0;
        let mut waited = Vec::new();
        let mut respawns = Vec::new();
        let start = Instant::now();

        let result = respawn_restarted_session_with(
            "fixture-session",
            true,
            || {
                binding_reads += 1;
                bindings.pop_front().flatten().map(str::to_owned)
            },
            || {
                command_reads += 1;
                commands.pop_front().map(str::to_owned)
            },
            RestartTiming {
                timeout: Duration::from_millis(250),
                now: || start,
            },
            |_, remaining| {
                waited.push(remaining);
                true
            },
            || {
                respawns.push("%17".to_owned());
                Ok("%17".to_owned())
            },
        );

        assert_eq!(
            (result, binding_reads, command_reads, waited, respawns),
            (
                Err(RespawnError::PaneSessionMismatch),
                2,
                2,
                vec![Duration::from_millis(250)],
                Vec::<String>::new(),
            ),
        );
    }
}
