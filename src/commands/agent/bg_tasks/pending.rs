use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::super::{bg_storage, store};
use super::registry::{
    TaskRecord, marker_path, remove_empty_session_dir, session_tasks_dir, tasks_dir,
    with_registry_lock, with_registry_lock_if_available,
};
use crate::infra::process;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};

/// Covers the interval between task registration and the worker recording its PID.
const UNREGISTERED_WORKER_GRACE: Duration = Duration::from_secs(5 * 60);

pub(crate) fn has_pending_in(tasks_root: &Path, session_id: &str) -> Result<bool> {
    has_pending_in_with_cleanup(tasks_root, session_id, true)
}

pub(crate) fn has_pending_in_with_cleanup(
    tasks_root: &Path,
    session_id: &str,
    remove_empty_directory: bool,
) -> Result<bool> {
    let count = pending_count_in_with_cleanup(tasks_root, session_id, remove_empty_directory)?;
    Ok(count > 0)
}

pub(crate) fn pending_count_in_with_cleanup(
    tasks_root: &Path,
    session_id: &str,
    remove_empty_directory: bool,
) -> Result<usize> {
    let (tasks, stale_cleared) =
        pending_tasks_in_with_cleanup(tasks_root, session_id, remove_empty_directory)?;
    if stale_cleared {
        store::touch_session(session_id)?;
    }
    Ok(tasks.len())
}

pub(crate) fn pending_marker_sessions_in(
    tasks_root: &Path,
    session_ids: &[&str],
) -> Result<HashSet<String>> {
    let requested_session_ids = session_ids.iter().copied().collect::<HashSet<_>>();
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
        let Some(session_id) = decode_session_dir_name(&entry.file_name())
            .filter(|session_id| requested_session_ids.contains(session_id.as_str()))
        else {
            continue;
        };
        match fs::metadata(entry.path()) {
            Ok(metadata) if metadata.is_dir() => candidates.push(session_id),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("failed to inspect {}", entry.path().display()));
            }
        }
    }

    let mut pending_sessions = HashSet::new();
    for session_id in candidates {
        let dir = session_tasks_dir(tasks_root, &session_id);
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
                pending_sessions.insert(session_id.clone());
                break;
            }
        }
    }

    Ok(pending_sessions)
}

fn decode_session_dir_name(file_name: &OsStr) -> Option<String> {
    let encoded = file_name.to_str()?;
    let bytes = encoded.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    let decoded = bytes
        .chunks_exact(2)
        .map(|pair| {
            let pair = std::str::from_utf8(pair).ok()?;
            u8::from_str_radix(pair, 16).ok()
        })
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(decoded).ok()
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

impl PendingTask {
    /// A crit review started by `a agent bg run` is detached from the agent. `a agent bg auto`
    /// records `/bin/sh` as the program, so it never matches.
    fn survives_restart(&self) -> bool {
        self.command
            .as_deref()
            .and_then(<[String]>::first)
            .and_then(|program| Path::new(program).file_name())
            .is_some_and(|name| name == "crit" || name == "crit-approval")
    }
}

/// Whether the session has a task that an agent restart must wait for.
pub(crate) fn has_restart_blocking_in(tasks_root: &Path, session_id: &str) -> Result<bool> {
    let (tasks, stale_cleared) = pending_tasks_in(tasks_root, session_id)?;
    if stale_cleared {
        store::touch_session(session_id)?;
    }
    Ok(tasks.iter().any(|task| !task.survives_restart()))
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

pub(crate) fn command_is_alive(session_id: &str, task_id: &str) -> Result<bool> {
    let tasks_root = tasks_dir()?;
    let marker = marker_path(&tasks_root, session_id, task_id)?;
    let content = match fs::read_to_string(&marker) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read {}", marker.display()));
        }
    };
    let record: TaskRecord = serde_json::from_str(&content)
        .with_context(|| format!("failed to parse {}", marker.display()))?;
    // The worker records the pid just after spawn, so a missing pid is inconclusive.
    Ok(command_pid_is_alive(
        record.command_pid,
        process::is_process_alive,
    ))
}

fn command_pid_is_alive(
    command_pid: Option<u32>,
    is_process_alive: impl FnOnce(u32) -> bool,
) -> bool {
    command_pid.is_none_or(is_process_alive)
}

fn pending_tasks_in(tasks_root: &Path, session_id: &str) -> Result<(Vec<PendingTask>, bool)> {
    pending_tasks_in_with_cleanup(tasks_root, session_id, true)
}

