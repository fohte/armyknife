use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, OpenOptions, TryLockError};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::{bg_storage, store};
use crate::infra::process;
use crate::shared::cache;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Covers the interval between task registration and the worker recording its PID.
const UNREGISTERED_WORKER_GRACE: Duration = Duration::from_secs(5 * 60);
const REDACTED_CREDENTIAL: &str = "[REDACTED]";

#[derive(Deserialize, Serialize)]
struct TaskRecord {
    parent_pid: Option<u32>,
    worker_pid: Option<u32>,
    command_pid: Option<u32>,
    #[serde(default)]
    stdout_path: Option<PathBuf>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    command: Option<Vec<String>>,
    #[serde(default)]
    started_at: Option<DateTime<Utc>>,
}

pub(crate) fn tasks_dir() -> Result<PathBuf> {
    let base_dir = cache::base_dir().context("Unable to determine cache directory")?;
    Ok(tasks_dir_in(&base_dir))
}

fn tasks_dir_in(base_dir: &Path) -> PathBuf {
    base_dir.join("agent-bg").join("tasks")
}

fn session_tasks_dir(tasks_root: &Path, session_id: &str) -> PathBuf {
    bg_storage::session_dir(tasks_root, session_id)
}

fn marker_path(tasks_root: &Path, session_id: &str, task_id: &str) -> Result<PathBuf> {
    let task_id = bg_storage::task_id(task_id)?;
    Ok(session_tasks_dir(tasks_root, session_id).join(format!("{task_id}.pending")))
}

pub(crate) fn register(
    session_id: &str,
    task_id: &str,
    description: &str,
    command: &[String],
    stdout_path: &Path,
) -> Result<()> {
    let tasks_root = tasks_dir()?;
    let sessions_dir = store::sessions_dir()?;
    register_if_active_in(
        &tasks_root,
        session_id,
        task_id,
        description,
        command,
        stdout_path,
        || {
            Ok(store::load_session_from(&sessions_dir, session_id)?
                .is_some_and(|session| session.status == super::types::SessionStatus::Ended))
        },
    )?;
    if let Err(error) = store::touch_session(session_id) {
        let _ = clear_in(&tasks_root, session_id, task_id);
        return Err(error).context("failed to refresh session after registering background task");
    }
    Ok(())
}

fn register_if_active_in(
    tasks_root: &Path,
    session_id: &str,
    task_id: &str,
    description: &str,
    command: &[String],
    stdout_path: &Path,
    is_ended: impl FnOnce() -> Result<bool>,
) -> Result<()> {
    with_registry_lock(tasks_root, || {
        // The caller's initial status check can become stale while registration waits here.
        if is_ended()? {
            anyhow::bail!("session {session_id} has ended");
        }
        register_locked(
            tasks_root,
            session_id,
            task_id,
            description,
            command,
            stdout_path,
        )
    })
}

fn register_locked(
    tasks_root: &Path,
    session_id: &str,
    task_id: &str,
    description: &str,
    command: &[String],
    stdout_path: &Path,
) -> Result<()> {
    let marker = marker_path(tasks_root, session_id, task_id)?;
    let dir = marker
        .parent()
        .context("background task marker has no parent directory")?;
    bg_storage::create_dir_secure(dir).with_context(|| {
        format!(
            "failed to create background task directory: {}",
            dir.display()
        )
    })?;

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&marker)
        .with_context(|| format!("failed to register background task: {}", marker.display()))?;
    serde_json::to_writer(
        &mut file,
        &TaskRecord {
            parent_pid: Some(std::process::id()),
            worker_pid: None,
            command_pid: None,
            stdout_path: Some(stdout_path.to_path_buf()),
            description: Some(description.to_owned()),
            command: Some(command.to_vec()),
            started_at: Some(Utc::now()),
        },
    )?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

pub(crate) fn set_worker_pid(session_id: &str, task_id: &str, pid: u32) -> Result<()> {
    update_record(&tasks_dir()?, session_id, task_id, |record| {
        record.parent_pid = None;
        record.worker_pid = Some(pid);
    })
}

pub(crate) fn set_command_pid(session_id: &str, task_id: &str, pid: u32) -> Result<()> {
    update_record(&tasks_dir()?, session_id, task_id, |record| {
        record.parent_pid = None;
        record.command_pid = Some(pid);
    })
}

