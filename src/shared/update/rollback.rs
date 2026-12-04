use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use indoc::formatdoc;
use serde::{Deserialize, Serialize};

use super::lock::FileLock;
use super::{FailureReason, judge_rollback};
use crate::infra::process::spawn_detached_with_pid;
use crate::infra::tq::TqClient;
use crate::shared::dirs;
use crate::shared::run_journal::{self, JournalEvent, JournalResult};

const TRACKING_WINDOW_SECS: u64 = 24 * 60 * 60;
const WORKER_START_GRACE_SECS: u64 = 30;
const STATE_FILE: &str = "update-rollback.json";
const LOCK_FILE: &str = "update-rollback.lock";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RollbackState {
    bad_version: String,
    previous_version: String,
    activated_at: u64,
    #[serde(default)]
    previous_error_fingerprints: BTreeSet<(String, String)>,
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
    if let Err(error) = store_tracking(&root, previous_version, new_version, current_time_secs()) {
        tracing::warn!(%error, "failed to record the newly activated version for rollback");
    }
}

fn new_tracking_state(
    previous_version: &str,
    new_version: &str,
    activated_at: u64,
    previous_error_fingerprints: BTreeSet<(String, String)>,
) -> RollbackState {
    RollbackState {
        bad_version: new_version.to_owned(),
        previous_version: previous_version.to_owned(),
        activated_at,
        previous_error_fingerprints,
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
) -> Result<()> {
    let previous_error_fingerprints = previous_error_fingerprints(root, previous_version);
    let state = new_tracking_state(
        previous_version,
        new_version,
        activated_at,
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
        if state.bad_version != version {
            return Ok(false);
        }
        if now.saturating_sub(state.activated_at) >= TRACKING_WINDOW_SECS {
            remove_state(root)?;
            return Ok(false);
        }
        if state.rollback_started && worker_may_be_running(&state, now, process_running) {
            return Ok(false);
        }

        let activation_timestamp_ms = u128::from(state.activated_at).saturating_mul(1_000);
        let entries =
            run_journal::read_version(root.join("run-journal.jsonl"), &state.bad_version)?
                .into_iter()
                .filter(|entry| {
                    entry.version != state.bad_version
                        || entry.timestamp_ms >= activation_timestamp_ms
                })
                .collect::<Vec<_>>();
        let judgment = judge_rollback(
            &state.bad_version,
            &state.previous_error_fingerprints,
            &entries,
            &[],
        );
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
        if (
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
        ) {
            write_state(root, &state)?;
        }
        Ok(should_start)
    })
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

#[derive(Debug, PartialEq, Eq)]
struct WorkerOutcome {
    restored_version: Option<String>,
    manual_action: bool,
    result_detail: String,
}

fn worker_outcome(
    previous_version: &str,
    rollback_result: Result<super::install::KeptRollback>,
) -> Option<WorkerOutcome> {
    match rollback_result {
        Ok(super::install::KeptRollback::Stale) => None,
        Ok(super::install::KeptRollback::Restored {
            rejection_result: Ok(()),
        }) => Some(WorkerOutcome {
            restored_version: Some(previous_version.to_owned()),
            manual_action: false,
            result_detail: "前のバージョンの self-check に通過し、復元した".to_owned(),
        }),
        Ok(super::install::KeptRollback::Restored {
            rejection_result: Err(error),
        }) => Some(WorkerOutcome {
            restored_version: Some(previous_version.to_owned()),
            manual_action: true,
            result_detail: format!(
                "前のバージョンに戻したが、不良バージョンを自動更新の対象外にできなかった: {error}"
            ),
        }),
        Err(error) => Some(WorkerOutcome {
            restored_version: None,
            manual_action: true,
            result_detail: format!("自動ロールバックを実行できなかった: {error:#}"),
        }),
    }
}

pub(super) fn run_worker() {
    if !dirs::is_release_build() {
        return;
    }
    let Some(root) = dirs::armyknife_state_dir() else {
        return;
    };
    let state = match with_lock(&root, || read_state(&root)) {
        Ok(Some(state)) if state.rollback_started => state,
        Ok(_) => return,
        Err(error) => {
            report_failure(
                &root,
                None,
                &format!("failed to read rollback state: {error}"),
            );
            return;
        }
    };

    let rollback_result =
        super::install::switch_to_kept_and_reject(&state.previous_version, &state.bad_version);
    let Some(outcome) = worker_outcome(&state.previous_version, rollback_result) else {
        if let Err(error) = clear_tracking_state(&root, &state) {
            tracing::warn!(%error, "failed to clear superseded automatic rollback state");
        }
        return;
    };

    if let Err(error) = clear_tracking_state(&root, &state) {
        tracing::warn!(%error, "failed to clear completed automatic rollback state");
    }
    create_alert_task(
        &root,
        &state,
        outcome.restored_version.as_deref(),
        outcome.manual_action,
        &outcome.result_detail,
    );
}

fn clear_tracking_state(root: &Path, completed_state: &RollbackState) -> Result<()> {
    with_lock(root, || {
        let Some(state) = read_state(root)? else {
            return Ok(());
        };
        if state.bad_version == completed_state.bad_version
            && state.activated_at == completed_state.activated_at
        {
            remove_state(root)?;
        }
        Ok(())
    })
}

fn create_alert_task(
    root: &Path,
    state: &RollbackState,
    restored_version: Option<&str>,
    manual_action: bool,
    result_detail: &str,
) {
    let title = format!(
        "armyknife auto-rollback: {} failed repeatedly",
        state.bad_version
    );
    let description = alert_description(state, restored_version, result_detail);
    let Some(client) = TqClient::detect() else {
        report_failure(
            root,
            Some(&state.bad_version),
            &format!(
                "tq is not available; alert task was not created; {result_detail}; last error: {}",
                state.last_error.as_deref().unwrap_or("unknown"),
            ),
        );
        return;
    };
    match client.create_alert_task(&title, &description) {
        Ok(()) => {
            let action = if manual_action {
                "manual action is required"
            } else {
                "rollback succeeded"
            };
            eprintln!(
                "armyknife automatic rollback for version {} finished; {action}; tq alert created",
                state.bad_version
            );
            tracing::warn!(bad_version = %state.bad_version, restored = restored_version.unwrap_or("none"), manual_action, "automatic rollback finished and tq alert was created");
        }
        Err(error) => report_failure(
            root,
            Some(&state.bad_version),
            &format!(
                "tq alert task could not be created: {error}; {result_detail}; last error: {}",
                state.last_error.as_deref().unwrap_or("unknown"),
            ),
        ),
    }
}

fn alert_description(
    state: &RollbackState,
    restored_version: Option<&str>,
    result_detail: &str,
) -> String {
    let restored = restored_version.unwrap_or("なし。手動対応が必要");
    formatdoc! {"
        ## なぜやるか

        armyknife のバージョン {} で、同じコマンドの失敗が {} 回連続して発生した

        ## やること

        自動ロールバックの結果: {result_detail}
        失敗したバージョン: {}
        復元したバージョン: {restored}
        最後のエラー: {}

        ## 完了条件

        - [ ] ロールバック結果を確認する
        ",
        state.bad_version,
        state.consecutive_failures,
        state.bad_version,
        state.last_error.as_deref().unwrap_or("unknown"),
    }
}

fn report_failure(root: &Path, bad_version: Option<&str>, detail: &str) {
    let detail = detail.replace(['\n', '\r'], " ");
    let line = format!(
        "armyknife automatic rollback{} needs attention: {detail}",
        bad_version
            .map(|version| format!(" for version {version}"))
            .unwrap_or_default(),
    );
    eprintln!("{line}");
    tracing::error!(%line, "automatic rollback alert fallback");
    if let Err(error) = append_log(root, &line) {
        tracing::warn!(%error, "failed to append automatic rollback details to the state log");
    }
}

fn append_log(root: &Path, line: &str) -> io::Result<()> {
    fs::create_dir_all(root)?;
    let path = root.join("update-rollback.log");
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{} {line}", current_time_secs())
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

    use indoc::formatdoc;
    use rstest::{fixture, rstest};
    use serde_json::json;
    use tempfile::TempDir;

    use super::{
        RollbackState, WorkerOutcome, alert_description, clear_tracking_state, new_tracking_state,
        read_state, record_process_exit_at, record_process_exit_at_with, store_tracking, with_lock,
        worker_may_be_running, worker_outcome,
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
            previous_error_fingerprints: BTreeSet::new(),
            consecutive_failures: 0,
            last_error: None,
            rollback_started: false,
            rollback_started_at: None,
            rollback_worker_pid: None,
        }
    }

    fn write_failures(root: &Path, version: &str, command: &str, count: u32) {
        let entries = (1..=count)
            .map(|timestamp| {
                let timestamp_ms = 100_000 + u128::from(timestamp);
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
        state.activated_at = 1_000;
        with_lock(root, || super::write_state(root, &state)).unwrap();
        write_failures(root, "9.8.7", "fixture inspect", 3);

        assert_eq!(
            (
                record_process_exit_at(root, "9.8.7", 1_001).unwrap(),
                read_state(root).unwrap(),
            ),
            (false, Some(state)),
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
        store_tracking(root, "9.8.7", "9.8.8", 200).unwrap();

        assert_eq!(
            read_state(root).unwrap(),
            Some(new_tracking_state(
                "9.8.7",
                "9.8.8",
                200,
                BTreeSet::from([("fixture inspect".to_owned(), "synthetic failure".to_owned(),)]),
            )),
        );
    }

    #[rstest]
    fn keeps_the_previous_error_baseline_after_journal_rotation(directory: TempDir) {
        let root = directory.path();
        write_failures(root, "9.8.6", "fixture inspect", 1);
        store_tracking(root, "9.8.6", "9.8.7", 200).unwrap();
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
        store_tracking(root, "9.8.6", "9.8.7", 200).unwrap();
        write_failures(root, "9.8.7", "fixture inspect", 3);

        let mut expected = new_tracking_state("9.8.6", "9.8.7", 200, BTreeSet::new());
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

    #[rstest]
    fn worker_outcome_reports_a_refused_self_check() {
        assert_eq!(
            worker_outcome("1.9.0", Err(anyhow::anyhow!("self-check failed"))),
            Some(WorkerOutcome {
                restored_version: None,
                manual_action: true,
                result_detail: "自動ロールバックを実行できなかった: self-check failed".to_owned(),
            }),
        );
    }

    #[rstest]
    fn worker_outcome_reports_a_successful_restoration() {
        assert_eq!(
            worker_outcome(
                "1.9.0",
                Ok(super::super::install::KeptRollback::Restored {
                    rejection_result: Ok(()),
                }),
            ),
            Some(WorkerOutcome {
                restored_version: Some("1.9.0".to_owned()),
                manual_action: false,
                result_detail: "前のバージョンの self-check に通過し、復元した".to_owned(),
            }),
        );
    }

    #[rstest]
    fn worker_outcome_ignores_a_newer_version_that_superseded_the_rollback() {
        assert_eq!(
            worker_outcome("1.9.0", Ok(super::super::install::KeptRollback::Stale)),
            None,
        );
    }

    #[rstest]
    #[case::restored_version(Some("1.9.0"), "1.9.0")]
    #[case::manual_action_required(None, "なし。手動対応が必要")]
    fn alert_description_matches_the_task_template_and_names_both_versions_and_last_error(
        #[case] restored_version: Option<&str>,
        #[case] restored_description: &str,
    ) {
        let state = RollbackState {
            consecutive_failures: 3,
            last_error: Some("fixture inspect: synthetic failure".to_owned()),
            ..initial_state()
        };

        let expected = formatdoc! {"
            ## なぜやるか

            armyknife のバージョン 9.8.7 で、同じコマンドの失敗が 3 回連続して発生した

            ## やること

            自動ロールバックの結果: 前のバージョンを復元した
            失敗したバージョン: 9.8.7
            復元したバージョン: {restored_description}
            最後のエラー: fixture inspect: synthetic failure

            ## 完了条件

            - [ ] ロールバック結果を確認する
            "};

        assert_eq!(
            alert_description(&state, restored_version, "前のバージョンを復元した"),
            expected,
        );
    }

    #[rstest]
    fn rollback_cleanup_preserves_tracking_for_a_newer_activation(directory: TempDir) {
        let root = directory.path();
        let completed_state = initial_state();
        store_tracking(root, "2.0.0", "3.0.0", 200).unwrap();
        clear_tracking_state(root, &completed_state).unwrap();

        assert_eq!(
            read_state(root).unwrap(),
            Some(new_tracking_state("2.0.0", "3.0.0", 200, BTreeSet::new())),
        );
    }
}