fn pending_tasks_in_with_cleanup(
    tasks_root: &Path,
    session_id: &str,
    remove_empty_directory: bool,
) -> Result<(Vec<PendingTask>, bool)> {
    if !tasks_root.exists() {
        return Ok((Vec::new(), false));
    }
    with_registry_lock(tasks_root, || {
        pending_tasks_locked_in(tasks_root, session_id, remove_empty_directory)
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
    with_registry_lock_if_available(tasks_root, || {
        pending_task_locked_in(&marker, task_id, true)
    })
}

fn pending_tasks_locked_in(
    tasks_root: &Path,
    session_id: &str,
    remove_empty_directory: bool,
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
        let (task, cleared_stale) = pending_task_locked_in(&path, task_id, remove_empty_directory)?;
        if let Some(task) = task {
            tasks.push(task);
        }
        stale_cleared |= cleared_stale;
    }
    tasks.sort_by(|left, right| left.id.cmp(&right.id));
    Ok((tasks, stale_cleared))
}

fn pending_task_locked_in(
    marker: &Path,
    task_id: &str,
    remove_empty_directory: bool,
) -> Result<(Option<PendingTask>, bool)> {
    let record = match marker_is_pending(marker, remove_empty_directory)? {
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
        .unwrap_or_else(|| super::super::bg::stdout_path(task_id));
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
    scan_pending_in_with_cleanup(tasks_root, session_id, true)
}

pub(crate) fn scan_pending_in_with_cleanup(
    tasks_root: &Path,
    session_id: &str,
    remove_empty_directory: bool,
) -> Result<PendingScan> {
    let (tasks, stale_cleared) =
        pending_tasks_in_with_cleanup(tasks_root, session_id, remove_empty_directory)?;
    Ok(PendingScan {
        pending: !tasks.is_empty(),
        stale_cleared,
    })
}

/// Returns the processes named by the session's task markers, or `None` when it
/// has none. Unlike the scans above, this never removes a stale marker.
pub(crate) fn marker_pids_in(tasks_root: &Path, session_id: &str) -> Result<Option<Vec<u32>>> {
    let dir = session_tasks_dir(tasks_root, session_id);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read {}", dir.display()));
        }
    };

    let mut pids = None;
    for entry in entries {
        let path = entry
            .with_context(|| format!("failed to read an entry in {}", dir.display()))?
            .path();
        if path
            .extension()
            .is_none_or(|extension| extension != "pending")
        {
            continue;
        }
        let pids = pids.get_or_insert_with(Vec::new);
        // A marker being written or removed just now names no process yet.
        if let Ok(content) = fs::read_to_string(&path)
            && let Ok(record) = serde_json::from_str::<TaskRecord>(&content)
        {
            let named = [record.parent_pid, record.worker_pid, record.command_pid];
            pids.extend(named.into_iter().flatten());
        }
    }
    Ok(pids)
}

