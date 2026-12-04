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
            false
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
        || guard_is_running(&state)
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
                false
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
    let Some(pid) = state.guard_pid else {
        return false;
    };
    state
        .guard_process_start_time
        .as_deref()
        .is_some_and(|start| process_start_time_matches(pid, start))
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
    use std::collections::BTreeSet;

    use tempfile::TempDir;

    use super::{
        GuardState, guard_is_running, read_state, record_guard_support_and_launch, with_lock,
        write_state,
    };
    use crate::infra::process::process_start_time;

    #[test]
    fn matches_the_recorded_guard_process_identity() {
        let pid = std::process::id();
        let start_time = process_start_time(pid).expect("the current process has a start identity");
        let state = GuardState {
            bad_version: "9.8.7".to_owned(),
            previous_version: "9.8.6".to_owned(),
            activated_at_ms: 1_000,
            previous_error_fingerprints: BTreeSet::new(),
            observed_failures: Vec::new(),
            last_error: None,
            guard_pid: Some(pid),
            guard_process_start_time: Some(start_time),
            guard_supported: Some(true),
        };
        let current = guard_is_running(&state);
        let mut unverified = state.clone();
        unverified.guard_process_start_time = None;
        let mut mismatched = state;
        mismatched.guard_process_start_time = Some("different-process".to_owned());

        assert_eq!(
            (
                current,
                guard_is_running(&mismatched),
                guard_is_running(&unverified),
            ),
            (true, false, false),
        );
    }

    #[test]
    fn records_when_the_previous_version_does_not_support_the_guard() {
        let directory = TempDir::new().expect("temporary directory should be created");
        let state = GuardState {
            bad_version: "9.8.7".to_owned(),
            previous_version: "9.8.6".to_owned(),
            activated_at_ms: 1_000,
            previous_error_fingerprints: BTreeSet::new(),
            observed_failures: Vec::new(),
            last_error: None,
            guard_pid: None,
            guard_process_start_time: None,
            guard_supported: None,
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