fn update_record(
    tasks_root: &Path,
    session_id: &str,
    task_id: &str,
    update: impl FnOnce(&mut TaskRecord),
) -> Result<()> {
    let marker = marker_path(tasks_root, session_id, task_id)?;
    with_registry_lock(tasks_root, || {
        let content = match fs::read_to_string(&marker) {
            Ok(content) => content,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("failed to read task marker: {}", marker.display()));
            }
        };
        let mut record: TaskRecord = serde_json::from_str(&content)
            .with_context(|| format!("failed to parse task marker: {}", marker.display()))?;
        update(&mut record);
        write_record(&marker, &record)
    })
}

fn write_record(marker: &Path, record: &TaskRecord) -> Result<()> {
    bg_storage::write_atomic(marker, |file| {
        serde_json::to_writer(&mut *file, record)?;
        file.write_all(b"\n")?;
        Ok(())
    })
}

pub(crate) fn has_pending_in(tasks_root: &Path, session_id: &str) -> Result<bool> {
    let scan = scan_pending_in(tasks_root, session_id)?;
    if scan.stale_cleared {
        store::touch_session(session_id)?;
    }
    Ok(scan.pending)
}

pub(crate) fn pending_marker_sessions_in(
    tasks_root: &Path,
    session_ids: &[&str],
) -> Result<HashSet<String>> {
    let session_dirs = session_ids
        .iter()
        .map(|session_id| {
            (
                OsString::from(crate::shared::hex::encode(session_id.as_bytes())),
                *session_id,
            )
        })
        .collect::<HashMap<_, _>>();
    let entries = match fs::read_dir(tasks_root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(HashSet::new()),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read {}", tasks_root.display()));
        }
    };

    let mut candidates = Vec::new();
    for entry in entries {
        let entry = entry
            .with_context(|| format!("failed to read an entry in {}", tasks_root.display()))?;
        if let Some(session_id) = session_dirs.get(&entry.file_name()) {
            match fs::metadata(entry.path()) {
                Ok(metadata) if metadata.is_dir() => candidates.push(*session_id),
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("failed to inspect {}", entry.path().display()));
                }
            }
        }
    }

    let mut pending_sessions = HashSet::new();
    for session_id in candidates {
        let dir = session_tasks_dir(tasks_root, session_id);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("failed to read {}", dir.display()));
            }
        };
        for entry in entries {
            let entry =
                entry.with_context(|| format!("failed to read an entry in {}", dir.display()))?;
            if entry.file_type()?.is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension == "pending")
            {
                pending_sessions.insert(session_id.to_owned());
                break;
            }
        }
    }

    Ok(pending_sessions)
}

