use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};

mod analysis;
mod process;
mod rollback;
mod watcher;

use super::{
    GuardState, ObservedFailureRecord, TRACKING_WINDOW_MS, current_time_millis, read_state,
    remove_state, with_lock, write_state,
};
use crate::infra::process::{
    is_process_alive, process_exit_event_unavailable, process_start_time,
    wait_for_process_exit_event,
};
use crate::shared::dirs;
use crate::shared::run_journal;
use crate::shared::update::judgment::judge_rollback;
use crate::shared::update::versions::{install_location, versions_dir};
use analysis::{
    active_runs, failure_for_run, hung_runs_for_trigger, is_short_lived_command,
    merge_previous_errors, observations, process_matches_run,
};
use rollback::{failure_reason_label, rollback};
use watcher::{journal_watcher, refresh_journal_watch, refresh_target_file_watches};

const HUNG_COMMAND_TIMEOUT_MS: u128 = 30 * 60 * 1_000;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct RunKey {
    pid: u32,
    started_at_ms: u128,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct JournalFileIdentity {
    device: u64,
    inode: u64,
}

#[derive(Debug, PartialEq, Eq)]
enum GuardWake {
    Journal,
    ProcessExited(RunKey),
    ProcessExitUnavailable(RunKey, String),
    WatchError(String),
}

pub(super) fn run_guard() {
    if !dirs::is_release_build() {
        return;
    }
    let Some(state_dir) = dirs::armyknife_state_dir() else {
        return;
    };
    let Ok(version_root) = versions_dir() else {
        return;
    };
    let expected = with_lock(&state_dir, || read_state(&state_dir))
        .ok()
        .flatten();
    if let Err(error) = run_guard_inner(&state_dir, &version_root) {
        tracing::error!(%error, "update guard stopped unexpectedly");
        eprintln!("armyknife update guard stopped: {error:#}");
        if let Some(expected) = expected {
            super::record_guard_failure(&state_dir, &expected, &error.to_string());
        }
    }
}

fn run_guard_inner(state_dir: &Path, version_root: &Path) -> Result<()> {
    let state =
        with_lock(state_dir, || read_state(state_dir))?.context("update guard state is missing")?;
    anyhow::ensure!(
        state.previous_version == env!("CARGO_PKG_VERSION"),
        "update guard binary version does not match the recorded previous version"
    );
    if !state_is_active(&state) || installed_version(version_root)? != state.bad_version {
        clear_state_if_current(state_dir, &state)?;
        return Ok(());
    }

    let location = install_location(version_root, &std::env::current_exe()?)?;
    let state = match super::check_candidate_once(state_dir, &state, || {
        super::super::self_check::check_candidate(&location.executable, false, false)
    })? {
        super::CandidateSelfCheckResult::Passed(state) => state,
        super::CandidateSelfCheckResult::Rejected(error) => {
            rollback(
                state_dir,
                state,
                Vec::new(),
                Some(format!("doctor --self-check: {error:#}")),
            );
            return Ok(());
        }
    };

    let (sender, receiver) = mpsc::channel();
    let mut watcher = journal_watcher(state_dir, &location.executable, sender.clone())?;
    let journal_path = state_dir.join("run-journal.jsonl");
    let target_paths = [
        journal_path.clone(),
        state_dir.join(super::GUARD_FILE),
        location.executable.clone(),
    ];
    let mut watched_journal_identity = None;
    let mut watched_pids = HashSet::new();
    let mut exited_runs = HashSet::new();
    let process_exit_events_available = Arc::new(AtomicBool::new(true));
    let mut process_exit_warning_reported = false;
    'guard: loop {
        refresh_journal_watch(&mut watcher, &journal_path, &mut watched_journal_identity)?;
        refresh_target_file_watches(&mut watcher, &target_paths)?;
        let Some(mut current) = with_lock(state_dir, || read_state(state_dir))? else {
            return Ok(());
        };
        if !same_tracking_window(&state, &current) {
            return Ok(());
        }
        if current_time_millis() < current.activated_at_ms {
            clear_state_if_current(state_dir, &current)?;
            return Ok(());
        }
        if installed_version(version_root)? != current.bad_version {
            clear_state_if_current(state_dir, &current)?;
            return Ok(());
        }

        let entries = run_journal::read_rollback_entries(
            &journal_path,
            &current.bad_version,
            &current.previous_version,
            current.activated_at_ms,
        )?;
        merge_previous_errors(state_dir, &state, &entries)?;
        let active_runs = active_runs(&entries, &current.bad_version);
        for run in &active_runs {
            if current
                .observed_failures
                .iter()
                .any(|failure| failure.pid == run.pid && failure.started_at_ms == run.started_at_ms)
            {
                continue;
            }
            let key = RunKey {
                pid: run.pid,
                started_at_ms: run.started_at_ms,
            };
            let Some(expected_process_start_time) = run.process_start_time.as_deref() else {
                tracing::warn!(pid = run.pid, command = %run.command, "run journal has no process identity; skipping process monitoring");
                continue;
            };
            let process_start = process_start_time(run.pid);
            let is_alive = !exited_runs.contains(&key)
                && process_matches_run(run, process_start.as_deref())
                && is_process_alive(run.pid);
            if let Some(failure) = failure_for_run(
                run,
                is_alive,
                current_time_millis(),
                Some(expected_process_start_time.to_owned()),
            ) {
                persist_observation(state_dir, &state, failure)?;
                continue 'guard;
            }
            if process_exit_events_available.load(Ordering::Relaxed) && watched_pids.insert(key) {
                let sender = sender.clone();
                let process_exit_events_available = Arc::clone(&process_exit_events_available);
                let process_start_time = expected_process_start_time.to_owned();
                thread::spawn(move || {
                    if !process_exit_events_available.load(Ordering::Relaxed) {
                        return;
                    }
                    match wait_for_process_exit_event(key.pid, Some(&process_start_time), None) {
                        Ok(true) => {
                            let _ = sender.send(GuardWake::ProcessExited(key));
                        }
                        Ok(false) => {}
                        Err(error) => {
                            let wake = process_exit_watch_error(key, &error);
                            if matches!(&wake, GuardWake::ProcessExitUnavailable(..)) {
                                process_exit_events_available.store(false, Ordering::Relaxed);
                            }
                            let _ = sender.send(wake);
                        }
                    }
                });
            }
        }
        current = with_lock(state_dir, || read_state(state_dir))?
            .context("update guard state disappeared while monitoring")?;
        if !same_tracking_window(&state, &current) {
            return Ok(());
        }
        let observations = observations(&current.observed_failures);
        let judgment = judge_rollback(
            &current.bad_version,
            &current.previous_error_fingerprints,
            &entries,
            &observations,
        );
        if let Some(trigger) = judgment.trigger {
            let hung_runs = hung_runs_for_trigger(&trigger, &current.observed_failures);
            let last_error = format!(
                "{}: {}",
                trigger.command,
                trigger
                    .error_fingerprint
                    .as_deref()
                    .unwrap_or_else(|| failure_reason_label(trigger.reason))
            );
            rollback(state_dir, current, hung_runs, Some(last_error));
            return Ok(());
        }

        let now = current_time_millis();
        let tracking_deadline = current.activated_at_ms.saturating_add(TRACKING_WINDOW_MS);
        if now >= tracking_deadline {
            clear_state_if_current(state_dir, &current)?;
            return Ok(());
        }
        let next_hung_deadline = active_runs
            .iter()
            .filter(|run| is_short_lived_command(&run.command))
            .map(|run| run.started_at_ms.saturating_add(HUNG_COMMAND_TIMEOUT_MS))
            .filter(|deadline| *deadline > now)
            .min();
        let deadline = next_hung_deadline
            .unwrap_or(tracking_deadline)
            .min(tracking_deadline);
        let wait =
            Duration::from_millis(u64::try_from(deadline.saturating_sub(now)).unwrap_or(u64::MAX));
        match receiver.recv_timeout(wait) {
            Ok(GuardWake::Journal) => {}
            Ok(GuardWake::ProcessExited(key)) => {
                watched_pids.remove(&key);
                exited_runs.insert(key);
            }
            Ok(GuardWake::ProcessExitUnavailable(key, error)) => {
                if disable_process_exit_watches(
                    &process_exit_events_available,
                    &mut process_exit_warning_reported,
                    &mut watched_pids,
                ) {
                    tracing::warn!(
                        pid = key.pid,
                        %error,
                        "process exit events are unavailable; continuing journal and hung-process monitoring"
                    );
                }
            }
            Ok(GuardWake::WatchError(message)) => {
                anyhow::bail!("update guard watcher failed: {message}");
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                anyhow::bail!("update guard event channel disconnected");
            }
        }
    }
}

