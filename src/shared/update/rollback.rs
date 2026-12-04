use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::lock::FileLock;
use super::{FailureReason, judge_rollback};
use crate::infra::process::spawn_detached_with_pid;
use crate::shared::dirs;
use crate::shared::run_journal::{self, JournalEvent, JournalResult};

const TRACKING_WINDOW_SECS: u64 = 24 * 60 * 60;
const WORKER_START_GRACE_SECS: u64 = 30;
const STATE_FILE: &str = "update-rollback.json";
const LOCK_FILE: &str = "update-rollback.lock";

mod worker;

pub(super) fn run_worker() {
    worker::run_worker();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RollbackState {
    bad_version: String,
    previous_version: String,
    activated_at: u64,
    #[serde(default)]
    activated_at_ms: Option<u128>,
    #[serde(default)]
    previous_error_fingerprints: Option<BTreeSet<(String, String)>>,
    consecutive_failures: u32,
    last_error: Option<String>,
    rollback_started: bool,
    rollback_started_at: Option<u64>,
    rollback_worker_pid: Option<u32>,
}

pub(super) fn track_update(previous_version: &str, new_version: &str) {
    if !dirs::is_release_build() {
        return;
    }
    let Some(root) = dirs::armyknife_state_dir() else {
        tracing::warn!("could not determine the state directory for update rollback tracking");
        return;
    };
    let activated_at_ms = current_time_millis();
    let activated_at = u64::try_from(activated_at_ms / 1_000).unwrap_or(u64::MAX);
    if let Err(error) = store_tracking(
        &root,
        previous_version,
        new_version,
        activated_at,
        activated_at_ms,
    ) {
        tracing::warn!(%error, "failed to record the newly activated version for rollback");
    }
}

fn new_tracking_state(
    previous_version: &str,
    new_version: &str,
    activated_at: u64,
    activated_at_ms: u128,
    previous_error_fingerprints: BTreeSet<(String, String)>,
) -> RollbackState {
    RollbackState {
        bad_version: new_version.to_owned(),
        previous_version: previous_version.to_owned(),
        activated_at,
        activated_at_ms: Some(activated_at_ms),
        previous_error_fingerprints: Some(previous_error_fingerprints),
        consecutive_failures: 0,
        last_error: None,
        rollback_started: false,
        rollback_started_at: None,
        rollback_worker_pid: None,
    }
}

fn store_tracking(
    root: &Path,
    previous_version: &str,
    new_version: &str,
    activated_at: u64,
    activated_at_ms: u128,
) -> Result<()> {
    let previous_error_fingerprints = previous_error_fingerprints(root, previous_version);
    let state = new_tracking_state(
        previous_version,
        new_version,
        activated_at,
        activated_at_ms,
        previous_error_fingerprints,
    );
    with_lock(root, || write_state(root, &state))
}

fn previous_error_fingerprints(root: &Path, version: &str) -> BTreeSet<(String, String)> {
    match run_journal::read_version(root.join("run-journal.jsonl"), version) {
        Ok(entries) => entries
            .into_iter()
            .filter(|entry| {
                entry.event == JournalEvent::Finish && entry.result == Some(JournalResult::Error)
            })
            .filter_map(|entry| {
                entry
                    .error_fingerprint
                    .map(|fingerprint| (entry.command, fingerprint))
            })
            .collect(),
        Err(error) => {
            tracing::warn!(%error, version, "failed to read previous-version error fingerprints");
            BTreeSet::new()
        }
    }
}

pub(super) fn record_process_exit(version: &str) {
    if !dirs::is_release_build() {
        return;
    }
    let Some(root) = dirs::armyknife_state_dir() else {
        return;
    };
    if !state_path(&root).is_file() {
        return;
    }
    let should_start = match record_process_exit_at(&root, version, current_time_secs()) {
        Ok(should_start) => should_start,
        Err(error) => {
            tracing::warn!(%error, "failed to record a process result for update rollback");
            return;
        }
    };
    if should_start {
        match spawn_worker() {
            Ok(pid) => {
                record_worker_pid(&root, version, pid);
                eprintln!(
                    "armyknife detected repeated failures in version {version}; automatic rollback is running in the background"
                );
            }
            Err(error) => {
                clear_rollback_started(&root, version);
                tracing::error!(%error, version, "failed to start automatic rollback");
                eprintln!(
                    "armyknife detected repeated failures in version {version}; automatic rollback could not start"
                );
            }
        }
    }
}

fn record_process_exit_at(root: &Path, version: &str, now: u64) -> Result<bool> {
    record_process_exit_at_with(root, version, now, is_process_running)
}

fn record_process_exit_at_with(
    root: &Path,
    version: &str,
    now: u64,
    process_running: impl Fn(u32) -> bool,
) -> Result<bool> {
    with_lock(root, || {
        let Some(mut state) = read_state(root)? else {
            return Ok(false);
        };
        let original_progress = (
            state.consecutive_failures,
            state.last_error.clone(),
            state.rollback_started,
            state.rollback_started_at,
            state.rollback_worker_pid,
        );
        let activation_timestamp_ms = state
            .activated_at_ms
            .unwrap_or_else(|| u128::from(state.activated_at).saturating_mul(1_000));
        if state.bad_version != version {
            if state.previous_version == version
                && now.saturating_sub(state.activated_at) < TRACKING_WINDOW_SECS
                && record_previous_process_errors(
                    root,
                    &mut state,
                    version,
                    activation_timestamp_ms,
                    std::process::id(),
                )?
            {
                write_state(root, &state)?;
            }
            return Ok(false);
        }
        if now.saturating_sub(state.activated_at) >= TRACKING_WINDOW_SECS {
            remove_state(root)?;
            return Ok(false);
        }
        if state.rollback_started && worker_may_be_running(&state, now, process_running) {
            return Ok(false);
        }

        let entries = run_journal::read_rollback_entries(
            root.join("run-journal.jsonl"),
            &state.bad_version,
            &state.previous_version,
            activation_timestamp_ms,
        )?;
        let mut baseline_changed = state.previous_error_fingerprints.is_none();
        let mut active_entries = Vec::new();
        let previous_version = state.previous_version.clone();
        let baseline = state
            .previous_error_fingerprints
            .get_or_insert_with(|| previous_error_fingerprints(root, &previous_version));
        for entry in entries {
            if entry.version == state.bad_version {
                active_entries.push(entry);
            } else if entry.event == JournalEvent::Finish
                && entry.result == Some(JournalResult::Error)
                && let Some(fingerprint) = entry.error_fingerprint
            {
                baseline_changed |= baseline.insert((entry.command, fingerprint));
            }
        }
        let judgment = judge_rollback(&state.bad_version, baseline, &active_entries, &[]);
        let trigger = judgment.trigger;
        let consecutive_failures = judgment
            .consecutive_failures
            .values()
            .copied()
            .max()
            .unwrap_or_default();
        state.rollback_started = false;
        state.rollback_started_at = None;
        state.rollback_worker_pid = None;
        state.consecutive_failures = trigger
            .as_ref()
            .map_or(consecutive_failures, |trigger| trigger.consecutive_failures);
        state.last_error = trigger.as_ref().map(|trigger| {
            format!(
                "{}: {}",
                trigger.command,
                trigger
                    .error_fingerprint
                    .as_deref()
                    .unwrap_or_else(|| failure_reason_label(trigger.reason))
            )
        });
        let should_start = trigger.is_some();
        state.rollback_started = should_start;
        state.rollback_started_at = should_start.then_some(now);
        if baseline_changed
            || (
                state.consecutive_failures,
                state.last_error.as_ref(),
                state.rollback_started,
                state.rollback_started_at,
                state.rollback_worker_pid,
            ) != (
                original_progress.0,
                original_progress.1.as_ref(),
                original_progress.2,
                original_progress.3,
                original_progress.4,
            )
        {
            write_state(root, &state)?;
        }
        Ok(should_start)
    })
}

fn record_previous_process_errors(
    root: &Path,
    state: &mut RollbackState,
    version: &str,
    activation_timestamp_ms: u128,
    pid: u32,
) -> Result<bool> {
    let baseline_was_missing = state.previous_error_fingerprints.is_none();
    let baseline = state
        .previous_error_fingerprints
        .get_or_insert_with(|| previous_error_fingerprints(root, version));
    let entries = run_journal::read_version_for_pid(root.join("run-journal.jsonl"), version, pid)?;
    let errors = entries
        .into_iter()
        .filter(|entry| {
            entry.timestamp_ms >= activation_timestamp_ms
                && entry.event == JournalEvent::Finish
                && entry.result == Some(JournalResult::Error)
        })
        .filter_map(|entry| {
            entry
                .error_fingerprint
                .map(|fingerprint| (entry.command, fingerprint))
        })
        .collect::<BTreeSet<_>>();
    let previous_count = baseline.len();
    baseline.extend(errors);
    Ok(baseline_was_missing || baseline.len() != previous_count)
}

fn failure_reason_label(reason: FailureReason) -> &'static str {
    match reason {
        FailureReason::Panic => "panic",
        FailureReason::NewError => "new error",
        FailureReason::AbnormalExit => "abnormal exit",
        FailureReason::Hung => "hung",
    }
}