pub(crate) struct PendingScan {
    pub pending: bool,
    pub stale_cleared: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingTask {
    pub id: String,
    pub description: String,
    pub command: Option<Vec<String>>,
    pub started_at: DateTime<Utc>,
    pub elapsed_seconds: u64,
    pub stdout_path: PathBuf,
}

pub(crate) fn redact_command_arguments(arguments: &[String]) -> Vec<String> {
    let mut redact_next = false;
    arguments
        .iter()
        .map(|argument| {
            if redact_next && !argument.starts_with('-') {
                redact_next = false;
                return REDACTED_CREDENTIAL.to_owned();
            }
            redact_next = false;

            if let Some((key, _)) = argument.split_once('=')
                && is_sensitive_key(key)
            {
                return format!("{key}={REDACTED_CREDENTIAL}");
            }
            if is_sensitive_header(argument) {
                return REDACTED_CREDENTIAL.to_owned();
            }
            if argument.starts_with('-') && is_sensitive_key(argument) {
                redact_next = true;
                return argument.clone();
            }
            argument.clone()
        })
        .collect()
}

fn is_sensitive_key(key: &str) -> bool {
    let key = key.trim_start_matches('-');
    let characters = key.chars().collect::<Vec<_>>();
    let mut words = Vec::new();
    let mut current_word = String::new();

    for (index, character) in characters.iter().copied().enumerate() {
        if !character.is_ascii_alphanumeric() {
            if !current_word.is_empty() {
                words.push(std::mem::take(&mut current_word));
            }
            continue;
        }

        let previous = index
            .checked_sub(1)
            .and_then(|previous_index| characters.get(previous_index))
            .copied();
        let next = characters.get(index + 1).copied();
        let camel_case_boundary = character.is_ascii_uppercase()
            && previous.is_some_and(|previous| {
                previous.is_ascii_lowercase()
                    || previous.is_ascii_digit()
                    || (previous.is_ascii_uppercase()
                        && next.is_some_and(|next| next.is_ascii_lowercase()))
            });
        if camel_case_boundary && !current_word.is_empty() {
            words.push(std::mem::take(&mut current_word));
        }
        current_word.push(character.to_ascii_lowercase());
    }
    if !current_word.is_empty() {
        words.push(current_word);
    }

    let compact_key = characters
        .iter()
        .filter(|character| character.is_ascii_alphanumeric())
        .map(|character| character.to_ascii_lowercase())
        .collect::<String>();
    let uppercase_identifier = characters
        .iter()
        .any(|character| character.is_ascii_uppercase())
        && !characters
            .iter()
            .any(|character| character.is_ascii_lowercase());

    if words.iter().any(|word| {
        matches!(
            word.as_str(),
            "token"
                | "password"
                | "passwd"
                | "secret"
                | "credential"
                | "credentials"
                | "authorization"
                | "auth"
        )
    }) {
        return true;
    }

    let known_key = (words.len() == 1
        && matches!(
            words[0].as_str(),
            "key"
                | "apikey"
                | "accesstoken"
                | "accesskey"
                | "privatekey"
                | "clientkey"
                | "signingkey"
        ))
        || words.windows(2).any(|pair| {
            matches!(
                (pair[0].as_str(), pair[1].as_str()),
                ("api", "key")
                    | ("access", "key")
                    | ("private", "key")
                    | ("client", "key")
                    | ("signing", "key")
            )
        });

    known_key
        || (uppercase_identifier
            && [
                "token",
                "password",
                "passwd",
                "secret",
                "credential",
                "credentials",
                "authorization",
                "auth",
                "apikey",
                "accesstoken",
                "accesskey",
                "privatekey",
                "clientkey",
                "signingkey",
            ]
            .iter()
            .any(|sensitive_suffix| compact_key.ends_with(sensitive_suffix)))
}

fn is_sensitive_header(argument: &str) -> bool {
    argument
        .split_once(':')
        .is_some_and(|(name, _)| is_sensitive_key(name.trim()))
}

pub(crate) fn pending_tasks(session_id: &str) -> Result<Vec<PendingTask>> {
    let tasks_root = tasks_dir()?;
    let (tasks, stale_cleared) = pending_tasks_in(&tasks_root, session_id)?;
    if stale_cleared {
        store::touch_session(session_id)?;
    }
    Ok(tasks)
}

pub(crate) fn try_pending_task(session_id: &str, task_id: &str) -> Result<Option<PendingTask>> {
    let tasks_root = tasks_dir()?;
    let Some((task, stale_cleared)) = try_pending_task_in(&tasks_root, session_id, task_id)? else {
        return Ok(None);
    };
    if stale_cleared {
        store::touch_session(session_id)?;
    }
    Ok(task)
}

fn pending_tasks_in(tasks_root: &Path, session_id: &str) -> Result<(Vec<PendingTask>, bool)> {
    if !tasks_root.exists() {
        return Ok((Vec::new(), false));
    }
    with_registry_lock(tasks_root, || {
        pending_tasks_locked_in(tasks_root, session_id)
    })
}

fn try_pending_task_in(
    tasks_root: &Path,
    session_id: &str,
    task_id: &str,
) -> Result<Option<(Option<PendingTask>, bool)>> {
    if !tasks_root.exists() {
        return Ok(Some((None, false)));
    }
    let marker = marker_path(tasks_root, session_id, task_id)?;
    with_registry_lock_if_available(tasks_root, || pending_task_locked_in(&marker, task_id))
}

fn pending_tasks_locked_in(
    tasks_root: &Path,
    session_id: &str,
) -> Result<(Vec<PendingTask>, bool)> {
    let dir = session_tasks_dir(tasks_root, session_id);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((Vec::new(), false));
        }
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read {}", dir.display()));
        }
    };

    let mut tasks = Vec::new();
    let mut stale_cleared = false;
    for entry in entries {
        let entry =
            entry.with_context(|| format!("failed to read an entry in {}", dir.display()))?;
        let path = entry.path();
        if !entry.file_type()?.is_file()
            || !path
                .extension()
                .is_some_and(|extension| extension == "pending")
        {
            continue;
        }

        let Some(task_id) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        bg_storage::task_id(task_id)?;
        let (task, cleared_stale) = pending_task_locked_in(&path, task_id)?;
        if let Some(task) = task {
            tasks.push(task);
        }
        stale_cleared |= cleared_stale;
    }
    tasks.sort_by(|left, right| left.id.cmp(&right.id));
    Ok((tasks, stale_cleared))
}

