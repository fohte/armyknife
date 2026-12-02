use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};

use super::{TaskRecord, UNREGISTERED_WORKER_GRACE, bg_storage, process, session_tasks_dir, store};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PendingWatchState {
    pub pending: bool,
    pub process_ids: HashSet<u32>,
    pub process_start_times: HashMap<u32, String>,
    pub referenced_process_start_times: HashMap<u32, Option<String>>,
    pub grace_deadline: Option<SystemTime>,
}

#[derive(Default)]
struct PendingWatchScan {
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
    process_start_times: HashMap<u32, String>,
    referenced_process_start_times: HashMap<u32, Option<String>>,
    grace_deadline: Option<SystemTime>,
}

pub(super) fn marker_is_pending(marker: &Path) -> Result<MarkerState> {
    Ok(marker_watch_state(
        marker,
        SystemTime::now(),
        UNREGISTERED_WORKER_GRACE,
        false,
        process::is_process_alive,
        process::process_start_time,
    )?
    .state)
}

pub(crate) fn pending_watch_state_in_with_exited_processes(
    tasks_root: &Path,
    session_id: &str,
    exited_process_start_times: &HashMap<u32, String>,
) -> Result<PendingWatchState> {
    let scan = pending_watch_state_in_with(
        tasks_root,
        session_id,
        SystemTime::now(),
        UNREGISTERED_WORKER_GRACE,
        true,
        |pid| {
            if let Some(exited_start_time) = exited_process_start_times.get(&pid)
                && process::process_start_time(pid).as_deref() == Some(exited_start_time.as_str())
            {
                return false;
            }
            process::is_process_alive(pid)
        },
        process::process_start_time,
    )?;
    if scan.stale_cleared {
        store::touch_session(session_id)?;
    }
    Ok(scan.state)
}

