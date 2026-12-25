use std::fs::{self, OpenOptions, TryLockError};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use super::super::{bg_storage, store};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::shared::cache;
use crate::shared::file_lock::LockedFile;

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(super) struct TaskRecord {
    pub(super) parent_pid: Option<u32>,
    pub(super) worker_pid: Option<u32>,
    pub(super) command_pid: Option<u32>,
    #[serde(default)]
    pub(super) stdout_path: Option<PathBuf>,
    #[serde(default)]
    pub(super) description: Option<String>,
    #[serde(default)]
    pub(super) command: Option<Vec<String>>,
    #[serde(default)]
    pub(super) started_at: Option<DateTime<Utc>>,
}

/// The processes a task marker names.
pub(crate) struct RecordedTask {
    pub(crate) id: String,
    pub(crate) command: Option<Vec<String>>,
    /// The worker, the command, then the process that is registering the task.
    pub(crate) pids: Vec<u32>,
    /// When the marker was last written, which is after every process in `pids` started.
    pub(crate) recorded_at: DateTime<Utc>,
}

struct TaskRegistration<'a> {
    description: &'a str,
    command: &'a [String],
    stdout_path: &'a Path,
    command_pid: Option<u32>,
}

pub(crate) fn tasks_dir() -> Result<PathBuf> {
    let base_dir = cache::base_dir().context("Unable to determine cache directory")?;
    Ok(tasks_dir_in(&base_dir))
}

fn tasks_dir_in(base_dir: &Path) -> PathBuf {
    base_dir.join("agent-bg").join("tasks")
}

pub(super) fn session_tasks_dir(tasks_root: &Path, session_id: &str) -> PathBuf {
    bg_storage::session_dir(tasks_root, session_id)
}

pub(super) fn marker_path(tasks_root: &Path, session_id: &str, task_id: &str) -> Result<PathBuf> {
    let task_id = bg_storage::task_id(task_id)?;
    Ok(session_tasks_dir(tasks_root, session_id).join(format!("{task_id}.pending")))
}

/// The session's tasks as recorded, including ones whose processes are gone.
pub(crate) fn recorded_tasks_in(tasks_root: &Path, session_id: &str) -> Result<Vec<RecordedTask>> {
    let dir = session_tasks_dir(tasks_root, session_id);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    with_registry_lock(tasks_root, || {
        let entries =
            fs::read_dir(&dir).with_context(|| format!("failed to read {}", dir.display()))?;
        let mut tasks = Vec::new();
        for entry in entries {
            let path = entry
                .with_context(|| format!("failed to read an entry in {}", dir.display()))?
                .path();
            let (Some(task_id), Some("pending")) = (
                path.file_stem().and_then(|stem| stem.to_str()),
                path.extension().and_then(|extension| extension.to_str()),
            ) else {
                continue;
            };
            let content = fs::read_to_string(&path)
                .with_context(|| format!("failed to read task marker: {}", path.display()))?;
            let record = match serde_json::from_str::<TaskRecord>(&content) {
                Ok(record) => record,
                // It names no process to stop.
                Err(error) => {
                    tracing::warn!(
                        event = "agent.bg_tasks.task_marker_parse_failed",
                        marker = %path.display(),
                        error = %error,
                    );
                    continue;
                }
            };
            let recorded_at = fs::metadata(&path)
                .and_then(|metadata| metadata.modified())
                .with_context(|| format!("failed to stat task marker: {}", path.display()))?;
            tasks.push(RecordedTask {
                id: task_id.to_owned(),
                command: record.command,
                pids: [record.worker_pid, record.command_pid, record.parent_pid]
                    .into_iter()
                    .flatten()
                    .collect(),
                recorded_at: recorded_at.into(),
            });
        }
        tasks.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(tasks)
    })
}

pub(crate) fn register(
    session_id: &str,
    task_id: &str,
    description: &str,
    command: &[String],
    stdout_path: &Path,
) -> Result<()> {
    register_with_command_pid(session_id, task_id, description, command, stdout_path, None)
}

