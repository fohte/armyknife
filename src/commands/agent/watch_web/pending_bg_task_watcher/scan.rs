use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::path::PathBuf;

use crate::commands::agent::bg_tasks;

pub(super) type SessionScanner = dyn Fn(PathBuf, String, HashSet<u32>) -> anyhow::Result<bg_tasks::PendingWatchState>
    + Send
    + Sync;
pub(super) type PidWatchUpdater = dyn Fn(HashSet<u32>) -> anyhow::Result<()> + Send + Sync;

pub(super) fn scan_pending_session_states_with(
    tasks_root: &Path,
    scanner: &SessionScanner,
    exited_process_ids: &HashSet<u32>,
) -> anyhow::Result<HashMap<String, bg_tasks::PendingWatchState>> {
    let entries = match std::fs::read_dir(tasks_root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(error) => return Err(error.into()),
    };

    let mut session_states = HashMap::new();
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
        let state = scanner(
            tasks_root.to_owned(),
            session_id.clone(),
            exited_process_ids.clone(),
        )?;
        if state.pending {
            session_states.insert(session_id, state);
        }
    }
    Ok(session_states)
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

fn process_ids(session_states: &HashMap<String, bg_tasks::PendingWatchState>) -> HashSet<u32> {
    session_states
        .values()
        .flat_map(|state| state.process_ids.iter().copied())
        .collect()
}

pub(super) fn update_process_watch_set(
    update_watched_pids: &PidWatchUpdater,
    session_states: &HashMap<String, bg_tasks::PendingWatchState>,
) -> anyhow::Result<()> {
    update_watched_pids(process_ids(session_states))
}
