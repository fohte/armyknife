use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use notify::{RecursiveMode, Watcher};
use tokio::sync::{mpsc, watch};

use crate::commands::agent::bg_storage;
use crate::commands::agent::bg_tasks;
use crate::commands::agent::store;

const PENDING_TASK_EVENT_DEBOUNCE: Duration = Duration::from_millis(50);

#[derive(Clone)]
pub(super) struct PendingBgTaskSessions {
    pending_session_ids: watch::Sender<HashSet<String>>,
    watcher_available: bool,
}

impl PendingBgTaskSessions {
    #[cfg(test)]
    pub(super) fn empty() -> Self {
        let (pending_session_ids, _) = watch::channel(HashSet::new());
        Self {
            pending_session_ids,
            watcher_available: true,
        }
    }

    pub(super) fn snapshot(&self) -> HashSet<String> {
        self.pending_session_ids.borrow().clone()
    }

    pub(super) fn watcher_available(&self) -> bool {
        self.watcher_available
    }
}

pub(super) struct PendingBgTaskWatcher {
    sessions: PendingBgTaskSessions,
    _watcher: Option<notify::RecommendedWatcher>,
}

impl PendingBgTaskWatcher {
    pub(super) fn start_or_warn() -> Self {
        match Self::start() {
            Ok(watcher) => watcher,
            Err(error) => {
                tracing::warn!(%error, "failed to start background-task marker watcher");
                match bg_tasks::tasks_dir()
                    .and_then(|tasks_root| scan_pending_sessions(&tasks_root))
                {
                    Ok(sessions) => Self::without_watcher(sessions),
                    Err(error) => {
                        tracing::warn!(%error, "failed to initialize background-task marker state");
                        Self::without_watcher(sessions_assuming_pending())
                    }
                }
            }
        }
    }

    pub(super) fn sessions(&self) -> PendingBgTaskSessions {
        self.sessions.clone()
    }

    fn start() -> anyhow::Result<Self> {
        let tasks_root = bg_tasks::tasks_dir()?;
        bg_storage::create_dir_secure(&tasks_root)?;

        let (updates, receiver) = mpsc::unbounded_channel();
        let callback_root = tasks_root.clone();
        let mut watcher = notify::recommended_watcher(
            move |event: notify::Result<notify::Event>| match event {
                Ok(event) if event.need_rescan() => {
                    let _ = updates.send(PendingBgTaskChange::Rescan);
                }
                Ok(event) => {
                    for session_id in event
                        .paths
                        .iter()
                        .filter_map(|path| session_id_for_event_path(&callback_root, path))
                    {
                        let _ = updates.send(PendingBgTaskChange::Session(session_id));
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "background-task marker filesystem watcher reported an error");
                    let _ = updates.send(PendingBgTaskChange::Rescan);
                }
            },
        )?;
        watcher.watch(&tasks_root, RecursiveMode::Recursive)?;

        let sessions = scan_pending_sessions(&tasks_root)?;
        let pending_session_ids = watch::channel(sessions).0;
        tokio::spawn(run_updates(
            tasks_root,
            receiver,
            pending_session_ids.clone(),
        ));

        Ok(Self {
            sessions: PendingBgTaskSessions {
                pending_session_ids,
                watcher_available: true,
            },
            _watcher: Some(watcher),
        })
    }

    fn without_watcher(sessions: HashSet<String>) -> Self {
        Self {
            sessions: PendingBgTaskSessions {
                pending_session_ids: watch::channel(sessions).0,
                watcher_available: false,
            },
            _watcher: None,
        }
    }
}