pub(crate) fn register_with_command_pid(
    session_id: &str,
    task_id: &str,
    description: &str,
    command: &[String],
    stdout_path: &Path,
    command_pid: Option<u32>,
) -> Result<()> {
    let tasks_root = tasks_dir()?;
    let sessions_dir = store::sessions_dir()?;
    let registration = TaskRegistration {
        description,
        command,
        stdout_path,
        command_pid,
    };
    register_if_active_in(&tasks_root, session_id, task_id, &registration, || {
        Ok(store::load_session_from(&sessions_dir, session_id)?
            .is_some_and(|session| session.status == super::super::types::SessionStatus::Ended))
    })?;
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
    registration: &TaskRegistration<'_>,
    is_ended: impl FnOnce() -> Result<bool>,
) -> Result<()> {
    with_registry_lock(tasks_root, || {
        // The caller's initial status check can become stale while registration waits here.
        if is_ended()? {
            anyhow::bail!("session {session_id} has ended");
        }
        register_locked(tasks_root, session_id, task_id, registration)
    })
}

fn register_locked(
    tasks_root: &Path,
    session_id: &str,
    task_id: &str,
    registration: &TaskRegistration<'_>,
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
            command_pid: registration.command_pid,
            stdout_path: Some(registration.stdout_path.to_path_buf()),
            description: Some(registration.description.to_owned()),
            command: Some(registration.command.to_vec()),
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

pub(crate) fn clear_in(tasks_root: &Path, session_id: &str, task_id: &str) -> Result<()> {
    let marker = marker_path(tasks_root, session_id, task_id)?;
    with_registry_lock(tasks_root, || {
        match fs::remove_file(&marker) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| {
                    format!("failed to clear background task: {}", marker.display())
                });
            }
        }
        if let Some(parent) = marker.parent() {
            remove_empty_session_dir(parent);
        }
        Ok(())
    })
}

pub(crate) fn cleanup_empty_session_dirs(tasks_root: &Path, dry_run: bool) -> Result<usize> {
    with_registry_lock(tasks_root, || {
        let entries = fs::read_dir(tasks_root).with_context(|| {
            format!(
                "failed to scan background task registry: {}",
                tasks_root.display()
            )
        })?;
        let mut count = 0;

        for entry in entries {
            let entry = entry.with_context(|| {
                format!(
                    "failed to read an entry in background task registry: {}",
                    tasks_root.display()
                )
            })?;
            let path = entry.path();
            if !is_session_directory(&path) {
                continue;
            }
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    tracing::warn!(
                        event = "agent.sweep.bg_task_dir_metadata_failed",
                        path = %path.display(),
                        error = %error,
                    );
                    continue;
                }
            };
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                continue;
            }
            match fs::read_dir(&path) {
                Ok(mut contents) => match contents.next() {
                    None => {}
                    Some(Ok(_)) => continue,
                    Some(Err(error)) => {
                        if error.kind() == std::io::ErrorKind::NotFound {
                            continue;
                        }
                        tracing::warn!(
                            event = "agent.sweep.bg_task_dir_entry_read_failed",
                            path = %path.display(),
                            error = %error,
                        );
                        continue;
                    }
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    tracing::warn!(
                        event = "agent.sweep.bg_task_dir_read_failed",
                        path = %path.display(),
                        error = %error,
                    );
                    continue;
                }
            }

            if dry_run {
                count += 1;
                continue;
            }
            if remove_empty_session_dir(&path) {
                count += 1;
            }
        }

        Ok(count)
    })
}

fn is_session_directory(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            !name.is_empty()
                && name.len().is_multiple_of(2)
                && name.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

pub(super) fn remove_empty_session_dir(path: &Path) -> bool {
    match fs::remove_dir(path) {
        Ok(()) => true,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::DirectoryNotEmpty
            ) =>
        {
            false
        }
        Err(error) => {
            tracing::warn!(
                event = "agent.bg_tasks.session_directory_remove_failed",
                path = %path.display(),
                error = %error,
            );
            false
        }
    }
}

pub(super) fn with_registry_lock<T>(
    tasks_root: &Path,
    operation: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let lock_file = open_registry_lock_file(tasks_root)?;
    let lock_path = tasks_root.join(".lock");
    lock_file
        .lock()
        .with_context(|| format!("failed to lock task registry: {}", lock_path.display()))?;
    let _lock = LockedFile::new(lock_file);
    operation()
}

