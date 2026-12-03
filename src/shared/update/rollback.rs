use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use indoc::formatdoc;
use serde::{Deserialize, Serialize};

use crate::infra::process::spawn_detached;
use crate::infra::tq::TqClient;
use crate::shared::dirs;

const TRACKING_WINDOW_SECS: u64 = 24 * 60 * 60;
const FAILURE_LIMIT: u32 = 3;
const STATE_FILE: &str = "update-rollback.json";
const LOCK_FILE: &str = "update-rollback.lock";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RollbackState {
    bad_version: String,
    previous_version: String,
    activated_at: u64,
    consecutive_failures: u32,
    last_error: Option<String>,
    rollback_started: bool,
}

pub(super) fn track_update(previous_version: &str, new_version: &str) {
    if !dirs::is_release_build() {
        return;
    }
    let Some(root) = dirs::armyknife_state_dir() else {
        tracing::warn!("could not determine the state directory for update rollback tracking");
        return;
    };
    let activated_at = current_time_secs();
    let state = RollbackState {
        bad_version: new_version.to_owned(),
        previous_version: previous_version.to_owned(),
        activated_at,
        consecutive_failures: 0,
        last_error: None,
        rollback_started: false,
    };
    if let Err(error) = with_lock(&root, || write_state(&root, &state)) {
        tracing::warn!(%error, "failed to record the newly activated version for rollback");
    }
}

pub(super) fn record_process_exit(version: &str, error: Option<&str>) {
    if !dirs::is_release_build() {
        return;
    }
    let Some(root) = dirs::armyknife_state_dir() else {
        return;
    };
    if !state_path(&root).is_file() {
        return;
    }
    let should_start = match record_process_exit_at(&root, version, error, current_time_secs()) {
        Ok(should_start) => should_start,
        Err(error) => {
            tracing::warn!(%error, "failed to record a process result for update rollback");
            return;
        }
    };
    if should_start {
        if let Err(error) = spawn_worker() {
            clear_rollback_started(&root, version);
            tracing::error!(%error, version, "failed to start automatic rollback");
            eprintln!(
                "armyknife detected repeated failures in version {version}; automatic rollback could not start"
            );
        } else {
            eprintln!(
                "armyknife detected repeated failures in version {version}; automatic rollback is running in the background"
            );
        }
    }
}

fn record_process_exit_at(
    root: &Path,
    version: &str,
    error: Option<&str>,
    now: u64,
) -> Result<bool> {
    with_lock(root, || {
        let Some(mut state) = read_state(root)? else {
            return Ok(false);
        };
        if state.bad_version != version {
            return Ok(false);
        }
        if now.saturating_sub(state.activated_at) >= TRACKING_WINDOW_SECS {
            remove_state(root)?;
            return Ok(false);
        }
        if state.rollback_started {
            return Ok(false);
        }
        if let Some(error) = error {
            state.consecutive_failures = state.consecutive_failures.saturating_add(1);
            state.last_error = Some(truncate_error(error));
        } else {
            state.consecutive_failures = 0;
            state.last_error = None;
        }
        let should_start = state.consecutive_failures >= FAILURE_LIMIT;
        state.rollback_started = should_start;
        write_state(root, &state)?;
        Ok(should_start)
    })
}

fn spawn_worker() -> Result<()> {
    let executable =
        std::env::current_exe().context("failed to resolve the armyknife executable")?;
    spawn_detached(&executable, ["rollback-worker"], Some(Path::new("/")), &[])
        .context("failed to spawn the rollback worker")?;
    Ok(())
}