/// Keeps the pending-task check and its lifecycle action atomic with task registration.
pub(crate) fn with_pending_scan_in<T>(
    tasks_root: &Path,
    session_id: &str,
    operation: impl FnOnce(PendingScan) -> Result<T>,
) -> Result<T> {
    with_registry_lock(tasks_root, || {
        let (tasks, stale_cleared) = pending_tasks_locked_in(tasks_root, session_id, true)?;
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

fn marker_is_pending(marker: &Path, remove_empty_directory: bool) -> Result<MarkerState> {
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
            if let Some(parent) = marker.parent()
                && remove_empty_directory
            {
                remove_empty_session_dir(parent);
            }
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
            if let Some(parent) = marker.parent()
                && remove_empty_directory
            {
                remove_empty_session_dir(parent);
            }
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
    if let Some(parent) = marker.parent()
        && remove_empty_directory
    {
        remove_empty_session_dir(parent);
    }
    Ok(MarkerState::ClearedStale)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs::{self, File, FileTimes, OpenOptions};
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    use chrono::{DateTime, Utc};
    use rstest::rstest;
    use serde_json::json;
    use tempfile::TempDir;

    use super::super::registry::marker_path;
    use super::{
        PendingTask, command_pid_is_alive, marker_pids_in, pending_marker_sessions_in,
        pending_tasks_in, try_pending_task_in,
    };
    use crate::shared::hex;

    #[rstest]
    #[case::missing_pid_is_inconclusive(None, false, true)]
    #[case::live_command_is_tracked(Some(42), true, true)]
    #[case::exited_command_is_not_tracked(Some(42), false, false)]
    fn missing_command_pid_does_not_prove_the_command_exited(
        #[case] command_pid: Option<u32>,
        #[case] process_alive: bool,
        #[case] expected: bool,
    ) {
        assert_eq!(
            command_pid_is_alive(command_pid, |_| process_alive),
            expected,
        );
    }

    #[rstest]
    #[case::no_marker(&[], None)]
    #[case::other_files_only(&[("notes.txt", "{}")], None)]
    #[case::processes_of_every_marker(
        &[
            (
                "a1b2c3d4-e5f6-4789-8abc-def012345678.pending",
                r#"{"parent_pid":41,"worker_pid":null,"command_pid":43}"#,
            ),
            (
                "b2c3d4e5-f6a7-4890-9bcd-ef0123456789.pending",
                r#"{"worker_pid":42}"#,
            ),
        ],
        Some(vec![41, 42, 43])
    )]
    #[case::half_written_marker(
        &[("a1b2c3d4-e5f6-4789-8abc-def012345678.pending", "{")],
        Some(vec![])
    )]
    fn lists_the_processes_named_by_markers(
        #[case] files: &[(&str, &str)],
        #[case] expected: Option<Vec<u32>>,
    ) {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let directory = tasks_root.path().join(hex::encode(b"fixture-session"));
        for (name, content) in files {
            fs::create_dir_all(&directory).expect("session directory should be created");
            fs::write(directory.join(name), content).expect("file should be written");
        }

        let mut pids =
            marker_pids_in(tasks_root.path(), "fixture-session").expect("markers should be read");
        if let Some(pids) = &mut pids {
            pids.sort_unstable();
        }

        assert_eq!(pids, expected);
    }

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
    fn pending_marker_scan_returns_only_sessions_with_pending_files() {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let pending_session = "fixture-pending-session";
        let empty_session = "fixture-empty-session";
        let missing_session = "fixture-missing-session";
        let symlink_session = "fixture-symlink-session";
        let dangling_symlink_session = "fixture-dangling-symlink-session";
        let unrequested_session = "fixture-unrequested-session";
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
        let unrequested_dir = tasks_root
            .path()
            .join(hex::encode(unrequested_session.as_bytes()));
        fs::create_dir_all(&unrequested_dir)
            .expect("unrequested session directory should be created");
        fs::write(unrequested_dir.join("fixture-task.pending"), "{}")
            .expect("unrequested marker should be written");
        fs::create_dir_all(tasks_root.path().join("not-hex"))
            .expect("invalid directory name should be created");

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
    fn pending_task_listing_returns_marker_details() {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let session_id = "fixture-session";
        let task_id = "00000000-0000-4000-8000-000000000001";
        let stdout_path = PathBuf::from(format!(
            "/fixture/armyknife-agent-bg-{task_id}/{task_id}.stdout"
        ));
        let expected_started_at = DateTime::parse_from_rfc3339("2026-01-02T03:04:05Z")
            .expect("fixture timestamp should parse")
            .with_timezone(&Utc);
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
                "description": "Run synthetic task",
                "command": ["synthetic-command", "--flag"],
                "started_at": expected_started_at.clone(),
            }))
            .expect("task marker should serialize"),
        )
        .expect("task marker should be written");

        let (mut tasks, stale_cleared) =
            pending_tasks_in(tasks_root.path(), session_id).expect("pending tasks should be read");
        for task in &mut tasks {
            task.elapsed_seconds = 0;
        }

        assert_eq!(
            (tasks, stale_cleared),
            (
                vec![PendingTask {
                    id: task_id.to_owned(),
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

    #[rstest]
    #[case::empty_directory_is_removed(false, true, false)]
    #[case::directory_with_other_data_is_preserved(true, true, true)]
    #[case::dry_run_keeps_empty_directory(false, false, true)]
    fn clearing_a_stale_marker_removes_its_session_directory_only_if_empty_and_cleanup_is_enabled(
        #[case] has_other_file: bool,
        #[case] remove_empty_directory: bool,
        #[case] expected_directory_exists: bool,
    ) {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let session_id = "fixture-session";
        let task_id = "00000000-0000-4000-8000-000000000001";
        let marker = marker_path(tasks_root.path(), session_id, task_id)
            .expect("task marker path should be valid");
        let session_dir = marker.parent().expect("marker should have a parent");
        fs::create_dir_all(session_dir).expect("session task directory should be created");
        fs::write(&marker, "invalid marker").expect("stale marker should be written");
        if has_other_file {
            fs::write(session_dir.join("other-data"), "kept")
                .expect("other session data should be written");
        }
        File::open(&marker)
            .expect("stale marker should be opened")
            .set_times(
                FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(10 * 60)),
            )
            .expect("stale marker time should be set");

        assert_eq!(
            (
                super::scan_pending_in_with_cleanup(
                    tasks_root.path(),
                    session_id,
                    remove_empty_directory,
                )
                .map(|scan| (scan.pending, scan.stale_cleared))
                .map_err(|error| error.to_string()),
                session_dir.exists(),
            ),
            (Ok((false, true)), expected_directory_exists),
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
                    stdout_path: super::super::super::bg::stdout_path(&task_id),
                }],
                false,
            ),
        );
    }
}
