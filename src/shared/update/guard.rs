use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::lock::FileLock;
use super::versions::{install_location, versioned_binary_path, versions_dir};
use crate::infra::process::spawn_detached_with_pid;
use crate::infra::process::{process_start_time, process_start_time_matches};
use crate::shared::{dirs, run_journal};

const GUARD_FILE: &str = "update-guard.json";
const GUARD_LOCK_FILE: &str = "update-guard.lock";
const GUARD_SUPPORT_CHECK_TIMEOUT: Duration = Duration::from_secs(5);
const GUARD_RETRY_BASE_MS: u128 = 60 * 1_000;
const GUARD_RETRY_MAX_MS: u128 = 30 * 60 * 1_000;
const GUARD_FAILURE_ALERT_THRESHOLD: u32 = 5;
pub(super) const TRACKING_WINDOW_MS: u128 = 24 * 60 * 60 * 1_000;

mod alert;
mod monitor;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct GuardState {
    pub(super) bad_version: String,
    pub(super) previous_version: String,
    pub(super) activated_at_ms: u128,
    #[serde(default)]
    pub(super) previous_error_fingerprints: BTreeSet<(String, String)>,
    #[serde(default)]
    pub(super) observed_failures: Vec<ObservedFailureRecord>,
    #[serde(default)]
    pub(super) last_error: Option<String>,
    #[serde(default)]
    pub(super) guard_pid: Option<u32>,
    #[serde(default)]
    pub(super) guard_process_start_time: Option<String>,
    #[serde(default)]
    pub(super) guard_supported: Option<bool>,
    #[serde(default)]
    pub(super) candidate_self_check_passed: bool,
    #[serde(default)]
    pub(super) guard_failure_count: u32,
    #[serde(default)]
    pub(super) guard_last_failure_ms: Option<u128>,
    #[serde(default)]
    pub(super) guard_restart_abandoned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ObservedFailureRecordKind {
    AbnormalExit,
    Hung,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ObservedFailureRecord {
    pub(super) pid: u32,
    pub(super) command: String,
    pub(super) started_at_ms: u128,
    pub(super) timestamp_ms: u128,
    pub(super) kind: ObservedFailureRecordKind,
    #[serde(default)]
    pub(super) process_start_time: Option<String>,
}

pub(super) enum CandidateSelfCheckResult {
    Passed(GuardState),
    Rejected(anyhow::Error),
}

pub(super) fn track_update(previous_version: &str, new_version: &str) {
    if !dirs::is_release_build() {
        return;
    }
    let Some(state_dir) = dirs::armyknife_state_dir() else {
        tracing::warn!("could not determine the state directory for update guard tracking");
        return;
    };
    let Ok(version_root) = versions_dir() else {
        return;
    };
    let state = GuardState {
        bad_version: new_version.to_owned(),
        previous_version: previous_version.to_owned(),
        activated_at_ms: current_time_millis(),
        previous_error_fingerprints: previous_error_fingerprints(&state_dir, previous_version),
        observed_failures: Vec::new(),
        last_error: None,
        guard_pid: None,
        guard_process_start_time: None,
        guard_supported: None,
        candidate_self_check_passed: false,
        guard_failure_count: 0,
        guard_last_failure_ms: None,
        guard_restart_abandoned: false,
    };
    if let Err(error) = with_lock(&state_dir, || write_state(&state_dir, &state)) {
        tracing::warn!(%error, "failed to start the update guard");
        eprintln!("armyknife could not start the update guard: {error:#}");
        return;
    }
    let supported = match guard_command_supported(&version_root, previous_version) {
        Ok(supported) => supported,
        Err(error) => {
            tracing::warn!(%error, previous_version, "could not check previous version update guard support");
            record_guard_failure(&state_dir, &state, &error.to_string());
            return;
        }
    };
    if !supported {
        tracing::warn!(
            previous_version,
            "previous version does not support the update guard"
        );
        eprintln!(
            "armyknife could not start the update guard: previous version {previous_version} does not support it"
        );
    }
    if let Err(error) =
        record_guard_support_and_launch(&state_dir, &version_root, &state, supported)
    {
        tracing::warn!(%error, "failed to start the update guard");
        eprintln!("armyknife could not start the update guard: {error:#}");
        if supported {
            record_guard_failure(&state_dir, &state, &error.to_string());
        }
    }
}

pub(super) fn ensure_guard_for_current_version() {
    if !dirs::is_release_build() {
        return;
    }
    let Some(state_dir) = dirs::armyknife_state_dir() else {
        return;
    };
    let Ok(version_root) = versions_dir() else {
        return;
    };
    let state = match with_lock(&state_dir, || read_state(&state_dir)) {
        Ok(Some(state)) => state,
        Ok(None) => return,
        Err(error) => {
            tracing::warn!(%error, "failed to read update guard state");
            return;
        }
    };
    let now = current_time_millis();
    if state.bad_version != env!("CARGO_PKG_VERSION")
        || now < state.activated_at_ms
        || now - state.activated_at_ms >= TRACKING_WINDOW_MS
        || state.guard_supported == Some(false)
        || state.guard_restart_abandoned
        || guard_is_running(&state)
        || !guard_retry_due(&state, now)
    {
        return;
    }
    let running_executable = match std::env::current_exe() {
        Ok(executable) => executable,
        Err(error) => {
            tracing::warn!(%error, "failed to determine the running executable for the update guard");
            return;
        }
    };
    match install_location(&version_root, &running_executable) {
        Ok(location) if location.version.as_deref() == Some(state.bad_version.as_str()) => {}
        Ok(_) => return,
        Err(error) => {
            tracing::warn!(%error, "failed to inspect the installed version for the update guard");
            return;
        }
    }
    let supported = match state.guard_supported {
        Some(supported) => supported,
        None => match guard_command_supported(&version_root, &state.previous_version) {
            Ok(supported) => supported,
            Err(error) => {
                tracing::warn!(%error, "could not check previous version update guard support");
                record_guard_failure(&state_dir, &state, &error.to_string());
                return;
            }
        },
    };
    if !supported {
        tracing::warn!(version = %state.previous_version, "previous version does not support the update guard");
    }
    if let Err(error) =
        record_guard_support_and_launch(&state_dir, &version_root, &state, supported)
    {
        tracing::warn!(%error, "failed to restore the update guard");
        if supported {
            record_guard_failure(&state_dir, &state, &error.to_string());
        }
    }
}

pub(super) fn run_guard() {
    monitor::run_guard();
}

fn launch_guard(state_dir: &Path, version_root: &Path, mut state: GuardState) -> Result<()> {
    if guard_is_running(&state) {
        return Ok(());
    }
    let executable = versioned_binary_path(version_root, &state.previous_version)?;
    anyhow::ensure!(
        executable.is_file(),
        "previous version {} is not kept at {}",
        state.previous_version,
        executable.display()
    );
    let pid = spawn_detached_with_pid(&executable, ["update-guard"], Some(Path::new("/")), &[])
        .context("failed to spawn the previous-version update guard")?;
    state.guard_pid = Some(pid);
    state.guard_process_start_time = process_start_time(pid);
    write_state(state_dir, &state)
}

fn guard_command_supported(version_root: &Path, version: &str) -> Result<bool> {
    let executable = versioned_binary_path(version_root, version)?;
    anyhow::ensure!(
        executable.is_file(),
        "previous version {version} is not kept at {}",
        executable.display()
    );
    let mut command = crate::shared::command::new(&executable);
    command.args(["update-guard", "--help"]);
    let output = crate::infra::process::run_with_timeout(command, GUARD_SUPPORT_CHECK_TIMEOUT)
        .context("failed to check previous version update guard support")?;
    Ok(output.status.success())
}

fn record_guard_support_and_launch(
    state_dir: &Path,
    version_root: &Path,
    expected: &GuardState,
    supported: bool,
) -> Result<()> {
    with_lock(state_dir, || {
        let Some(mut current) = read_state(state_dir)? else {
            return Ok(());
        };
        if !monitor::same_tracking_window(expected, &current) {
            return Ok(());
        }
        current.guard_supported = Some(supported);
        if supported {
            launch_guard(state_dir, version_root, current)
        } else {
            write_state(state_dir, &current)
        }
    })
}

pub(super) fn guard_is_running(state: &GuardState) -> bool {
    guard_is_running_with(state, process_start_time_matches)
}

fn guard_is_running_with(
    state: &GuardState,
    process_matches: impl FnOnce(u32, &str) -> bool,
) -> bool {
    state
        .guard_pid
        .zip(state.guard_process_start_time.as_deref())
        .is_some_and(|(pid, start)| process_matches(pid, start))
}

fn guard_retry_due(state: &GuardState, now_ms: u128) -> bool {
    !state.guard_restart_abandoned
        && state.guard_last_failure_ms.is_none_or(|failed_at| {
            now_ms >= failed_at.saturating_add(guard_retry_delay_ms(state.guard_failure_count))
        })
}

fn guard_retry_delay_ms(failure_count: u32) -> u128 {
    let exponent = failure_count.saturating_sub(1).min(10);
    GUARD_RETRY_BASE_MS
        .saturating_mul(1_u128 << exponent)
        .min(GUARD_RETRY_MAX_MS)
}

pub(super) fn record_guard_failure(state_dir: &Path, expected: &GuardState, message: &str) {
    record_guard_failure_with(state_dir, expected, message, |state, outcome| {
        alert::create_alert_task(state_dir, state, outcome);
    });
}

fn record_guard_failure_with(
    state_dir: &Path,
    expected: &GuardState,
    message: &str,
    notify: impl FnOnce(&GuardState, alert::RollbackOutcome),
) {
    let result = with_lock(state_dir, || {
        let Some(mut current) = read_state(state_dir)? else {
            return Ok(None);
        };
        if !monitor::same_tracking_window(expected, &current) || current.guard_restart_abandoned {
            return Ok(None);
        }
        current.guard_failure_count = current.guard_failure_count.saturating_add(1);
        current.guard_last_failure_ms = Some(current_time_millis());
        current.last_error = Some(message.to_owned());
        current.guard_pid = None;
        current.guard_process_start_time = None;
        let should_alert = current.guard_failure_count >= GUARD_FAILURE_ALERT_THRESHOLD;
        current.guard_restart_abandoned = should_alert;
        write_state(state_dir, &current)?;
        Ok(should_alert.then_some(current))
    });
    match result {
        Ok(Some(state)) => notify(
            &state,
            alert::RollbackOutcome {
                restored_version: None,
                manual_action: true,
                detail: format!(
                    "見張り役の起動が{}回失敗したため再試行を停止した: {}",
                    state.guard_failure_count,
                    state.last_error.as_deref().unwrap_or("unknown"),
                ),
            },
        ),
        Ok(None) => {}
        Err(error) => tracing::warn!(%error, "failed to record update guard restart backoff"),
    }
}

pub(super) fn mark_candidate_self_check_passed(
    state_dir: &Path,
    expected: &GuardState,
) -> Result<GuardState> {
    with_lock(state_dir, || {
        let Some(mut current) = read_state(state_dir)? else {
            anyhow::bail!("update guard state disappeared after self-check");
        };
        anyhow::ensure!(
            monitor::same_tracking_window(expected, &current),
            "update guard tracking window changed after self-check"
        );
        current.candidate_self_check_passed = true;
        write_state(state_dir, &current)?;
        Ok(current)
    })
}

pub(super) fn check_candidate_once(
    state_dir: &Path,
    expected: &GuardState,
    check: impl FnOnce() -> Result<()>,
) -> Result<CandidateSelfCheckResult> {
    if expected.candidate_self_check_passed {
        return Ok(CandidateSelfCheckResult::Passed(expected.clone()));
    }
    if let Err(error) = check() {
        return Ok(CandidateSelfCheckResult::Rejected(error));
    }
    mark_candidate_self_check_passed(state_dir, expected).map(CandidateSelfCheckResult::Passed)
}

pub(super) fn previous_error_fingerprints(
    state_dir: &Path,
    version: &str,
) -> BTreeSet<(String, String)> {
    match run_journal::read_version(state_dir.join("run-journal.jsonl"), version) {
        Ok(entries) => entries
            .into_iter()
            .filter(|entry| {
                entry.event == run_journal::JournalEvent::Finish
                    && entry.result == Some(run_journal::JournalResult::Error)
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

pub(super) fn read_state(state_dir: &Path) -> Result<Option<GuardState>> {
    match fs::read(state_path(state_dir)) {
        Ok(contents) => Ok(Some(
            serde_json::from_slice(&contents).context("invalid update guard state")?,
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context("failed to read update guard state"),
    }
}

pub(super) fn write_state(state_dir: &Path, state: &GuardState) -> Result<()> {
    fs::create_dir_all(state_dir).context("failed to create update guard state directory")?;
    let path = state_path(state_dir);
    let temp_path = state_dir.join(format!(
        ".{GUARD_FILE}.{}-{}.tmp",
        std::process::id(),
        current_time_millis()
    ));
    let result = (|| -> Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .context("failed to create temporary update guard state")?;
        serde_json::to_writer(&mut file, state)
            .context("failed to serialize update guard state")?;
        file.sync_all()
            .context("failed to sync update guard state")?;
        drop(file);
        fs::rename(&temp_path, &path).context("failed to replace update guard state")?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp_path);
    }
    result
}

pub(super) fn remove_state(state_dir: &Path) -> Result<()> {
    match fs::remove_file(state_path(state_dir)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).context("failed to remove update guard state"),
    }
}

pub(super) fn with_lock<T>(state_dir: &Path, operation: impl FnOnce() -> Result<T>) -> Result<T> {
    let _lock = FileLock::acquire(&state_dir.join(GUARD_LOCK_FILE), || {})?;
    operation()
}

fn state_path(state_dir: &Path) -> PathBuf {
    state_dir.join(GUARD_FILE)
}

fn current_time_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    use anyhow::anyhow;
    use tempfile::TempDir;

    use super::{
        CandidateSelfCheckResult, GuardState, check_candidate_once, guard_is_running_with,
        guard_retry_delay_ms, guard_retry_due, read_state, record_guard_failure,
        record_guard_failure_with, record_guard_support_and_launch, with_lock, write_state,
    };

    #[test]
    fn matches_the_recorded_guard_process_identity_through_the_process_boundary() {
        let state = GuardState {
            bad_version: "9.8.7".to_owned(),
            previous_version: "9.8.6".to_owned(),
            activated_at_ms: 1_000,
            previous_error_fingerprints: BTreeSet::new(),
            observed_failures: Vec::new(),
            last_error: None,
            guard_pid: Some(19),
            guard_process_start_time: Some("fixture-process-start".to_owned()),
            guard_supported: Some(true),
            candidate_self_check_passed: false,
            guard_failure_count: 0,
            guard_last_failure_ms: None,
            guard_restart_abandoned: false,
        };
        let current = guard_is_running_with(&state, |pid, start| {
            pid == 19 && start == "fixture-process-start"
        });
        let mut unverified = state.clone();
        unverified.guard_process_start_time = None;
        let mut mismatched = state;
        mismatched.guard_process_start_time = Some("different-process".to_owned());
        let mut unverified_matcher_calls = 0;
        let unverified_is_running = guard_is_running_with(&unverified, |_, _| {
            unverified_matcher_calls += 1;
            true
        });

        assert_eq!(
            (
                current,
                guard_is_running_with(&mismatched, |pid, start| {
                    pid == 19 && start == "fixture-process-start"
                }),
                unverified_is_running,
                unverified_matcher_calls,
            ),
            (true, false, false, 0),
        );
    }

    #[test]
    fn backs_off_guard_restarts_with_a_capped_exponential_delay() {
        let mut state = guard_state();
        state.guard_failure_count = 1;
        state.guard_last_failure_ms = Some(10_000);

        let early = guard_retry_due(&state, 10_000 + guard_retry_delay_ms(1) - 1);
        let due = guard_retry_due(&state, 10_000 + guard_retry_delay_ms(1));
        state.guard_failure_count = 20;

        assert_eq!(
            (early, due, guard_retry_delay_ms(20)),
            (false, true, 30 * 60 * 1_000),
        );
    }

    #[test]
    fn records_guard_failures_and_skips_a_repeated_candidate_self_check() {
        let directory = TempDir::new().unwrap();
        let state = guard_state();
        with_lock(directory.path(), || write_state(directory.path(), &state)).unwrap();

        record_guard_failure(directory.path(), &state, "synthetic watcher failure");
        let failed = read_state(directory.path()).unwrap().unwrap();
        let mut expected_failed = state.clone();
        expected_failed.guard_failure_count = 1;
        expected_failed.guard_last_failure_ms = failed.guard_last_failure_ms;
        expected_failed.last_error = Some("synthetic watcher failure".to_owned());
        let retry_due = failed.guard_last_failure_ms.is_some_and(|failed_at| {
            guard_retry_due(&failed, failed_at + super::GUARD_RETRY_BASE_MS)
        });
        assert_eq!((&failed, retry_due), (&expected_failed, true));

        let mut check_calls = 0;
        let passed = check_candidate_once(directory.path(), &failed, || {
            check_calls += 1;
            Ok(())
        })
        .unwrap();
        let passed_succeeded = matches!(passed, CandidateSelfCheckResult::Passed(_));
        let persisted_state = read_state(directory.path()).unwrap().unwrap();
        let restarted = check_candidate_once(directory.path(), &persisted_state, || {
            check_calls += 1;
            Ok(())
        })
        .unwrap();
        let restarted_state_matches = matches!(restarted, CandidateSelfCheckResult::Passed(state) if state == persisted_state);
        let mut expected_passed_state = failed;
        expected_passed_state.candidate_self_check_passed = true;

        assert_eq!(
            (
                passed_succeeded,
                persisted_state,
                check_calls,
                restarted_state_matches,
            ),
            (true, expected_passed_state, 1, true),
        );
    }

    #[test]
    fn abandons_repeated_guard_restarts_and_alerts_once() {
        let directory = TempDir::new().unwrap();
        let state = guard_state();
        with_lock(directory.path(), || write_state(directory.path(), &state)).unwrap();
        let alerts = RefCell::new(Vec::new());

        for _ in 0..super::GUARD_FAILURE_ALERT_THRESHOLD {
            record_guard_failure_with(
                directory.path(),
                &state,
                "synthetic watcher failure",
                |state, outcome| {
                    alerts.borrow_mut().push((
                        state.guard_failure_count,
                        state.guard_restart_abandoned,
                        outcome.manual_action,
                        outcome.detail,
                    ));
                },
            );
        }
        record_guard_failure_with(
            directory.path(),
            &state,
            "another synthetic failure",
            |state, outcome| {
                alerts.borrow_mut().push((
                    state.guard_failure_count,
                    state.guard_restart_abandoned,
                    outcome.manual_action,
                    outcome.detail,
                ));
            },
        );

        let failed = read_state(directory.path()).unwrap().unwrap();
        assert_eq!(
            (
                failed.guard_failure_count,
                failed.guard_restart_abandoned,
                guard_retry_due(&failed, u128::MAX),
                alerts.into_inner(),
            ),
            (
                super::GUARD_FAILURE_ALERT_THRESHOLD,
                true,
                false,
                vec![(
                    super::GUARD_FAILURE_ALERT_THRESHOLD,
                    true,
                    true,
                    format!(
                        "見張り役の起動が{}回失敗したため再試行を停止した: synthetic watcher failure",
                        super::GUARD_FAILURE_ALERT_THRESHOLD,
                    ),
                )],
            ),
        );
    }

    #[test]
    fn rejects_a_failed_candidate_self_check() {
        let directory = TempDir::new().unwrap();
        let state = guard_state();
        with_lock(directory.path(), || write_state(directory.path(), &state)).unwrap();

        let result = check_candidate_once(directory.path(), &state, || {
            Err(anyhow!("synthetic self-check failure"))
        })
        .unwrap();
        let rejected = match result {
            CandidateSelfCheckResult::Rejected(error) => error.to_string(),
            CandidateSelfCheckResult::Passed(_) => "unexpected pass".to_owned(),
        };

        assert_eq!(
            (rejected, read_state(directory.path()).unwrap().unwrap()),
            ("synthetic self-check failure".to_owned(), state),
        );
    }

    fn guard_state() -> GuardState {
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

    #[test]
    fn records_when_the_previous_version_does_not_support_the_guard() {
        let directory = TempDir::new().expect("temporary directory should be created");
        let state = GuardState {
            guard_supported: None,
            ..guard_state()
        };
        with_lock(directory.path(), || write_state(directory.path(), &state))
            .expect("guard state should be written");

        record_guard_support_and_launch(directory.path(), directory.path(), &state, false)
            .expect("unsupported guard state should be recorded");

        let mut expected = state;
        expected.guard_supported = Some(false);
        assert_eq!(
            read_state(directory.path()).expect("guard state should be readable"),
            Some(expected),
        );
    }
}