fn pending_watch_state_in_with(
    tasks_root: &Path,
    session_id: &str,
    now: SystemTime,
    grace_duration: Duration,
    capture_process_ids: bool,
    is_process_alive: impl Fn(u32) -> bool,
    process_start_time: impl Fn(u32) -> Option<String>,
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
                &process_start_time,
            )?;
            match marker_state.state {
                MarkerState::Pending(_) => {
                    let Some(task_id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                        continue;
                    };
                    bg_storage::task_id(task_id)?;
                    scan.state.pending = true;
                    scan.state.process_ids.extend(marker_state.process_ids);
                    scan.state
                        .process_start_times
                        .extend(marker_state.process_start_times);
                    scan.state
                        .referenced_process_start_times
                        .extend(marker_state.referenced_process_start_times);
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
    process_start_time: impl Fn(u32) -> Option<String>,
) -> Result<MarkerWatchState> {
    let metadata = match fs::metadata(marker) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(MarkerWatchState {
                state: MarkerState::NotPending,
                process_ids: HashSet::new(),
                process_start_times: HashMap::new(),
                referenced_process_start_times: HashMap::new(),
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
        process_start_times: HashMap::new(),
        referenced_process_start_times: HashMap::new(),
        grace_deadline,
    };
    let content = match fs::read_to_string(marker) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(MarkerWatchState {
                state: MarkerState::NotPending,
                process_ids: HashSet::new(),
                process_start_times: HashMap::new(),
                referenced_process_start_times: HashMap::new(),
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
                process_start_times: HashMap::new(),
                referenced_process_start_times: HashMap::new(),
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
                process_start_times: HashMap::new(),
                referenced_process_start_times: HashMap::new(),
                grace_deadline: None,
            });
        }
    };

    let mut process_ids = HashSet::new();
    let mut process_start_times = HashMap::new();
    let mut referenced_process_start_times = HashMap::new();
    let mut has_live_process = false;
    for pid in [record.parent_pid, record.worker_pid, record.command_pid]
        .into_iter()
        .flatten()
    {
        let alive = is_process_alive(pid);
        if capture_process_ids {
            if alive {
                let start_time = process_start_time(pid)
                    .with_context(|| format!("failed to read process start time for PID {pid}"))?;
                referenced_process_start_times.insert(pid, Some(start_time.clone()));
                process_ids.insert(pid);
                process_start_times.insert(pid, start_time);
            } else {
                referenced_process_start_times.insert(pid, None);
            }
        }
        if alive {
            has_live_process = true;
            if !capture_process_ids {
                break;
            }
        }
    }
    if has_live_process {
        return Ok(MarkerWatchState {
            state: MarkerState::Pending(Some(record)),
            process_ids,
            process_start_times,
            referenced_process_start_times,
            grace_deadline: None,
        });
    }
    if age < grace_duration {
        return Ok(MarkerWatchState {
            state: MarkerState::Pending(Some(record)),
            process_ids,
            process_start_times,
            referenced_process_start_times,
            grace_deadline,
        });
    }

    tracing::info!(
        event = "agent.bg_run.stale_task_cleared",
        marker = %marker.display(),
    );
    fs::remove_file(marker)?;
    Ok(MarkerWatchState {
        state: MarkerState::ClearedStale,
        process_ids: HashSet::new(),
        process_start_times: HashMap::new(),
        referenced_process_start_times: HashMap::new(),
        grace_deadline: None,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::fs::{FileTimes, OpenOptions};
    use std::time::{Duration, SystemTime};

    use tempfile::TempDir;

    use super::{PendingWatchState, pending_watch_state_in_with};

    const FIXTURE_SESSION_ID: &str = "fixture-session";
    const FIXTURE_TASK_ID: &str = "00000000-0000-4000-8000-000000000001";
    const FIXTURE_WORKER_PID: u32 = 31_415;
    const FIXTURE_PROCESS_START_TIME: &str = "fixture-process-start";

    #[test]
    fn worker_exit_clears_unchanged_marker_after_grace() {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let session_dir = super::super::session_tasks_dir(tasks_root.path(), FIXTURE_SESSION_ID);
        std::fs::create_dir_all(&session_dir).expect("session task directory should be created");
        let marker = session_dir.join(format!("{FIXTURE_TASK_ID}.pending"));
        std::fs::write(
            &marker,
            serde_json::json!({
                "parent_pid": null,
                "worker_pid": FIXTURE_WORKER_PID,
                "command_pid": null,
            })
            .to_string(),
        )
        .expect("pending marker should be written");
        set_modified(&marker, SystemTime::now() - Duration::from_secs(2));

        let initial = pending_watch_state_in_with(
            tasks_root.path(),
            FIXTURE_SESSION_ID,
            SystemTime::now(),
            Duration::from_secs(1),
            true,
            |pid| pid == FIXTURE_WORKER_PID,
            |pid| (pid == FIXTURE_WORKER_PID).then(|| FIXTURE_PROCESS_START_TIME.to_owned()),
        )
        .expect("live worker should keep its marker pending");
        let after_exit = pending_watch_state_in_with(
            tasks_root.path(),
            FIXTURE_SESSION_ID,
            SystemTime::now(),
            Duration::from_secs(1),
            true,
            |_| false,
            |_| None,
        )
        .expect("exited worker should clear its stale marker");
        let expected_initial_state = PendingWatchState {
            pending: true,
            process_ids: HashSet::from([FIXTURE_WORKER_PID]),
            process_start_times: HashMap::from([(
                FIXTURE_WORKER_PID,
                FIXTURE_PROCESS_START_TIME.to_owned(),
            )]),
            referenced_process_start_times: HashMap::from([(
                FIXTURE_WORKER_PID,
                Some(FIXTURE_PROCESS_START_TIME.to_owned()),
            )]),
            grace_deadline: None,
        };

        assert_eq!(
            (
                initial.state,
                after_exit.state,
                after_exit.stale_cleared,
                marker.exists(),
            ),
            (
                expected_initial_state,
                PendingWatchState::default(),
                true,
                false,
            ),
        );
    }

    #[test]
    fn grace_deadline_clears_unchanged_marker() {
        let tasks_root = TempDir::new().expect("task registry directory should be created");
        let session_dir = super::super::session_tasks_dir(tasks_root.path(), FIXTURE_SESSION_ID);
        std::fs::create_dir_all(&session_dir).expect("session task directory should be created");
        let marker = session_dir.join(format!("{FIXTURE_TASK_ID}.pending"));
        std::fs::write(
            &marker,
            serde_json::json!({
                "parent_pid": null,
                "worker_pid": null,
                "command_pid": null,
            })
            .to_string(),
        )
        .expect("pending marker should be written");

        let grace_duration = Duration::from_secs(1);
        let initial = pending_watch_state_in_with(
            tasks_root.path(),
            FIXTURE_SESSION_ID,
            SystemTime::now(),
            grace_duration,
            true,
            |_| false,
            |_| None,
        )
        .expect("unregistered marker should remain pending during grace");
        let deadline = initial
            .state
            .grace_deadline
            .expect("pending marker should have a grace deadline");
        let after_deadline = pending_watch_state_in_with(
            tasks_root.path(),
            FIXTURE_SESSION_ID,
            deadline + Duration::from_millis(1),
            grace_duration,
            true,
            |_| false,
            |_| None,
        )
        .expect("expired grace marker should be cleared");

        assert_eq!(
            (
                initial.state.pending,
                initial.state.grace_deadline.is_some(),
                after_deadline.state,
                after_deadline.stale_cleared,
                marker.exists(),
            ),
            (true, true, PendingWatchState::default(), true, false,),
        );
    }

    fn set_modified(path: &std::path::Path, modified: SystemTime) {
        let file = OpenOptions::new()
            .write(true)
            .open(path)
            .expect("pending marker should open");
        file.set_times(FileTimes::new().set_modified(modified))
            .expect("pending marker timestamp should be set");
    }
}
