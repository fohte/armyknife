use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};

use super::{TaskRecord, UNREGISTERED_WORKER_GRACE, bg_storage, process, session_tasks_dir, store};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PendingWatchState {
    pub pending: bool,
    pub process_ids: HashSet<u32>,
    pub grace_deadline: Option<SystemTime>,
}

#[derive(Default)]
pub(crate) struct PendingWatchScan {
    pub state: PendingWatchState,
    pub stale_cleared: bool,
}

pub(super) enum MarkerState {
    Pending(Option<TaskRecord>),
    NotPending,
    ClearedStale,
}

struct MarkerWatchState {
    state: MarkerState,
    process_ids: HashSet<u32>,
    grace_deadline: Option<SystemTime>,
}

pub(super) fn marker_is_pending(marker: &Path) -> Result<MarkerState> {
    Ok(marker_watch_state(
        marker,
        SystemTime::now(),
        UNREGISTERED_WORKER_GRACE,
        false,
        process::is_process_alive,
    )?
    .state)
}

#[cfg(test)]
pub(crate) fn pending_watch_state_in(
    tasks_root: &Path,
    session_id: &str,
) -> Result<PendingWatchState> {
    pending_watch_state_in_excluding_pids(tasks_root, session_id, &HashSet::new())
}

pub(crate) fn pending_watch_state_in_excluding_pids(
    tasks_root: &Path,
    session_id: &str,
    exited_process_ids: &HashSet<u32>,
) -> Result<PendingWatchState> {
    let scan = pending_watch_state_in_with(
        tasks_root,
        session_id,
        SystemTime::now(),
        UNREGISTERED_WORKER_GRACE,
        true,
        |pid| !exited_process_ids.contains(&pid) && process::is_process_alive(pid),
    )?;
    if scan.stale_cleared {
        store::touch_session(session_id)?;
    }
    Ok(scan.state)
}

pub(crate) fn pending_watch_state_in_with(
    tasks_root: &Path,
    session_id: &str,
    now: SystemTime,
    grace_duration: Duration,
    capture_process_ids: bool,
    is_process_alive: impl Fn(u32) -> bool,
) -> Result<PendingWatchScan> {
    if !tasks_root.exists() {
        return Ok(PendingWatchScan::default());
    }
    super::with_registry_lock(tasks_root, || {
        let dir = session_tasks_dir(tasks_root, session_id);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(PendingWatchScan::default());
            }
            Err(error) => {
                return Err(error).with_context(|| format!("failed to read {}", dir.display()));
            }
        };

        let mut scan = PendingWatchScan::default();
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

            let marker_state = marker_watch_state(
                &path,
                now,
                grace_duration,
                capture_process_ids,
                &is_process_alive,
            )?;
            match marker_state.state {
                MarkerState::Pending(_) => {
                    let Some(task_id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                        continue;
                    };
                    bg_storage::task_id(task_id)?;
                    scan.state.pending = true;
                    scan.state.process_ids.extend(marker_state.process_ids);
                    if let Some(deadline) = marker_state.grace_deadline {
                        scan.state.grace_deadline = Some(
                            scan.state
                                .grace_deadline
                                .map_or(deadline, |current| current.min(deadline)),
                        );
                    }
                }
                MarkerState::ClearedStale => scan.stale_cleared = true,
                MarkerState::NotPending => {}
            }
        }
        Ok(scan)
    })
}

fn marker_watch_state(
    marker: &Path,
    now: SystemTime,
    grace_duration: Duration,
    capture_process_ids: bool,
    is_process_alive: impl Fn(u32) -> bool,
) -> Result<MarkerWatchState> {
    let metadata = match fs::metadata(marker) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(MarkerWatchState {
                state: MarkerState::NotPending,
                process_ids: HashSet::new(),
                grace_deadline: None,
            });
        }
        Err(error) => {
            return Err(error).with_context(|| format!("failed to stat {}", marker.display()));
        }
    };
    let modified = metadata.modified().ok();
    let age = modified
        .and_then(|modified| now.duration_since(modified).ok())
        .unwrap_or_default();
    let grace_deadline = modified.and_then(|modified| modified.checked_add(grace_duration));
    let pending_during_grace = |state| MarkerWatchState {
        state,
        process_ids: HashSet::new(),
        grace_deadline,
    };
    let content = match fs::read_to_string(marker) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(MarkerWatchState {
                state: MarkerState::NotPending,
                process_ids: HashSet::new(),
                grace_deadline: None,
            });
        }
        Err(_error) if age < grace_duration => {
            return Ok(pending_during_grace(MarkerState::Pending(None)));
        }
        Err(error) => {
            tracing::warn!(
                event = "agent.bg_run.task_marker_read_failed",
                marker = %marker.display(),
                error = %error,
            );
            fs::remove_file(marker)?;
            return Ok(MarkerWatchState {
                state: MarkerState::ClearedStale,
                process_ids: HashSet::new(),
                grace_deadline: None,
            });
        }
    };
    let record = match serde_json::from_str::<TaskRecord>(&content) {
        Ok(record) => record,
        Err(_error) if age < grace_duration => {
            return Ok(pending_during_grace(MarkerState::Pending(None)));
        }
        Err(error) => {
            tracing::warn!(
                event = "agent.bg_run.task_marker_invalid",
                marker = %marker.display(),
                error = %error,
            );
            fs::remove_file(marker)?;
            return Ok(MarkerWatchState {
                state: MarkerState::ClearedStale,
                process_ids: HashSet::new(),
                grace_deadline: None,
            });
        }
    };

    let mut process_ids = HashSet::new();
    let mut has_live_process = false;
    for pid in [record.parent_pid, record.worker_pid, record.command_pid]
        .into_iter()
        .flatten()
    {
        if is_process_alive(pid) {
            has_live_process = true;
            if capture_process_ids {
                process_ids.insert(pid);
            } else {
                break;
            }
        }
    }
    if has_live_process {
        return Ok(MarkerWatchState {
            state: MarkerState::Pending(Some(record)),
            process_ids,
            grace_deadline: None,
        });
    }
    if age < grace_duration {
        return Ok(pending_during_grace(MarkerState::Pending(Some(record))));
    }

    tracing::info!(
        event = "agent.bg_run.stale_task_cleared",
        marker = %marker.display(),
    );
    fs::remove_file(marker)?;
    Ok(MarkerWatchState {
        state: MarkerState::ClearedStale,
        process_ids: HashSet::new(),
        grace_deadline: None,
    })
}