fn worker_may_be_running(
    state: &RollbackState,
    now: u64,
    process_running: impl Fn(u32) -> bool,
) -> bool {
    if !state.rollback_started {
        return false;
    }
    match state.rollback_worker_pid {
        Some(pid) => process_running(pid),
        None => state
            .rollback_started_at
            .is_some_and(|started_at| now.saturating_sub(started_at) < WORKER_START_GRACE_SECS),
    }
}

fn is_process_running(pid: u32) -> bool {
    #[cfg(unix)]
    {
        // SAFETY: signal zero checks a PID without sending it a signal.
        let result = unsafe { libc::kill(pid as libc::pid_t, 0) };
        result == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

fn spawn_worker() -> Result<u32> {
    let executable =
        std::env::current_exe().context("failed to resolve the armyknife executable")?;
    spawn_detached_with_pid(&executable, ["rollback-worker"], Some(Path::new("/")), &[])
        .context("failed to spawn the rollback worker")
}

fn record_worker_pid(root: &Path, version: &str, pid: u32) {
    let result = with_lock(root, || {
        let Some(mut state) = read_state(root)? else {
            return Ok(());
        };
        if state.bad_version == version && state.rollback_started {
            state.rollback_worker_pid = Some(pid);
            write_state(root, &state)?;
        }
        Ok(())
    });
    if let Err(error) = result {
        tracing::warn!(%error, "failed to record automatic rollback worker process");
    }
}

fn clear_rollback_started(root: &Path, version: &str) {
    let result = with_lock(root, || {
        let Some(mut state) = read_state(root)? else {
            return Ok(());
        };
        if state.bad_version == version {
            state.rollback_started = false;
            state.rollback_started_at = None;
            state.rollback_worker_pid = None;
            write_state(root, &state)?;
        }
        Ok(())
    });
    if let Err(error) = result {
        tracing::warn!(%error, "failed to reset automatic rollback state after worker startup failed");
    }
}

fn state_path(root: &Path) -> PathBuf {
    root.join(STATE_FILE)
}

fn read_state(root: &Path) -> Result<Option<RollbackState>> {
    match fs::read(state_path(root)) {
        Ok(contents) => Ok(Some(
            serde_json::from_slice(&contents).context("invalid rollback state")?,
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context("failed to read rollback state"),
    }
}

fn write_state(root: &Path, state: &RollbackState) -> Result<()> {
    fs::create_dir_all(root).context("failed to create rollback state directory")?;
    let path = state_path(root);
    let temp_path = root.join(format!(
        ".{STATE_FILE}.{}-{}.tmp",
        std::process::id(),
        current_time_nanos()
    ));
    let result = (|| -> Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .context("failed to create temporary rollback state")?;
        serde_json::to_writer(&mut file, state).context("failed to serialize rollback state")?;
        file.sync_all().context("failed to sync rollback state")?;
        drop(file);
        fs::rename(&temp_path, &path).context("failed to replace rollback state")?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp_path);
    }
    result
}

fn remove_state(root: &Path) -> Result<()> {
    match fs::remove_file(state_path(root)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).context("failed to remove rollback state"),
    }
}

fn with_lock<T>(root: &Path, operation: impl FnOnce() -> Result<T>) -> Result<T> {
    let lock_path = root.join(LOCK_FILE);
    let _lock = FileLock::acquire(&lock_path, || {})?;
    operation()
}

fn current_time_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

fn current_time_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis())
}

