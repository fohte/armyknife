use std::collections::HashSet;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};

mod analysis;

use super::alert::{RollbackOutcome, create_alert_task};
use super::{
    GuardState, ObservedFailureRecord, ObservedFailureRecordKind, TRACKING_WINDOW_MS,
    current_time_millis, read_state, remove_state, with_lock, write_state,
};
use crate::infra::process::{
    is_process_alive, process_start_time, process_start_time_matches, send_signal_to_process,
    wait_for_process_exit_event,
};
use crate::shared::dirs;
use crate::shared::run_journal;
use crate::shared::update::judgment::judge_rollback;
use crate::shared::update::versions::{install_location, versions_dir};
use analysis::{
    active_runs, failure_for_run, is_resident_command, merge_previous_errors, observations,
    process_matches_run,
};

const HUNG_COMMAND_TIMEOUT_MS: u128 = 30 * 60 * 1_000;
const TERMINATE_WAIT: Duration = Duration::from_secs(5);
const EXIT_WAIT: Duration = Duration::from_secs(5);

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

enum GuardWake {
    Journal,
    ProcessExited(RunKey),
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
    if let Err(error) = run_guard_inner(&state_dir, &version_root) {
        tracing::error!(%error, "update guard stopped unexpectedly");
        eprintln!("armyknife update guard stopped: {error:#}");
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
    if let Err(error) =
        super::super::self_check::check_candidate(&location.executable, false, false)
    {
        rollback(
            state_dir,
            state,
            Vec::new(),
            Some(format!("doctor --self-check: {error:#}")),
        );
        return Ok(());
    }

    let (sender, receiver) = mpsc::channel();
    let mut watcher = journal_watcher(state_dir, &location.executable, sender.clone())?;
    let journal_path = state_dir.join("run-journal.jsonl");
    let mut watched_journal_identity = None;
    let mut watched_pids = HashSet::new();
    let mut exited_runs = HashSet::new();
    loop {
        refresh_journal_watch(&mut watcher, &journal_path, &mut watched_journal_identity)?;
        let Some(mut current) = with_lock(state_dir, || read_state(state_dir))? else {
            return Ok(());
        };
        if !same_tracking_window(&state, &current) {
            return Ok(());
        }
        if !state_is_active(&current) {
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
                continue;
            }
            if watched_pids.insert(key) {
                let sender = sender.clone();
                let process_start_time = expected_process_start_time.to_owned();
                thread::spawn(move || {
                    match wait_for_process_exit_event(key.pid, Some(&process_start_time), None) {
                        Ok(true) => {
                            let _ = sender.send(GuardWake::ProcessExited(key));
                        }
                        Ok(false) => {}
                        Err(error) => {
                            let _ = sender.send(GuardWake::WatchError(format!(
                                "could not watch process {}: {error}",
                                key.pid
                            )));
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
            let hung_pids = current
                .observed_failures
                .iter()
                .filter(|failure| failure.kind == ObservedFailureRecordKind::Hung)
                .map(|failure| failure.pid)
                .collect::<Vec<_>>();
            let last_error = format!(
                "{}: {}",
                trigger.command,
                trigger
                    .error_fingerprint
                    .as_deref()
                    .unwrap_or_else(|| failure_reason_label(trigger.reason))
            );
            rollback(state_dir, current, hung_pids, Some(last_error));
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
            .filter(|run| !is_resident_command(&run.command))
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

fn journal_watcher(
    state_dir: &Path,
    installed_executable: &Path,
    sender: mpsc::Sender<GuardWake>,
) -> Result<RecommendedWatcher> {
    let mut watcher =
        notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
            Ok(_) => {
                let _ = sender.send(GuardWake::Journal);
            }
            Err(error) => {
                let _ = sender.send(GuardWake::WatchError(error.to_string()));
            }
        })?;
    watcher.watch(state_dir, RecursiveMode::NonRecursive)?;
    if let Some(parent) = installed_executable.parent()
        && parent != state_dir
    {
        watcher.watch(parent, RecursiveMode::NonRecursive)?;
    }
    Ok(watcher)
}

fn refresh_journal_watch(
    watcher: &mut RecommendedWatcher,
    journal_path: &Path,
    watched_identity: &mut Option<JournalFileIdentity>,
) -> Result<()> {
    let identity = match fs::metadata(journal_path) {
        Ok(metadata) => Some(JournalFileIdentity {
            device: metadata.dev(),
            inode: metadata.ino(),
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).context("failed to inspect the run journal"),
    };
    if identity != *watched_identity {
        if identity.is_some() {
            watcher.watch(journal_path, RecursiveMode::NonRecursive)?;
        }
        *watched_identity = identity;
    }
    Ok(())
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

fn rollback(state_dir: &Path, mut state: GuardState, hung_pids: Vec<u32>, failure: Option<String>) {
    state.last_error = failure;
    let stored = with_lock(state_dir, || {
        let Some(current) = read_state(state_dir)? else {
            return Ok(false);
        };
        if !same_tracking_window(&state, &current) {
            return Ok(false);
        }
        write_state(state_dir, &state)?;
        Ok(true)
    });
    let stored = match stored {
        Ok(stored) => stored,
        Err(error) => {
            tracing::warn!(%error, "failed to record update guard failure");
            return;
        }
    };
    if !stored {
        return;
    }
    let mut process_stop_error = None;
    for pid in hung_pids {
        let expected_start = state
            .observed_failures
            .iter()
            .find(|failure| failure.pid == pid && failure.kind == ObservedFailureRecordKind::Hung)
            .and_then(|failure| failure.process_start_time.as_deref());
        if let Err(error) = stop_hung_process(pid, expected_start) {
            tracing::warn!(pid, %error, "failed to stop a hung updated process");
            process_stop_error = Some(error);
        }
    }
    let result = process_stop_error.map_or_else(
        || {
            crate::shared::update::install::switch_to_kept_and_reject(
                &state.previous_version,
                &state.bad_version,
            )
        },
        |error| Err(error.context("could not safely stop a hung process before rollback")),
    );
    let Some(outcome) = rollback_outcome(&state.previous_version, result) else {
        if let Err(error) = clear_state_if_current(state_dir, &state) {
            tracing::warn!(%error, "failed to clear stale update guard state");
        }
        return;
    };
    if outcome.restored_version.is_some() && !outcome.manual_action {
        tracing::info!(version = %state.bad_version, "update guard restored the previous version");
    }

    if let Err(error) = clear_state_if_current(state_dir, &state) {
        tracing::warn!(%error, "failed to clear completed update guard state");
    }
    create_alert_task(state_dir, &state, outcome);
}

fn rollback_outcome(
    previous_version: &str,
    result: Result<crate::shared::update::install::KeptRollback>,
) -> Option<RollbackOutcome> {
    match result {
        Ok(crate::shared::update::install::KeptRollback::Stale) => None,
        Ok(crate::shared::update::install::KeptRollback::Restored {
            rejection_result: Ok(()),
        }) => Some(RollbackOutcome {
            restored_version: Some(previous_version.to_owned()),
            manual_action: false,
            detail: "前のバージョンに復元した".to_owned(),
        }),
        Ok(crate::shared::update::install::KeptRollback::Restored {
            rejection_result: Err(error),
        }) => Some(RollbackOutcome {
            restored_version: Some(previous_version.to_owned()),
            manual_action: true,
            detail: format!("前のバージョンに戻したが、自動更新の対象外にできなかった: {error}"),
        }),
        Err(error) => Some(RollbackOutcome {
            restored_version: None,
            manual_action: true,
            detail: format!("自動ロールバックを実行できなかった: {error:#}"),
        }),
    }
}

fn stop_hung_process(pid: u32, expected_start: Option<&str>) -> Result<()> {
    stop_hung_process_with(pid, expected_start, &SystemProcessControl)
}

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

fn failure_reason_label(reason: crate::shared::update::FailureReason) -> &'static str {
    match reason {
        crate::shared::update::FailureReason::Panic => "panic",
        crate::shared::update::FailureReason::NewError => "new error",
        crate::shared::update::FailureReason::AbnormalExit => "abnormal exit",
        crate::shared::update::FailureReason::Hung => "hung",
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::collections::VecDeque;
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::sync::mpsc;
    use std::time::Duration;

    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::super::{
        GuardState, ObservedFailureRecord, ObservedFailureRecordKind, read_state, with_lock,
        write_state,
    };
    use super::analysis::ActiveRun;
    use super::{
        EXIT_WAIT, GuardWake, ProcessControl, ProcessSignal, TERMINATE_WAIT, active_runs,
        failure_for_run, is_resident_command, journal_watcher, merge_previous_errors,
        refresh_journal_watch, rollback_outcome, state_is_active_at, stop_hung_process_with,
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
        }
    }

    #[rstest]
    fn watches_journal_appends_and_reopens_after_rotation(directory: TempDir) {
        let journal_path = directory.path().join("run-journal.jsonl");
        let (sender, receiver) = mpsc::channel();
        let mut watcher =
            journal_watcher(directory.path(), &directory.path().join("a"), sender).unwrap();
        let mut watched_identity = None;
        refresh_journal_watch(&mut watcher, &journal_path, &mut watched_identity).unwrap();

        fs::write(&journal_path, "initial\n").unwrap();
        assert_eq!(
            receiver
                .recv_timeout(Duration::from_secs(2))
                .map(|event| matches!(event, GuardWake::Journal))
                .map_err(|_| "journal creation was not observed"),
            Ok(true),
        );
        refresh_journal_watch(&mut watcher, &journal_path, &mut watched_identity).unwrap();
        while receiver.try_recv().is_ok() {}

        let mut journal = OpenOptions::new().append(true).open(&journal_path).unwrap();
        journal.write_all(b"appended\n").unwrap();
        drop(journal);

        assert_eq!(
            receiver
                .recv_timeout(Duration::from_secs(2))
                .map(|event| matches!(event, GuardWake::Journal))
                .map_err(|_| "journal append was not observed"),
            Ok(true),
        );

        let rotated_path = directory.path().join("run-journal.old");
        fs::rename(&journal_path, rotated_path).unwrap();
        fs::write(&journal_path, "rotated\n").unwrap();
        assert_eq!(
            receiver
                .recv_timeout(Duration::from_secs(2))
                .map(|event| matches!(event, GuardWake::Journal))
                .map_err(|_| "journal rotation was not observed"),
            Ok(true),
        );
        refresh_journal_watch(&mut watcher, &journal_path, &mut watched_identity).unwrap();
        while receiver.try_recv().is_ok() {}

        let mut journal = OpenOptions::new().append(true).open(&journal_path).unwrap();
        journal.write_all(b"after rotation\n").unwrap();
        drop(journal);

        assert_eq!(
            receiver
                .recv_timeout(Duration::from_secs(2))
                .map(|event| matches!(event, GuardWake::Journal))
                .map_err(|_| "rotated journal append was not observed"),
            Ok(true),
        );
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
    #[case::abnormal_exit(false, 31 * 60 * 1_000, "fixture inspect", Some(ObservedFailureRecordKind::AbnormalExit))]
    #[case::hung(true, 30 * 60 * 1_000, "fixture inspect", Some(ObservedFailureRecordKind::Hung))]
    #[case::still_running(true, 29 * 60 * 1_000, "fixture inspect", None)]
    #[case::resident_watch_tui(true, 31 * 60 * 1_000, "agent watch", None)]
    #[case::resident_watch_web(true, 31 * 60 * 1_000, "agent watch-web", None)]
    fn classifies_process_observations(
        #[case] is_alive: bool,
        #[case] elapsed_ms: u128,
        #[case] command: &str,
        #[case] expected_kind: Option<ObservedFailureRecordKind>,
    ) {
        let run = ActiveRun {
            pid: 19,
            command: command.to_owned(),
            started_at_ms: 1_000,
            process_start_time: Some("fixture-process-start".to_owned()),
        };
        assert_eq!(
            failure_for_run(
                &run,
                is_alive,
                run.started_at_ms + elapsed_ms,
                Some("fixture-process-start".to_owned()),
            ),
            expected_kind.map(|kind| ObservedFailureRecord {
                pid: 19,
                command: command.to_owned(),
                started_at_ms: 1_000,
                timestamp_ms: 1_000 + elapsed_ms,
                kind,
                process_start_time: (kind == ObservedFailureRecordKind::Hung)
                    .then(|| "fixture-process-start".to_owned()),
            }),
        );
    }

    #[rstest]
    #[case::watch_tui("agent watch", true)]
    #[case::watch_web("agent watch-web", true)]
    #[case::ordinary("doctor self-check", false)]
    fn identifies_resident_commands(#[case] command: &str, #[case] expected: bool) {
        assert_eq!(is_resident_command(command), expected);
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

    #[derive(Clone, Copy)]
    enum RollbackCase {
        Restored,
        RejectionFailed,
        Stale,
        SwitchFailed,
    }

    #[rstest]
    #[case::restored(
        RollbackCase::Restored,
        Some((Some("9.8.6"), false, "前のバージョンに復元した"))
    )]
    #[case::rejection_failed(
        RollbackCase::RejectionFailed,
        Some((Some("9.8.6"), true, "前のバージョンに戻したが、自動更新の対象外にできなかった: synthetic marker failure"))
    )]
    #[case::stale(RollbackCase::Stale, None)]
    #[case::switch_failed(
        RollbackCase::SwitchFailed,
        Some((None, true, "自動ロールバックを実行できなかった: synthetic switch failure"))
    )]
    fn maps_restore_results_to_alert_outcomes(
        #[case] rollback_case: RollbackCase,
        #[case] expected: Option<(Option<&str>, bool, &str)>,
    ) {
        let result = match rollback_case {
            RollbackCase::Restored => Ok(crate::shared::update::install::KeptRollback::Restored {
                rejection_result: Ok(()),
            }),
            RollbackCase::RejectionFailed => {
                Ok(crate::shared::update::install::KeptRollback::Restored {
                    rejection_result: Err(anyhow::anyhow!("synthetic marker failure")),
                })
            }
            RollbackCase::Stale => Ok(crate::shared::update::install::KeptRollback::Stale),
            RollbackCase::SwitchFailed => Err(anyhow::anyhow!("synthetic switch failure")),
        };

        assert_eq!(
            rollback_outcome("9.8.6", result).map(|outcome| (
                outcome.restored_version,
                outcome.manual_action,
                outcome.detail,
            )),
            expected.map(|(restored, manual_action, detail)| (
                restored.map(str::to_owned),
                manual_action,
                detail.to_owned(),
            )),
        );
    }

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
            timeout: std::time::Duration,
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
            timeout: std::time::Duration,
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
    #[case::pid_reused(vec![false], vec![], vec![], Ok(()), vec![ProcessCall::Match { pid: 19, start: "fixture-process-start".to_owned() }])]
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