fn disable_process_exit_watches(
    available: &AtomicBool,
    warning_reported: &mut bool,
    watched_pids: &mut HashSet<RunKey>,
) -> bool {
    available.store(false, Ordering::Relaxed);
    watched_pids.clear();
    if *warning_reported {
        false
    } else {
        *warning_reported = true;
        true
    }
}

fn process_exit_watch_error(key: RunKey, error: &std::io::Error) -> GuardWake {
    if process_exit_event_unavailable(error) {
        GuardWake::ProcessExitUnavailable(key, error.to_string())
    } else {
        GuardWake::WatchError(format!("could not watch process {}: {error}", key.pid))
    }
}

fn persist_observation(
    state_dir: &Path,
    expected: &GuardState,
    observation: ObservedFailureRecord,
) -> Result<()> {
    with_lock(state_dir, || {
        let Some(mut current) = read_state(state_dir)? else {
            return Ok(());
        };
        if !same_tracking_window(expected, &current)
            || current.observed_failures.iter().any(|failure| {
                failure.pid == observation.pid && failure.started_at_ms == observation.started_at_ms
            })
        {
            return Ok(());
        }
        current.observed_failures.push(observation);
        write_state(state_dir, &current)
    })
}

pub(super) fn same_tracking_window(left: &GuardState, right: &GuardState) -> bool {
    left.bad_version == right.bad_version
        && left.previous_version == right.previous_version
        && left.activated_at_ms == right.activated_at_ms
}