fn clear_rollback_started(root: &Path, version: &str) {
    let result = with_lock(root, || {
        let Some(mut state) = read_state(root)? else {
            return Ok(());
        };
        if state.bad_version == version {
            state.rollback_started = false;
            write_state(root, &state)?;
        }
        Ok(())
    });
    if let Err(error) = result {
        tracing::warn!(%error, "failed to reset automatic rollback state after worker startup failed");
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
    let (restored_version, manual_action, result_detail) = match rollback_result {
        Ok(None) => return,
        Ok(Some(Ok(()))) => (
            Some(state.previous_version.as_str()),
            false,
            "the previous version passed its self-check and was restored".to_owned(),
        ),
        Ok(Some(Err(error))) => (
            Some(state.previous_version.as_str()),
            true,
            format!(
                "the previous version was restored, but the bad version could not be rejected: {error}"
            ),
        ),
        Err(error) => (
            None,
            true,
            format!("automatic rollback was refused: {error:#}"),
        ),
    };

    if let Err(error) = with_lock(&root, || remove_state(&root)) {
        tracing::warn!(%error, "failed to clear completed automatic rollback state");
    }
    create_alert_task(
        &root,
        &state,
        restored_version,
        manual_action,
        &result_detail,
    );
}

fn create_alert_task(
    root: &Path,
    state: &RollbackState,
    restored_version: Option<&str>,
    manual_action: bool,
    result_detail: &str,
) {
    let restored = restored_version.unwrap_or("none; manual action is required");
    let title = format!(
        "armyknife auto-rollback: {} failed repeatedly",
        state.bad_version
    );
    let description = formatdoc! {"
        Automatic rollback result: {result_detail}

        Bad version: {}
        Restored version: {restored}
        Last error: {}
        ",
        state.bad_version,
        state.last_error.as_deref().unwrap_or("unknown"),
    };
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
            tracing::warn!(bad_version = %state.bad_version, restored, manual_action, "automatic rollback finished and tq alert was created");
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
    fs::create_dir_all(root).context("failed to create rollback state directory")?;
    let lock_path = root.join(LOCK_FILE);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_path)
        .context("failed to open rollback state lock")?;
    lock_exclusive(&file).context("failed to lock rollback state")?;
    operation()
}

#[cfg(unix)]
fn lock_exclusive(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    loop {
        // SAFETY: the lock file remains open for the operation's lifetime.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(not(unix))]
fn lock_exclusive(_file: &File) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "automatic rollback locking is supported only on Unix",
    ))
}

fn truncate_error(error: &str) -> String {
    error.chars().take(2_000).collect()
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
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::{RollbackState, read_state, record_process_exit_at, with_lock};

    #[fixture]
    fn directory() -> TempDir {
        TempDir::new().unwrap()
    }

    fn initial_state() -> RollbackState {
        RollbackState {
            bad_version: "2.0.0".to_owned(),
            previous_version: "1.9.0".to_owned(),
            activated_at: 100,
            consecutive_failures: 0,
            last_error: None,
            rollback_started: false,
        }
    }

    #[rstest]
    #[case::first_failure(None, Some("first error"), 1, false)]
    #[case::success_resets(Some(2), None, 0, false)]
    #[case::third_failure(Some(2), Some("third error"), 3, true)]
    fn records_consecutive_failures(
        directory: TempDir,
        #[case] prior_failures: Option<u32>,
        #[case] error: Option<&str>,
        #[case] expected_failures: u32,
        #[case] expected_start: bool,
    ) {
        let root = directory.path();
        let mut state = initial_state();
        state.consecutive_failures = prior_failures.unwrap_or_default();
        with_lock(root, || super::write_state(root, &state)).unwrap();

        let should_start = record_process_exit_at(root, "2.0.0", error, 101).unwrap();

        let mut expected = state;
        expected.consecutive_failures = expected_failures;
        expected.last_error = error.map(str::to_owned);
        expected.rollback_started = expected_start;
        assert_eq!(
            (read_state(root).unwrap(), should_start),
            (Some(expected), expected_start),
        );
    }

    #[rstest]
    fn ignores_processes_from_other_versions(directory: TempDir) {
        let root = directory.path();
        let state = initial_state();
        with_lock(root, || super::write_state(root, &state)).unwrap();

        assert_eq!(
            (
                record_process_exit_at(root, "1.9.0", Some("error"), 101).unwrap(),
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
                record_process_exit_at(root, "2.0.0", Some("error"), now).unwrap(),
                read_state(root).unwrap().is_some(),
            ),
            (false, expected_active),
        );
    }

    #[rstest]
    fn overwrites_tracking_when_a_new_version_is_activated(directory: TempDir) {
        let root = directory.path();
        with_lock(root, || super::write_state(root, &initial_state())).unwrap();

        let replacement = RollbackState {
            bad_version: "3.0.0".to_owned(),
            previous_version: "2.0.0".to_owned(),
            activated_at: 200,
            consecutive_failures: 0,
            last_error: None,
            rollback_started: false,
        };
        with_lock(root, || super::write_state(root, &replacement)).unwrap();

        assert_eq!(read_state(root).unwrap(), Some(replacement));
    }

    #[rstest]
    fn does_not_schedule_a_second_rollback(directory: TempDir) {
        let root = directory.path();
        let mut state = initial_state();
        state.consecutive_failures = 3;
        state.rollback_started = true;
        with_lock(root, || super::write_state(root, &state)).unwrap();

        assert_eq!(
            (
                record_process_exit_at(root, "2.0.0", Some("another error"), 101).unwrap(),
                read_state(root).unwrap(),
            ),
            (false, Some(state)),
        );
    }
}