fn pending_task_locked_in(marker: &Path, task_id: &str) -> Result<(Option<PendingTask>, bool)> {
    let record = match marker_is_pending(marker)? {
        MarkerState::Pending(record) => record,
        MarkerState::ClearedStale => return Ok((None, true)),
        MarkerState::NotPending => return Ok((None, false)),
    };
    let modified = fs::metadata(marker)
        .ok()
        .and_then(|metadata| metadata.modified().ok());
    let elapsed_seconds = modified
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .unwrap_or_default()
        .as_secs();
    let started_at = record
        .as_ref()
        .and_then(|record| record.started_at)
        .or_else(|| modified.map(DateTime::<Utc>::from))
        .unwrap_or_else(Utc::now);
    let description = record
        .as_ref()
        .and_then(|record| record.description.clone())
        .unwrap_or_else(|| "Background command".to_owned());
    let command = record.as_ref().and_then(|record| record.command.clone());
    let stdout_path = record
        .and_then(|record| record.stdout_path)
        .unwrap_or_else(|| super::bg::stdout_path(task_id));
    Ok((
        Some(PendingTask {
            id: task_id.to_owned(),
            description,
            command,
            started_at,
            elapsed_seconds,
            stdout_path,
        }),
        false,
    ))
}

pub(crate) fn scan_pending_in(tasks_root: &Path, session_id: &str) -> Result<PendingScan> {
    let (tasks, stale_cleared) = pending_tasks_in(tasks_root, session_id)?;
    Ok(PendingScan {
        pending: !tasks.is_empty(),
        stale_cleared,
    })
}

/// Keeps the pending-task check and its lifecycle action atomic with task registration.
pub(crate) fn with_pending_scan_in<T>(
    tasks_root: &Path,
    session_id: &str,
    operation: impl FnOnce(PendingScan) -> Result<T>,
) -> Result<T> {
    with_registry_lock(tasks_root, || {
        let (tasks, stale_cleared) = pending_tasks_locked_in(tasks_root, session_id)?;
        operation(PendingScan {
            pending: !tasks.is_empty(),
            stale_cleared,
        })
    })
}

enum MarkerState {
    Pending(Option<TaskRecord>),
    NotPending,
    ClearedStale,
}

fn marker_is_pending(marker: &Path) -> Result<MarkerState> {
    let metadata = match fs::metadata(marker) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(MarkerState::NotPending);
        }
        Err(error) => {
            return Err(error).with_context(|| format!("failed to stat {}", marker.display()));
        }
    };
    let age = metadata
        .modified()
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .unwrap_or_default();
    let content = match fs::read_to_string(marker) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(MarkerState::NotPending);
        }
        Err(_error) if age < UNREGISTERED_WORKER_GRACE => return Ok(MarkerState::Pending(None)),
        Err(error) => {
            tracing::warn!(
                event = "agent.bg_run.task_marker_read_failed",
                marker = %marker.display(),
                error = %error,
            );
            fs::remove_file(marker)?;
            return Ok(MarkerState::ClearedStale);
        }
    };
    let record = match serde_json::from_str::<TaskRecord>(&content) {
        Ok(record) => record,
        Err(_error) if age < UNREGISTERED_WORKER_GRACE => return Ok(MarkerState::Pending(None)),
        Err(error) => {
            tracing::warn!(
                event = "agent.bg_run.task_marker_invalid",
                marker = %marker.display(),
                error = %error,
            );
            fs::remove_file(marker)?;
            return Ok(MarkerState::ClearedStale);
        }
    };

    let pids = [record.parent_pid, record.worker_pid, record.command_pid];
    if pids.into_iter().flatten().any(process::is_process_alive) {
        return Ok(MarkerState::Pending(Some(record)));
    }
    if age < UNREGISTERED_WORKER_GRACE {
        return Ok(MarkerState::Pending(Some(record)));
    }

    tracing::info!(
        event = "agent.bg_run.stale_task_cleared",
        marker = %marker.display(),
    );
    fs::remove_file(marker)?;
    Ok(MarkerState::ClearedStale)
}