fn current_time_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    use rstest::{fixture, rstest};
    use serde_json::json;
    use tempfile::TempDir;

    use super::{
        RollbackState, new_tracking_state, read_state, record_process_exit_at,
        record_process_exit_at_with, store_tracking, with_lock, worker_may_be_running,
    };

    #[fixture]
    fn directory() -> TempDir {
        TempDir::new().unwrap()
    }

    fn initial_state() -> RollbackState {
        RollbackState {
            bad_version: "9.8.7".to_owned(),
            previous_version: "9.8.6".to_owned(),
            activated_at: 100,
            activated_at_ms: Some(100_000),
            previous_error_fingerprints: Some(BTreeSet::new()),
            consecutive_failures: 0,
            last_error: None,
            rollback_started: false,
            rollback_started_at: None,
            rollback_worker_pid: None,
        }
    }

    fn write_failures(root: &Path, version: &str, command: &str, count: u32) {
        write_failures_at(root, version, command, count, 300_000);
    }

    fn write_failures_at(
        root: &Path,
        version: &str,
        command: &str,
        count: u32,
        first_timestamp_ms: u128,
    ) {
        let entries = (1..=count)
            .map(|timestamp| {
                let timestamp_ms = first_timestamp_ms + u128::from(timestamp - 1);
                json!({
                    "schema_version": 1,
                    "event": "finish",
                    "pid": 40 + timestamp,
                    "version": version,
                    "command": command,
                    "timestamp_ms": timestamp_ms,
                    "result": "error",
                    "exit_code": 1,
                    "error_fingerprint": "synthetic failure",
                    "is_network_error": false,
                    "signal": null,
                })
            })
            .map(|entry| serde_json::to_string(&entry).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(root.join("run-journal.jsonl"), format!("{entries}\n")).unwrap();
    }

    fn append_failure_for_pid(
        root: &Path,
        version: &str,
        command: &str,
        pid: u32,
        timestamp_ms: u128,
    ) {
        let entry = json!({
            "schema_version": 1,
            "event": "finish",
            "pid": pid,
            "version": version,
            "command": command,
            "timestamp_ms": timestamp_ms,
            "result": "error",
            "exit_code": 1,
            "error_fingerprint": "synthetic failure",
            "is_network_error": false,
            "signal": null,
        });
        let path = root.join("run-journal.jsonl");
        let mut contents = fs::read_to_string(&path).unwrap_or_default();
        contents.push_str(&serde_json::to_string(&entry).unwrap());
        contents.push('\n');
        fs::write(path, contents).unwrap();
    }

    #[rstest]
    fn starts_rollback_from_three_journal_failures(directory: TempDir) {
        let root = directory.path();
        let state = initial_state();
        with_lock(root, || super::write_state(root, &state)).unwrap();
        write_failures(root, "9.8.7", "fixture inspect", 3);

        let should_start = record_process_exit_at(root, "9.8.7", 101).unwrap();

        let mut expected = state;
        expected.consecutive_failures = 3;
        expected.last_error = Some("fixture inspect: synthetic failure".to_owned());
        expected.rollback_started = true;
        expected.rollback_started_at = Some(101);
        assert_eq!(
            (read_state(root).unwrap(), should_start),
            (Some(expected), true),
        );
    }

    #[rstest]
    fn ignores_same_version_failures_from_an_earlier_activation(directory: TempDir) {
        let root = directory.path();
        let mut state = initial_state();
        state.activated_at = 100;
        state.activated_at_ms = Some(100_900);
        with_lock(root, || super::write_state(root, &state)).unwrap();
        write_failures_at(root, "9.8.7", "fixture inspect", 3, 100_100);

        assert_eq!(
            (
                record_process_exit_at(root, "9.8.7", 101).unwrap(),
                read_state(root).unwrap(),
            ),
            (false, Some(state)),
        );
    }

    #[rstest]
    fn reads_legacy_rollback_state_without_new_fields(directory: TempDir) {
        let root = directory.path();
        let legacy_state = json!({
            "bad_version": "9.8.7",
            "previous_version": "9.8.6",
            "activated_at": 100,
            "consecutive_failures": 0,
            "last_error": null,
            "rollback_started": false,
            "rollback_started_at": null,
            "rollback_worker_pid": null,
        });
        fs::write(
            root.join("update-rollback.json"),
            serde_json::to_vec(&legacy_state).unwrap(),
        )
        .unwrap();
        let expected = RollbackState {
            activated_at_ms: None,
            previous_error_fingerprints: None,
            ..initial_state()
        };

        assert_eq!(read_state(root).unwrap(), Some(expected));
    }

    #[rstest]
    fn keeps_legacy_state_errors_from_triggering_rollback(directory: TempDir) {
        let root = directory.path();
        let legacy_state = json!({
            "bad_version": "9.8.7",
            "previous_version": "9.8.6",
            "activated_at": 100,
            "consecutive_failures": 0,
            "last_error": null,
            "rollback_started": false,
            "rollback_started_at": null,
            "rollback_worker_pid": null,
        });
        fs::write(
            root.join("update-rollback.json"),
            serde_json::to_vec(&legacy_state).unwrap(),
        )
        .unwrap();
        write_failures(root, "9.8.7", "fixture inspect", 3);
        for (pid, timestamp_ms) in [(42, 99_997), (43, 99_998), (44, 99_999)] {
            append_failure_for_pid(root, "9.8.6", "fixture inspect", pid, timestamp_ms);
        }

        let should_start = record_process_exit_at(root, "9.8.7", 101).unwrap();
        let mut expected = initial_state();
        expected.activated_at_ms = None;
        expected.previous_error_fingerprints = Some(BTreeSet::from([(
            "fixture inspect".to_owned(),
            "synthetic failure".to_owned(),
        )]));

        assert_eq!(
            (should_start, read_state(root).unwrap()),
            (false, Some(expected))
        );
    }

    #[rstest]
    fn ignores_processes_from_other_versions(directory: TempDir) {
        let root = directory.path();
        let state = initial_state();
        with_lock(root, || super::write_state(root, &state)).unwrap();

        assert_eq!(
            (
                record_process_exit_at(root, "9.8.6", 101).unwrap(),
                read_state(root).unwrap(),
            ),
            (false, Some(state)),
        );
    }

    #[rstest]
    #[case::before_window_expiry(86_499, true)]
    #[case::at_window_expiry(86_500, false)]
    fn expires_tracking_after_24_hours(
        directory: TempDir,
        #[case] now: u64,
        #[case] expected_active: bool,
    ) {
        let root = directory.path();
        let state = initial_state();
        with_lock(root, || super::write_state(root, &state)).unwrap();

        assert_eq!(
            (
                record_process_exit_at(root, "9.8.7", now).unwrap(),
                read_state(root).unwrap().is_some(),
            ),
            (false, expected_active),
        );
    }

    #[rstest]
    fn tracks_a_newly_activated_version(directory: TempDir) {
        let root = directory.path();
        with_lock(root, || super::write_state(root, &initial_state())).unwrap();
        write_failures(root, "9.8.7", "fixture inspect", 1);
        store_tracking(root, "9.8.7", "9.8.8", 200, 200_000).unwrap();

        assert_eq!(
            read_state(root).unwrap(),
            Some(new_tracking_state(
                "9.8.7",
                "9.8.8",
                200,
                200_000,
                BTreeSet::from([("fixture inspect".to_owned(), "synthetic failure".to_owned(),)]),
            )),
        );
    }

    #[rstest]
    fn captures_an_outgoing_process_error_after_activation(directory: TempDir) {
        let root = directory.path();
        store_tracking(root, "9.8.6", "9.8.7", 200, 200_000).unwrap();
        append_failure_for_pid(
            root,
            "9.8.6",
            "fixture inspect",
            std::process::id(),
            200_001,
        );
        let outgoing_process_result = record_process_exit_at(root, "9.8.6", 201).unwrap();
        let baseline_state = read_state(root).unwrap();
        write_failures(root, "9.8.7", "fixture inspect", 3);
        let new_version_result = record_process_exit_at(root, "9.8.7", 202).unwrap();
        let final_state = read_state(root).unwrap();
        let expected = new_tracking_state(
            "9.8.6",
            "9.8.7",
            200,
            200_000,
            BTreeSet::from([("fixture inspect".to_owned(), "synthetic failure".to_owned())]),
        );

        assert_eq!(
            (
                outgoing_process_result,
                baseline_state,
                new_version_result,
                final_state,
            ),
            (false, Some(expected.clone()), false, Some(expected)),
        );
    }

    #[rstest]
    fn merges_late_previous_version_errors_before_judging(directory: TempDir) {
        let root = directory.path();
        store_tracking(root, "9.8.6", "9.8.7", 200, 200_000).unwrap();
        write_failures(root, "9.8.7", "fixture inspect", 3);
        append_failure_for_pid(root, "9.8.6", "fixture inspect", 44, 200_001);

        let expected = new_tracking_state(
            "9.8.6",
            "9.8.7",
            200,
            200_000,
            BTreeSet::from([("fixture inspect".to_owned(), "synthetic failure".to_owned())]),
        );
        assert_eq!(
            (
                record_process_exit_at(root, "9.8.7", 201).unwrap(),
                read_state(root).unwrap(),
            ),
            (false, Some(expected)),
        );
    }

    #[rstest]
    fn keeps_the_previous_error_baseline_after_journal_rotation(directory: TempDir) {
        let root = directory.path();
        write_failures(root, "9.8.6", "fixture inspect", 1);
        store_tracking(root, "9.8.6", "9.8.7", 200, 200_000).unwrap();
        write_failures(root, "9.8.7", "fixture inspect", 3);

        let state = read_state(root).unwrap().unwrap();
        assert_eq!(
            (
                record_process_exit_at(root, "9.8.7", 201).unwrap(),
                read_state(root).unwrap(),
            ),
            (false, Some(state)),
        );
    }

    #[rstest]
    fn treats_errors_as_new_when_the_previous_version_has_no_journal(directory: TempDir) {
        let root = directory.path();
        store_tracking(root, "9.8.6", "9.8.7", 200, 200_000).unwrap();
        write_failures(root, "9.8.7", "fixture inspect", 3);

        let mut expected = new_tracking_state("9.8.6", "9.8.7", 200, 200_000, BTreeSet::new());
        expected.consecutive_failures = 3;
        expected.last_error = Some("fixture inspect: synthetic failure".to_owned());
        expected.rollback_started = true;
        expected.rollback_started_at = Some(201);
        assert_eq!(
            (
                record_process_exit_at(root, "9.8.7", 201).unwrap(),
                read_state(root).unwrap(),
            ),
            (true, Some(expected)),
        );
    }

    #[rstest]
    fn does_not_schedule_a_second_rollback_while_worker_is_alive(directory: TempDir) {
        let root = directory.path();
        let mut state = initial_state();
        state.consecutive_failures = 3;
        state.rollback_started = true;
        state.rollback_started_at = Some(100);
        state.rollback_worker_pid = Some(42);
        with_lock(root, || super::write_state(root, &state)).unwrap();

        assert_eq!(
            (
                record_process_exit_at_with(root, "9.8.7", 101, |_| true,).unwrap(),
                read_state(root).unwrap(),
            ),
            (false, Some(state)),
        );
    }

    #[rstest]
    fn retries_a_rollback_after_its_worker_exits(directory: TempDir) {
        let root = directory.path();
        let mut state = initial_state();
        state.consecutive_failures = 3;
        state.rollback_started = true;
        state.rollback_started_at = Some(100);
        state.rollback_worker_pid = Some(42);
        with_lock(root, || super::write_state(root, &state)).unwrap();
        write_failures(root, "9.8.7", "fixture inspect", 3);

        let should_start = record_process_exit_at_with(root, "9.8.7", 101, |_| false).unwrap();
        let expected = RollbackState {
            consecutive_failures: 3,
            last_error: Some("fixture inspect: synthetic failure".to_owned()),
            rollback_started: true,
            rollback_started_at: Some(101),
            rollback_worker_pid: None,
            ..state
        };

        assert_eq!(
            (read_state(root).unwrap(), should_start),
            (Some(expected), true)
        );
    }

    #[test]
    fn waits_for_worker_startup_before_retrying() {
        let mut state = initial_state();
        state.rollback_started = true;
        state.rollback_started_at = Some(100);

        assert_eq!((worker_may_be_running(&state, 101, |_| false),), (true,));
    }
}