fn sessions_assuming_pending() -> HashSet<String> {
    match store::list_all_sessions() {
        Ok(sessions) => sessions
            .into_iter()
            .map(|session| session.session_id)
            .collect(),
        Err(error) => {
            tracing::warn!(
                %error,
                "failed to load sessions while assuming background tasks are pending"
            );
            HashSet::new()
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum PendingBgTaskChange {
    Session(String),
    Rescan,
}

fn session_id_for_event_path(tasks_root: &Path, path: &Path) -> Option<String> {
    let relative_path = path.strip_prefix(tasks_root).ok()?;
    let mut components = relative_path.components();
    let session_dir = match components.next()? {
        Component::Normal(session_dir) => session_dir.to_str()?,
        _ => return None,
    };
    let session_id = decode_hex(session_dir)?;

    match (components.next(), components.next()) {
        (None, None) => Some(session_id),
        (Some(Component::Normal(marker_name)), None)
            if Path::new(marker_name)
                .extension()
                .is_some_and(|extension| extension == "pending") =>
        {
            Some(session_id)
        }
        _ => None,
    }
}

fn decode_hex(encoded: &str) -> Option<String> {
    let (pairs, remainder) = encoded.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    let bytes = pairs
        .iter()
        .map(|pair| {
            let high = (pair[0] as char).to_digit(16)?;
            let low = (pair[1] as char).to_digit(16)?;
            Some(((high << 4) | low) as u8)
        })
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}

fn scan_pending_sessions(tasks_root: &Path) -> anyhow::Result<HashSet<String>> {
    let entries = match std::fs::read_dir(tasks_root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(HashSet::new()),
        Err(error) => return Err(error.into()),
    };

    let mut pending_session_ids = HashSet::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Some(encoded_session_id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(session_id) = decode_hex(&encoded_session_id) else {
            continue;
        };
        update_session_pending(tasks_root, &session_id, &mut pending_session_ids);
    }
    Ok(pending_session_ids)
}

fn update_session_pending(
    tasks_root: &Path,
    session_id: &str,
    pending_session_ids: &mut HashSet<String>,
) {
    match bg_tasks::has_pending_in(tasks_root, session_id) {
        Ok(true) => {
            pending_session_ids.insert(session_id.to_owned());
        }
        Ok(false) => {
            pending_session_ids.remove(session_id);
        }
        Err(error) => {
            tracing::warn!(
                event = "agent.bg_run.registry_read_failed",
                session = %session_id,
                error = %error,
            );
            pending_session_ids.insert(session_id.to_owned());
        }
    }
}

async fn run_updates(
    tasks_root: PathBuf,
    receiver: mpsc::UnboundedReceiver<PendingBgTaskChange>,
    pending_session_ids: watch::Sender<HashSet<String>>,
) {
    run_updates_with(
        tasks_root,
        receiver,
        pending_session_ids,
        store::touch_session,
    )
    .await;
}

async fn run_updates_with(
    tasks_root: PathBuf,
    mut receiver: mpsc::UnboundedReceiver<PendingBgTaskChange>,
    pending_session_ids: watch::Sender<HashSet<String>>,
    refresh_session: impl Fn(&str) -> anyhow::Result<()> + Send + Sync + 'static,
) {
    while let Some(first_change) = receiver.recv().await {
        let mut changes = vec![first_change];
        // Coalesce marker saves only while filesystem events are arriving.
        // ast-grep-ignore: no-polling-timer
        while let Ok(Some(change)) =
            tokio::time::timeout(PENDING_TASK_EVENT_DEBOUNCE, receiver.recv()).await
        {
            changes.push(change);
        }

        let previous_session_ids = pending_session_ids.borrow().clone();
        let mut updated_session_ids = previous_session_ids.clone();
        if changes.contains(&PendingBgTaskChange::Rescan) {
            match scan_pending_sessions(&tasks_root) {
                Ok(sessions) => updated_session_ids = sessions,
                Err(error) => {
                    tracing::warn!(%error, "failed to rescan background-task markers");
                }
            }
        } else {
            let affected_session_ids = changes
                .into_iter()
                .filter_map(|change| match change {
                    PendingBgTaskChange::Session(session_id) => Some(session_id),
                    PendingBgTaskChange::Rescan => None,
                })
                .collect::<HashSet<_>>();
            for session_id in affected_session_ids {
                update_session_pending(&tasks_root, &session_id, &mut updated_session_ids);
            }
        }
        let changed_session_ids = previous_session_ids
            .symmetric_difference(&updated_session_ids)
            .cloned()
            .collect::<Vec<_>>();
        if !changed_session_ids.is_empty() {
            pending_session_ids.send_replace(updated_session_ids);
            for session_id in changed_session_ids {
                if let Err(error) = refresh_session(&session_id) {
                    tracing::warn!(
                        event = "agent.bg_run.session_refresh_failed",
                        session = %session_id,
                        error = %error,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    const FIXTURE_TASK_ID: &str = "00000000-0000-4000-8000-000000000001";

    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use rstest::{fixture, rstest};
    use tempfile::TempDir;
    use tokio::sync::{mpsc, watch};

    use super::{
        PendingBgTaskChange, decode_hex, run_updates_with, scan_pending_sessions,
        session_id_for_event_path, update_session_pending,
    };
    use crate::commands::agent::bg_storage;

    #[fixture]
    fn tasks_root() -> TempDir {
        TempDir::new().expect("task registry directory should be created")
    }

    #[rstest]
    #[case::session_directory("fixture-session", None)]
    #[case::pending_marker(
        "fixture-session",
        Some("00000000-0000-4000-8000-000000000001.pending")
    )]
    fn event_paths_resolve_the_session_directory(
        #[case] session_id: &str,
        #[case] marker_name: Option<&str>,
        tasks_root: TempDir,
    ) {
        let session_dir = tasks_root.path().join(armyknife_session_dir(session_id));
        let event_path = marker_name.map_or_else(
            || session_dir.clone(),
            |marker_name| session_dir.join(marker_name),
        );

        assert_eq!(
            session_id_for_event_path(tasks_root.path(), &event_path),
            Some(session_id.to_owned()),
        );
    }

    #[rstest]
    fn ignores_temporary_marker_files_and_unrelated_paths(tasks_root: TempDir) {
        let session_dir = tasks_root
            .path()
            .join(armyknife_session_dir("fixture-session"));

        assert_eq!(
            session_id_for_event_path(
                tasks_root.path(),
                &session_dir.join(".fixture.pending.temporary"),
            ),
            None,
        );
        assert_eq!(
            session_id_for_event_path(tasks_root.path(), &tasks_root.path().join(".lock")),
            None,
        );
        assert_eq!(decode_hex("zz"), None);
    }

    #[rstest]
    fn adding_and_removing_a_pending_marker_updates_the_session_set(tasks_root: TempDir) {
        let session_id = "fixture-session";
        let task_dir = tasks_root.path().join(armyknife_session_dir(session_id));
        std::fs::create_dir_all(&task_dir).expect("session task directory should be created");
        let marker = task_dir.join(format!("{FIXTURE_TASK_ID}.pending"));
        let mut pending_session_ids = HashSet::new();

        std::fs::write(&marker, pending_task_record()).expect("pending marker should be written");
        update_session_pending(tasks_root.path(), session_id, &mut pending_session_ids);
        let after_add = pending_session_ids.clone();

        std::fs::remove_file(marker).expect("pending marker should be removed");
        update_session_pending(tasks_root.path(), session_id, &mut pending_session_ids);

        assert_eq!(
            (after_add, pending_session_ids),
            (HashSet::from([session_id.to_owned()]), HashSet::new())
        );
    }

    #[rstest]
    fn initial_scan_lists_sessions_with_pending_markers(tasks_root: TempDir) {
        let session_id = "fixture-session";
        let task_dir = tasks_root.path().join(armyknife_session_dir(session_id));
        std::fs::create_dir_all(&task_dir).expect("session task directory should be created");
        std::fs::write(
            task_dir.join(format!("{FIXTURE_TASK_ID}.pending")),
            pending_task_record(),
        )
        .expect("pending marker should be written");

        assert_eq!(
            scan_pending_sessions(tasks_root.path()).expect("pending sessions should be scanned"),
            HashSet::from([session_id.to_owned()]),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn session_events_update_the_watched_pending_set_and_refresh_the_session(
        tasks_root: TempDir,
    ) {
        let session_id = "fixture-session";
        let task_dir = tasks_root.path().join(armyknife_session_dir(session_id));
        std::fs::create_dir_all(&task_dir).expect("session task directory should be created");
        let marker = task_dir.join(format!("{FIXTURE_TASK_ID}.pending"));
        let (event_sender, event_receiver) = mpsc::unbounded_channel();
        let (pending_session_ids, mut pending_updates) = watch::channel(HashSet::new());
        let refreshed_sessions = Arc::new(Mutex::new(Vec::new()));
        let refreshed_sessions_for_callback = Arc::clone(&refreshed_sessions);
        let callback = move |session_id: &str| {
            refreshed_sessions_for_callback
                .lock()
                .expect("refresh records should be accessible")
                .push(session_id.to_owned());
            Ok(())
        };
        let updates_task = tokio::spawn(run_updates_with(
            tasks_root.path().to_owned(),
            event_receiver,
            pending_session_ids.clone(),
            callback,
        ));

        std::fs::write(&marker, pending_task_record()).expect("pending marker should be written");
        event_sender
            .send(PendingBgTaskChange::Session(session_id.to_owned()))
            .expect("session change should be queued");
        tokio::time::timeout(Duration::from_secs(1), pending_updates.changed())
            .await
            .expect("pending marker addition should update the watched set")
            .expect("pending set should remain available");
        let after_add = pending_updates.borrow().clone();

        std::fs::remove_file(marker).expect("pending marker should be removed");
        event_sender
            .send(PendingBgTaskChange::Session(session_id.to_owned()))
            .expect("session change should be queued");
        tokio::time::timeout(Duration::from_secs(1), pending_updates.changed())
            .await
            .expect("pending marker removal should update the watched set")
            .expect("pending set should remain available");
        let after_remove = pending_updates.borrow().clone();
        let refreshed_sessions = refreshed_sessions
            .lock()
            .expect("refresh records should be accessible")
            .clone();
        updates_task.abort();

        assert_eq!(
            (after_add, after_remove, refreshed_sessions),
            (
                HashSet::from([session_id.to_owned()]),
                HashSet::new(),
                vec![session_id.to_owned(), session_id.to_owned()],
            ),
        );
    }

    fn pending_task_record() -> String {
        serde_json::json!({
            "parent_pid": std::process::id(),
            "worker_pid": null,
            "command_pid": null,
        })
        .to_string()
    }

    fn armyknife_session_dir(session_id: &str) -> String {
        bg_storage::session_dir(std::path::Path::new(""), session_id)
            .file_name()
            .expect("session directory should have a name")
            .to_string_lossy()
            .into_owned()
    }
}
