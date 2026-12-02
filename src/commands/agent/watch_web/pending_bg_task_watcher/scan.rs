use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::commands::agent::bg_tasks;

pub(super) type ExitedProcessInstances = Arc<HashMap<u32, String>>;
pub(super) type ExitedProcessHistory = HashMap<String, ExitedProcessInstances>;
pub(super) type SessionScanner = dyn Fn(PathBuf, String, ExitedProcessInstances) -> anyhow::Result<bg_tasks::PendingWatchState>
    + Send
    + Sync;
pub(super) type PidWatchUpdater = dyn Fn(HashMap<u32, String>) -> anyhow::Result<()> + Send + Sync;

pub(super) fn scan_pending_session_states_with(
    tasks_root: &Path,
    scanner: &SessionScanner,
    exited_process_history: &ExitedProcessHistory,
) -> anyhow::Result<HashMap<String, bg_tasks::PendingWatchState>> {
    let entries = match std::fs::read_dir(tasks_root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(error) => return Err(error.into()),
    };

    let mut session_states = HashMap::new();
    let no_exited_processes = Arc::new(HashMap::new());
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Some(encoded_session_id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(session_id) = super::decode_hex(&encoded_session_id) else {
            continue;
        };
        let exited_processes = exited_process_history
            .get(&session_id)
            .cloned()
            .unwrap_or_else(|| Arc::clone(&no_exited_processes));
        let state = scanner(tasks_root.to_owned(), session_id.clone(), exited_processes)?;
        if state.pending {
            session_states.insert(session_id, state);
        }
    }
    Ok(session_states)
}

pub(super) fn retain_exited_process_history(
    exited_process_history: &mut ExitedProcessHistory,
    session_states: &HashMap<String, bg_tasks::PendingWatchState>,
) {
    exited_process_history.retain(|session_id, exited_processes| {
        let Some(state) = session_states.get(session_id) else {
            return false;
        };
        let exited_processes = Arc::make_mut(exited_processes);
        exited_processes.retain(|pid, start_time| {
            matches!(
                state.referenced_process_start_times.get(pid),
                Some(Some(reference)) if reference == start_time
            )
        });
        !exited_processes.is_empty()
    });
}

pub(super) fn pending_ids(
    session_states: &HashMap<String, bg_tasks::PendingWatchState>,
) -> HashSet<String> {
    session_states
        .iter()
        .filter(|(_, state)| state.pending)
        .map(|(session_id, _)| session_id.clone())
        .collect()
}

fn watched_processes(
    session_states: &HashMap<String, bg_tasks::PendingWatchState>,
) -> HashMap<u32, String> {
    let mut processes = HashMap::new();
    for state in session_states.values() {
        for pid in &state.process_ids {
            if let Some(start_time) = state.process_start_times.get(pid) {
                processes.insert(*pid, start_time.clone());
            }
        }
    }
    processes
}

pub(super) fn update_process_watch_set(
    update_watched_pids: &PidWatchUpdater,
    session_states: &HashMap<String, bg_tasks::PendingWatchState>,
) -> anyhow::Result<()> {
    update_watched_pids(watched_processes(session_states))
}