pub(crate) fn clear(session_id: &str, task_id: &str) -> Result<()> {
    clear_in(&tasks_dir()?, session_id, task_id)?;
    store::touch_session(session_id)
}

pub(crate) fn clear_best_effort(session_id: &str, task_id: &str) {
    if let Err(error) = clear(session_id, task_id) {
        tracing::warn!(
            event = "agent.bg_run.task_clear_failed",
            session = %session_id,
            task = %task_id,
            error = %error,
        );
    }
}

fn clear_in(tasks_root: &Path, session_id: &str, task_id: &str) -> Result<()> {
    let marker = marker_path(tasks_root, session_id, task_id)?;
    with_registry_lock(tasks_root, || match fs::remove_file(&marker) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error)
            .with_context(|| format!("failed to clear background task: {}", marker.display())),
    })
}

fn with_registry_lock<T>(tasks_root: &Path, operation: impl FnOnce() -> Result<T>) -> Result<T> {
    let lock_file = open_registry_lock_file(tasks_root)?;
    let lock_path = tasks_root.join(".lock");
    lock_file
        .lock()
        .with_context(|| format!("failed to lock task registry: {}", lock_path.display()))?;
    operation()
}

fn with_registry_lock_if_available<T>(
    tasks_root: &Path,
    operation: impl FnOnce() -> Result<T>,
) -> Result<Option<T>> {
    let lock_file = open_registry_lock_file(tasks_root)?;
    let lock_path = tasks_root.join(".lock");
    match lock_file.try_lock() {
        Ok(()) => operation().map(Some),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error)
            .with_context(|| format!("failed to try-lock task registry: {}", lock_path.display())),
    }
}

