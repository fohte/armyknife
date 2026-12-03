use std::path::Path;

use anyhow::Result;
use tokio::sync::OwnedMutexGuard;

use crate::commands::agent::store;

pub(super) struct CurrentSessionLocks {
    pub(super) session_id: String,
    pub(super) delivery_lock: std::fs::File,
    pub(super) session_action_guard: OwnedMutexGuard<()>,
}

pub(super) async fn resolve_current(sessions_dir: &Path, session_id: &str) -> Result<String> {
    let sessions_dir = sessions_dir.to_path_buf();
    let session_id = session_id.to_owned();
    tokio::task::spawn_blocking(move || {
        store::resolve_current_session_id_from(&sessions_dir, &session_id)
    })
    .await?
}

pub(super) async fn lock_current_action_and_delivery(
    sessions_dir: &Path,
    requested_session_id: &str,
    session_action_locks: &super::actions::SessionActionLocks,
) -> Result<CurrentSessionLocks> {
    let requested_session_id = requested_session_id.to_owned();
    loop {
        let current_session_id = resolve_current(sessions_dir, &requested_session_id).await?;
        let sessions_dir_for_lock = sessions_dir.to_path_buf();
        let session_id_for_lock = current_session_id.clone();
        let delivery_lock = tokio::task::spawn_blocking(move || {
            store::lock_watch_web_until_done_delivery_from(
                &sessions_dir_for_lock,
                &session_id_for_lock,
            )
        })
        .await??;
        let session_action_guard = session_action_locks
            .get_or_create(current_session_id.clone())
            .await
            .lock_owned()
            .await;
        if resolve_current(sessions_dir, &requested_session_id).await? == current_session_id {
            return Ok(CurrentSessionLocks {
                session_id: current_session_id,
                delivery_lock,
                session_action_guard,
            });
        }
        drop(session_action_guard);
        drop(delivery_lock);
    }
}