pub(super) fn with_registry_lock_if_available<T>(
    tasks_root: &Path,
    operation: impl FnOnce() -> Result<T>,
) -> Result<Option<T>> {
    let lock_file = open_registry_lock_file(tasks_root)?;
    let lock_path = tasks_root.join(".lock");
    match lock_file.try_lock() {
        Ok(()) => {
            let _lock = LockedFile::new(lock_file);
            operation().map(Some)
        }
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
    use std::path::PathBuf;

    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::{TaskRecord, TaskRegistration, clear_in, marker_path, register_if_active_in};

    #[fixture]
    fn registered_marker() -> (TempDir, String, String, PathBuf, PathBuf) {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let session_id = "fixture-session".to_owned();
        let task_id = "00000000-0000-4000-8000-000000000001".to_owned();
        let marker = marker_path(tasks_root.path(), &session_id, &task_id)
            .expect("task marker path should be valid");
        let session_dir = marker
            .parent()
            .expect("marker should have a parent")
            .to_path_buf();
        std::fs::create_dir_all(&session_dir).expect("session task directory should be created");
        std::fs::write(&marker, "{}").expect("task marker should be written");
        (tasks_root, session_id, task_id, marker, session_dir)
    }

    #[test]
    fn registration_rechecks_session_status_before_writing_marker() {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let session_id = "fixture-session";
        let task_id = uuid::Uuid::new_v4().to_string();
        let stdout_path = PathBuf::from("/fixture/background.stdout");
        let command = vec!["synthetic-command".to_owned()];
        let registration = TaskRegistration {
            description: "Run synthetic task",
            command: &command,
            stdout_path: &stdout_path,
            command_pid: None,
        };

        let result = register_if_active_in(
            tasks_root.path(),
            session_id,
            &task_id,
            &registration,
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
    fn registration_records_the_command_pid_before_exposing_the_marker() {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let session_id = "fixture-session";
        let task_id = uuid::Uuid::new_v4().to_string();
        let stdout_path = PathBuf::from("/fixture/background.stdout");
        let command = vec!["synthetic-command".to_owned()];
        let registration = TaskRegistration {
            description: "Run synthetic task",
            command: &command,
            stdout_path: &stdout_path,
            command_pid: Some(42),
        };
        register_if_active_in(
            tasks_root.path(),
            session_id,
            &task_id,
            &registration,
            || Ok(false),
        )
        .expect("task should register");
        let marker = marker_path(tasks_root.path(), session_id, &task_id)
            .expect("task marker path should be valid");
        let mut actual: TaskRecord = serde_json::from_str(
            &std::fs::read_to_string(marker).expect("marker should be readable"),
        )
        .expect("marker should deserialize");
        actual.parent_pid = None;
        actual.started_at = None;

        assert_eq!(
            actual,
            TaskRecord {
                parent_pid: None,
                worker_pid: None,
                command_pid: Some(42),
                stdout_path: Some(stdout_path),
                description: Some("Run synthetic task".to_owned()),
                command: Some(vec!["synthetic-command".to_owned()]),
                started_at: None,
            },
        );
    }

    #[rstest]
    fn clear_removes_the_session_directory_after_its_last_marker(
        registered_marker: (TempDir, String, String, PathBuf, PathBuf),
    ) {
        let (tasks_root, session_id, task_id, _, session_dir) = registered_marker;

        clear_in(tasks_root.path(), &session_id, &task_id).expect("task should clear");

        assert_eq!((session_dir.exists(),), (false,));
    }

    #[rstest]
    fn clear_keeps_a_session_directory_with_other_files(
        registered_marker: (TempDir, String, String, PathBuf, PathBuf),
    ) {
        let (tasks_root, session_id, task_id, marker, session_dir) = registered_marker;
        let other_marker = marker_path(
            tasks_root.path(),
            &session_id,
            "00000000-0000-4000-8000-000000000002",
        )
        .expect("other task marker path should be valid");
        std::fs::write(&other_marker, "{}").expect("other task marker should be written");
        std::fs::write(session_dir.join("other-data"), "kept")
            .expect("other session data should be written");

        clear_in(tasks_root.path(), &session_id, &task_id).expect("task should clear");

        assert_eq!(
            (
                marker.exists(),
                other_marker.exists(),
                session_dir.join("other-data").exists(),
                session_dir.exists(),
            ),
            (false, true, true, true),
        );
    }
}