fn open_registry_lock_file(tasks_root: &Path) -> Result<std::fs::File> {
    bg_storage::create_dir_secure(tasks_root).with_context(|| {
        format!(
            "failed to create background task registry: {}",
            tasks_root.display()
        )
    })?;
    let lock_path = tasks_root.join(".lock");
    let lock_file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&lock_path)
        .with_context(|| format!("failed to open task registry lock: {}", lock_path.display()))?;
    Ok(lock_file)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs::{self, OpenOptions};

    use std::path::PathBuf;

    use chrono::{DateTime, Utc};
    use rstest::rstest;
    use serde_json::json;
    use tempfile::TempDir;

    use super::{
        PendingTask, REDACTED_CREDENTIAL, marker_path, pending_marker_sessions_in,
        pending_tasks_in, register_if_active_in, try_pending_task_in,
    };
    use crate::shared::hex;

    #[test]
    fn pending_task_lookup_skips_a_busy_registry_lock() {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let lock_file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(tasks_root.path().join(".lock"))
            .expect("registry lock file should be opened");
        lock_file
            .lock()
            .expect("registry lock should be acquired for the test");

        let result = try_pending_task_in(
            tasks_root.path(),
            "fixture-session",
            "00000000-0000-4000-8000-000000000001",
        );

        assert_eq!(result.map_err(|error| error.to_string()), Ok(None));
    }

    #[test]
    fn pending_task_lookup_reads_only_the_requested_marker() {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let session_id = "fixture-session";
        let task_id = "00000000-0000-4000-8000-000000000001";
        let started_at = DateTime::parse_from_rfc3339("2025-01-01T00:00:00Z")
            .expect("fixture timestamp should be valid")
            .with_timezone(&Utc);
        let stdout_path = PathBuf::from(format!(
            "/fixture/armyknife-agent-bg-{task_id}/{task_id}.stdout"
        ));
        let marker = marker_path(tasks_root.path(), session_id, task_id)
            .expect("task marker path should be valid");
        fs::create_dir_all(marker.parent().expect("marker should have a parent"))
            .expect("session task directory should be created");
        fs::write(
            &marker,
            serde_json::to_vec(&json!({
                "parent_pid": null,
                "worker_pid": null,
                "command_pid": null,
                "stdout_path": stdout_path.clone(),
                "description": "Fixture pending task",
                "command": ["synthetic-command"],
                "started_at": started_at.clone(),
            }))
            .expect("fixture record should serialize"),
        )
        .expect("task marker should be written");

        let result = try_pending_task_in(tasks_root.path(), session_id, task_id).map(|result| {
            result.map(|(task, stale_cleared)| {
                (
                    task.map(|mut task| {
                        task.elapsed_seconds = 0;
                        task
                    }),
                    stale_cleared,
                )
            })
        });

        assert_eq!(
            result.map_err(|error| error.to_string()),
            Ok(Some((
                Some(PendingTask {
                    id: task_id.to_owned(),
                    description: "Fixture pending task".to_owned(),
                    command: Some(vec!["synthetic-command".to_owned()]),
                    started_at,
                    elapsed_seconds: 0,
                    stdout_path,
                }),
                false,
            ))),
        );
    }

    #[test]
    fn registration_rechecks_session_status_before_writing_marker() {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let session_id = "fixture-session";
        let task_id = uuid::Uuid::new_v4().to_string();
        let stdout_path = PathBuf::from("/fixture/background.stdout");

        let result = register_if_active_in(
            tasks_root.path(),
            session_id,
            &task_id,
            "Run synthetic task",
            &["synthetic-command".to_owned()],
            &stdout_path,
            || Ok(true),
        );
        let marker = marker_path(tasks_root.path(), session_id, &task_id)
            .expect("task marker path should be valid");

        assert_eq!(
            (result.map_err(|error| error.to_string()), marker.exists()),
            (Err("session fixture-session has ended".to_owned()), false),
        );
    }

    #[test]
    fn pending_marker_scan_returns_only_sessions_with_pending_files() {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let pending_session = "fixture-pending-session";
        let empty_session = "fixture-empty-session";
        let missing_session = "fixture-missing-session";
        let symlink_session = "fixture-symlink-session";
        let dangling_symlink_session = "fixture-dangling-symlink-session";
        let pending_dir = tasks_root
            .path()
            .join(hex::encode(pending_session.as_bytes()));
        let empty_dir = tasks_root
            .path()
            .join(hex::encode(empty_session.as_bytes()));
        std::fs::create_dir_all(&pending_dir).expect("pending session directory should be created");
        std::fs::create_dir_all(&empty_dir).expect("empty session directory should be created");
        std::fs::write(pending_dir.join("fixture-task.pending"), "{}")
            .expect("marker should be written");
        std::fs::write(empty_dir.join("fixture-task.json"), "{}")
            .expect("non-marker file should be written");
        std::os::unix::fs::symlink(
            &pending_dir,
            tasks_root
                .path()
                .join(hex::encode(symlink_session.as_bytes())),
        )
        .expect("session directory symlink should be created");
        std::os::unix::fs::symlink(
            tasks_root.path().join("fixture-missing-target"),
            tasks_root
                .path()
                .join(hex::encode(dangling_symlink_session.as_bytes())),
        )
        .expect("dangling session directory symlink should be created");

        assert_eq!(
            pending_marker_sessions_in(
                tasks_root.path(),
                &[
                    pending_session,
                    empty_session,
                    missing_session,
                    symlink_session,
                    dangling_symlink_session,
                ],
            )
            .expect("pending markers should be scanned"),
            HashSet::from([pending_session.to_owned(), symlink_session.to_owned()]),
        );
    }

    #[test]
    fn pending_task_listing_returns_registered_task_details() {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let session_id = "fixture-session";
        let task_id = uuid::Uuid::new_v4().to_string();
        let stdout_path = PathBuf::from("/fixture/background.stdout");
        register_if_active_in(
            tasks_root.path(),
            session_id,
            &task_id,
            "Run synthetic task",
            &["synthetic-command".to_owned(), "--flag".to_owned()],
            &stdout_path,
            || Ok(false),
        )
        .expect("background task should be registered");

        let marker = marker_path(tasks_root.path(), session_id, &task_id)
            .expect("task marker path should be valid");
        let mut record: super::TaskRecord = serde_json::from_slice(
            &std::fs::read(&marker).expect("task marker should be readable"),
        )
        .expect("task marker should deserialize");
        let expected_started_at = DateTime::parse_from_rfc3339("2026-01-02T03:04:05Z")
            .expect("fixture timestamp should parse")
            .with_timezone(&Utc);
        record.started_at = Some(expected_started_at);
        super::write_record(&marker, &record).expect("task marker should update");

        let (mut tasks, stale_cleared) =
            pending_tasks_in(tasks_root.path(), session_id).expect("pending tasks should be read");
        for task in &mut tasks {
            task.elapsed_seconds = 0;
        }

        assert_eq!(
            (tasks, stale_cleared),
            (
                vec![PendingTask {
                    id: task_id.clone(),
                    description: "Run synthetic task".to_owned(),
                    command: Some(vec!["synthetic-command".to_owned(), "--flag".to_owned(),]),
                    started_at: expected_started_at,
                    elapsed_seconds: 0,
                    stdout_path,
                }],
                false,
            ),
        );
    }

    #[test]
    fn pending_task_listing_reads_legacy_task_markers() {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let session_id = "fixture-session";
        let task_id = uuid::Uuid::new_v4().to_string();
        let session_directory = tasks_root.path().join(hex::encode(session_id.as_bytes()));
        std::fs::create_dir_all(&session_directory)
            .expect("task registry session directory should be created");
        let marker_path = session_directory.join(format!("{task_id}.pending"));
        std::fs::write(
            &marker_path,
            serde_json::to_vec(&json!({
                "parent_pid": std::process::id(),
                "worker_pid": null,
                "command_pid": null,
            }))
            .expect("legacy task marker should serialize"),
        )
        .expect("legacy task marker should be written");
        let expected_started_at = chrono::DateTime::<chrono::Utc>::from(
            std::fs::metadata(&marker_path)
                .expect("legacy task marker metadata should be readable")
                .modified()
                .expect("legacy task marker modification time should be readable"),
        );

        let (mut tasks, stale_cleared) =
            pending_tasks_in(tasks_root.path(), session_id).expect("pending tasks should be read");
        for task in &mut tasks {
            task.elapsed_seconds = 0;
        }

        assert_eq!(
            (tasks, stale_cleared),
            (
                vec![PendingTask {
                    id: task_id.clone(),
                    description: "Background command".to_owned(),
                    command: None,
                    started_at: expected_started_at,
                    elapsed_seconds: 0,
                    stdout_path: super::super::bg::stdout_path(&task_id),
                }],
                false,
            ),
        );
    }

    #[rstest]
    #[case::separate_token_value(
        &["a", "--token", "fixture-secret", "review"],
        vec!["a", "--token", REDACTED_CREDENTIAL, "review"],
    )]
    #[case::separate_password_value(
        &["a", "--password", "fixture-secret"],
        vec!["a", "--password", REDACTED_CREDENTIAL],
    )]
    #[case::camel_case_secret_key(
        &["a", "--clientSecret=fixture-secret"],
        vec!["a", "--clientSecret=[REDACTED]"],
    )]
    #[case::inline_api_key_value(
        &["a", "--api-key=fixture-secret"],
        vec!["a", "--api-key=[REDACTED]"],
    )]
    #[case::environment_api_key_value(
        &["API_KEY=fixture-secret"],
        vec!["API_KEY=[REDACTED]"],
    )]
    #[case::compact_access_key_value(
        &["ACCESSKEY=fixture-secret"],
        vec!["ACCESSKEY=[REDACTED]"],
    )]
    #[case::environment_token_value(
        &["GITHUB_TOKEN=fixture-secret"],
        vec!["GITHUB_TOKEN=[REDACTED]"],
    )]
    #[case::concatenated_uppercase_token_value(
        &["GITHUBTOKEN=fixture-secret"],
        vec!["GITHUBTOKEN=[REDACTED]"],
    )]
    #[case::concatenated_uppercase_secret_value(
        &["CLIENTSECRET=fixture-secret"],
        vec!["CLIENTSECRET=[REDACTED]"],
    )]
    #[case::auth_subcommand_is_preserved(
        &["a", "gh", "auth", "status"],
        vec!["a", "gh", "auth", "status"],
    )]
    #[case::author_flag_is_preserved(
        &["a", "gh", "pr", "list", "--author", "fixture-author"],
        vec!["a", "gh", "pr", "list", "--author", "fixture-author"],
    )]
    #[case::token_substring_is_not_sensitive(
        &["TOKENIZED=fixture-value"],
        vec!["TOKENIZED=fixture-value"],
    )]
    #[case::authorization_header_value(
        &["a", "-H", "Authorization: Bearer fixture-secret"],
        vec!["a", "-H", REDACTED_CREDENTIAL],
    )]
    fn redacts_credential_arguments(#[case] arguments: &[&str], #[case] expected: Vec<&str>) {
        let arguments = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>();

        assert_eq!(
            super::redact_command_arguments(&arguments),
            expected.into_iter().map(str::to_owned).collect::<Vec<_>>(),
        );
    }
}