fn state_is_active(state: &GuardState) -> bool {
    state_is_active_at(state, current_time_millis())
}

fn state_is_active_at(state: &GuardState, now_ms: u128) -> bool {
    now_ms >= state.activated_at_ms && now_ms - state.activated_at_ms < TRACKING_WINDOW_MS
}

fn installed_version(version_root: &Path) -> Result<String> {
    let executable = std::env::current_exe()?;
    let location = install_location(version_root, &executable)?;
    location
        .version
        .context("installed version is unknown to the update guard")
}

fn clear_state_if_current(state_dir: &Path, expected: &GuardState) -> Result<()> {
    with_lock(state_dir, || {
        if read_state(state_dir)?.is_some_and(|current| same_tracking_window(expected, &current)) {
            remove_state(state_dir)?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashSet};
    use std::io;
    use std::sync::atomic::{AtomicBool, Ordering};

    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::super::{GuardState, read_state, with_lock, write_state};
    use super::analysis::ActiveRun;
    use super::{
        GuardWake, RunKey, active_runs, disable_process_exit_watches, merge_previous_errors,
        process_exit_watch_error, state_is_active_at,
    };
    use crate::shared::run_journal::{JournalEvent, JournalResult, RunJournalEntry};

    #[fixture]
    fn directory() -> TempDir {
        TempDir::new().unwrap()
    }

    fn tracking_state() -> GuardState {
        GuardState {
            bad_version: "9.8.7".to_owned(),
            previous_version: "9.8.6".to_owned(),
            activated_at_ms: 1_000,
            previous_error_fingerprints: BTreeSet::new(),
            observed_failures: Vec::new(),
            last_error: None,
            guard_pid: None,
            guard_process_start_time: None,
            guard_supported: Some(true),
            candidate_self_check_passed: false,
            guard_failure_count: 0,
            guard_last_failure_ms: None,
            guard_restart_abandoned: false,
        }
    }

    fn entry(event: JournalEvent, pid: u32, timestamp_ms: u128) -> RunJournalEntry {
        RunJournalEntry {
            schema_version: 1,
            event,
            pid,
            version: "9.8.7".to_owned(),
            command: "fixture inspect".to_owned(),
            timestamp_ms,
            result: (event == JournalEvent::Finish).then_some(JournalResult::Ok),
            exit_code: None,
            error_fingerprint: None,
            is_network_error: None,
            signal: None,
            process_start_time: Some("fixture-process-start".to_owned()),
        }
    }

    #[rstest]
    #[case::normal_exit(
        vec![entry(JournalEvent::Start, 17, 1), entry(JournalEvent::Finish, 17, 2)],
        Vec::new()
    )]
    #[case::abnormal_exit(
        vec![entry(JournalEvent::Start, 18, 1)],
        vec![ActiveRun {
            pid: 18,
            command: "fixture inspect".to_owned(),
            started_at_ms: 1,
            process_start_time: Some("fixture-process-start".to_owned()),
        }]
    )]
    #[case::handoff(
        vec![entry(JournalEvent::Start, 19, 1), entry(JournalEvent::Handoff, 19, 2)],
        Vec::new()
    )]
    fn finds_only_unfinished_runs(
        #[case] entries: Vec<RunJournalEntry>,
        #[case] expected_runs: Vec<ActiveRun>,
    ) {
        assert_eq!(active_runs(&entries, "9.8.7"), expected_runs);
    }

    #[rstest]
    #[case::inside_window(1_000 + 1, true)]
    #[case::at_window_end(1_000 + 24 * 60 * 60 * 1_000, false)]
    #[case::clock_before_activation(999, false)]
    fn expires_tracking_at_the_24_hour_boundary(
        #[case] now_ms: u128,
        #[case] expected_active: bool,
    ) {
        assert_eq!(
            state_is_active_at(&tracking_state(), now_ms),
            expected_active
        );
    }

    #[rstest]
    #[case::unavailable(
        io::Error::new(io::ErrorKind::Unsupported, "synthetic unsupported"),
        GuardWake::ProcessExitUnavailable(
            RunKey { pid: 19, started_at_ms: 1_000 },
            "synthetic unsupported".to_owned(),
        )
    )]
    #[case::other_error(
        io::Error::other("synthetic watcher error"),
        GuardWake::WatchError("could not watch process 19: synthetic watcher error".to_owned())
    )]
    fn ignores_only_unavailable_process_exit_watch_errors(
        #[case] error: io::Error,
        #[case] expected: GuardWake,
    ) {
        assert_eq!(
            process_exit_watch_error(
                RunKey {
                    pid: 19,
                    started_at_ms: 1_000,
                },
                &error,
            ),
            expected,
        );
    }

    #[test]
    fn disables_unavailable_process_watchers_once_and_releases_tracked_keys() {
        let available = AtomicBool::new(true);
        let first_key = RunKey {
            pid: 19,
            started_at_ms: 1_000,
        };
        let mut watched_pids = HashSet::from([
            first_key,
            RunKey {
                pid: 20,
                started_at_ms: 2_000,
            },
        ]);
        let mut warning_reported = false;

        let first =
            disable_process_exit_watches(&available, &mut warning_reported, &mut watched_pids);
        let second =
            disable_process_exit_watches(&available, &mut warning_reported, &mut watched_pids);

        assert_eq!(
            (
                first,
                second,
                available.load(Ordering::Relaxed),
                warning_reported,
                watched_pids,
            ),
            (true, false, false, true, HashSet::new()),
        );
    }

    #[rstest]
    fn incorporates_late_errors_from_the_previous_version(directory: TempDir) {
        let state = tracking_state();
        with_lock(directory.path(), || write_state(directory.path(), &state)).unwrap();
        let mut previous_error = entry(JournalEvent::Finish, 20, 2);
        previous_error.version = "9.8.6".to_owned();
        previous_error.result = Some(JournalResult::Error);
        previous_error.error_fingerprint = Some("synthetic failure".to_owned());

        merge_previous_errors(directory.path(), &state, &[previous_error]).unwrap();

        let mut expected = state;
        expected.previous_error_fingerprints =
            BTreeSet::from([("fixture inspect".to_owned(), "synthetic failure".to_owned())]);
        assert_eq!(read_state(directory.path()).unwrap(), Some(expected));
    }
}
