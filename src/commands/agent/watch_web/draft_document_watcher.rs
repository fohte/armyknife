use std::borrow::Borrow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

#[cfg(not(test))]
use notify::{RecommendedWatcher, Watcher};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::task::JoinHandle;

#[cfg(not(test))]
use crate::commands::agent::store::WatchWebReadStore;
use crate::commands::agent::types::Session;
#[cfg(not(test))]
use crate::shared::file_watch::register_files_and_directories;
use crate::shared::human_in_the_loop::{is_active_pr_draft_review_marker, review_document_path};

const DRAFT_DOCUMENT_DEBOUNCE: Duration = Duration::from_millis(200);

pub(super) struct DraftDocumentWatcher {
    updates: watch::Sender<u64>,
    tasks: Vec<JoinHandle<()>>,
}

impl DraftDocumentWatcher {
    #[cfg(not(test))]
    pub(super) fn start_or_warn(
        store: WatchWebReadStore,
        session_store_events: broadcast::Receiver<()>,
    ) -> Arc<Self> {
        match Self::start(store, session_store_events) {
            Ok(watcher) => Arc::new(watcher),
            Err(error) => {
                tracing::warn!(%error, "failed to start PR draft watcher; open drafts will refresh on focus");
                Self::without_watcher()
            }
        }
    }

    #[cfg(not(test))]
    fn start(
        store: WatchWebReadStore,
        session_store_events: broadcast::Receiver<()>,
    ) -> anyhow::Result<Self> {
        let draft_root = crate::commands::ai::pr_draft::draft_dir();
        std::fs::create_dir_all(&draft_root)?;
        let draft_root = std::fs::canonicalize(draft_root)?;
        let sessions = store.list_all_sessions()?;
        let paths = active_draft_paths(&sessions, &draft_root);
        let (watcher, filesystem_events) = create_draft_watcher(&paths)?;
        let (updates, _) = watch::channel(0_u64);
        let (filesystem_updates, filesystem_update_receiver) = watch::channel(0_u64);
        let watcher_task = tokio::spawn(run_draft_document_watcher(
            store,
            session_store_events,
            draft_root,
            paths,
            watcher,
            filesystem_events,
            filesystem_updates,
        ));
        let debounce_task = tokio::spawn(debounce_draft_events(
            filesystem_update_receiver,
            updates.clone(),
            DRAFT_DOCUMENT_DEBOUNCE,
        ));

        Ok(Self {
            updates,
            tasks: vec![watcher_task, debounce_task],
        })
    }

    pub(super) fn without_watcher() -> Arc<Self> {
        let (updates, _) = watch::channel(0_u64);
        Arc::new(Self {
            updates,
            tasks: Vec::new(),
        })
    }

    pub(super) fn subscribe(&self) -> watch::Receiver<u64> {
        self.updates.subscribe()
    }
}

impl Drop for DraftDocumentWatcher {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

type FilesystemEventReceiver = mpsc::UnboundedReceiver<notify::Result<notify::Event>>;

#[cfg(not(test))]
fn create_draft_watcher(
    paths: &[PathBuf],
) -> anyhow::Result<(RecommendedWatcher, FilesystemEventReceiver)> {
    let (event_sender, event_receiver) = mpsc::unbounded_channel();
    let mut watcher = notify::recommended_watcher(move |event| {
        let _ = event_sender.send(event);
    })?;
    register_files_and_directories(paths, &[], |path, mode| watcher.watch(path, mode))?;
    Ok((watcher, event_receiver))
}

fn replace_draft_watcher<S: Borrow<Session>, W>(
    sessions: &[S],
    draft_root: &Path,
    current_paths: &[PathBuf],
    create: impl FnOnce(&[PathBuf]) -> anyhow::Result<(W, FilesystemEventReceiver)>,
) -> anyhow::Result<Option<(W, FilesystemEventReceiver, Vec<PathBuf>)>> {
    let next_paths = active_draft_paths(sessions, draft_root);
    if next_paths == current_paths {
        return Ok(None);
    }
    let (watcher, events) = create(&next_paths)?;
    Ok(Some((watcher, events, next_paths)))
}

fn drain_session_store_events(receiver: &mut broadcast::Receiver<()>) -> bool {
    loop {
        match receiver.try_recv() {
            Ok(()) | Err(broadcast::error::TryRecvError::Lagged(_)) => {}
            Err(broadcast::error::TryRecvError::Empty) => return true,
            Err(broadcast::error::TryRecvError::Closed) => return false,
        }
    }
}

#[cfg(not(test))]
async fn run_draft_document_watcher(
    store: WatchWebReadStore,
    mut session_store_events: broadcast::Receiver<()>,
    draft_root: PathBuf,
    mut paths: Vec<PathBuf>,
    mut watcher: RecommendedWatcher,
    mut filesystem_events: FilesystemEventReceiver,
    filesystem_updates: watch::Sender<u64>,
) {
    let mut session_store_events_open = true;
    loop {
        tokio::select! {
            event = filesystem_events.recv() => {
                let Some(event) = event else { return; };
                if let Err(error) = &event {
                    tracing::warn!(%error, "PR draft filesystem watcher reported an error");
                }
                if !is_relevant_draft_event(&event, &paths) {
                    continue;
                }
                if let Err(error) = register_files_and_directories(&paths, &[], |path, mode| {
                    watcher.watch(path, mode)
                }) {
                    tracing::warn!(%error, "failed to refresh PR draft filesystem watches");
                }
                filesystem_updates.send_modify(|revision| *revision = revision.saturating_add(1));
            }
            session_event = session_store_events.recv(), if session_store_events_open => {
                match session_event {
                    Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => {
                        session_store_events_open = false;
                        tracing::warn!("session store event stream closed; keeping active PR draft watches");
                        continue;
                    }
                }
                if !drain_session_store_events(&mut session_store_events) {
                    session_store_events_open = false;
                    tracing::warn!("session store event stream closed; keeping active PR draft watches");
                }
                let sessions = match tokio::task::spawn_blocking({
                    let store = store.clone();
                    move || store.list_all_sessions()
                }).await {
                    Ok(Ok(sessions)) => sessions,
                    Ok(Err(error)) => {
                        tracing::warn!(%error, "failed to read active PR draft markers");
                        continue;
                    }
                    Err(error) => {
                        tracing::warn!(%error, "failed to read active PR draft markers");
                        continue;
                    }
                };
                match replace_draft_watcher(&sessions, &draft_root, &paths, create_draft_watcher) {
                    Ok(Some((next_watcher, next_events, next_paths))) => {
                        watcher = next_watcher;
                        filesystem_events = next_events;
                        paths = next_paths;
                        filesystem_updates.send_modify(|revision| *revision = revision.saturating_add(1));
                    }
                    Ok(None) => {}
                    Err(error) => {
                        tracing::warn!(%error, "failed to update active PR draft filesystem watches");
                    }
                }
            }
        }
    }
}

fn is_relevant_draft_event(event: &notify::Result<notify::Event>, paths: &[PathBuf]) -> bool {
    match event {
        Err(_) => true,
        Ok(event) if event.kind.is_access() => false,
        Ok(event) if event.need_rescan() => true,
        Ok(event) => event.paths.iter().any(|event_path| {
            paths.iter().any(|path| path == event_path)
                || paths
                    .iter()
                    .filter_map(|path| path.parent())
                    .any(|parent| parent == event_path.as_path())
        }),
    }
}

fn active_draft_paths<S: Borrow<Session>>(sessions: &[S], draft_root: &Path) -> Vec<PathBuf> {
    let mut paths = sessions
        .iter()
        .flat_map(|session| session.borrow().pending_human_review_ids.iter())
        .filter(|review_id| is_active_pr_draft_review_marker(review_id))
        .filter_map(|review_id| review_document_path(review_id))
        .filter_map(|path| canonical_draft_path(&path, draft_root))
        .collect::<Vec<_>>();
    paths.sort();
    paths.dedup();
    paths
}

fn canonical_draft_path(path: &Path, draft_root: &Path) -> Option<PathBuf> {
    let parent = path.parent()?;
    let file_name = path.file_name()?;
    let canonical_path = std::fs::canonicalize(parent).ok()?.join(file_name);
    if !canonical_path.starts_with(draft_root) {
        return None;
    }
    match std::fs::symlink_metadata(&canonical_path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => None,
        Ok(_) => Some(canonical_path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(canonical_path),
        Err(_) => None,
    }
}

async fn debounce_draft_events(
    mut filesystem_updates: watch::Receiver<u64>,
    updates: watch::Sender<u64>,
    debounce: Duration,
) {
    loop {
        if filesystem_updates.changed().await.is_err() {
            return;
        }
        loop {
            // Filesystem updates restart this timer to coalesce editor save bursts.
            // ast-grep-ignore: no-polling-timer
            tokio::select! {
                biased;
                changed = filesystem_updates.changed() => {
                    if changed.is_err() {
                        updates.send_modify(|revision| *revision = revision.saturating_add(1));
                        return;
                    }
                }
                () = tokio::time::sleep(debounce) => {
                    updates.send_modify(|revision| *revision = revision.saturating_add(1));
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::time::Duration;

    use chrono::Utc;
    use notify::event::{DataChange, ModifyKind};
    use notify::{Event, EventKind};
    use rstest::rstest;
    use tokio::sync::watch;

    use super::{
        DRAFT_DOCUMENT_DEBOUNCE, active_draft_paths, debounce_draft_events,
        drain_session_store_events, is_relevant_draft_event, replace_draft_watcher,
    };
    use crate::commands::agent::types::{Engine, Session, SessionStatus};
    use crate::shared::human_in_the_loop::{LockGuard, PR_DRAFT_REVIEW_MARKER};

    fn session(review_id: String) -> Session {
        Session {
            session_id: "fixture-session".to_owned(),
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: BTreeSet::new(),
            web_uis: Vec::new(),
            pending_human_review_ids: BTreeSet::from([review_id]),
            cwd: PathBuf::from("/fixture/workspace"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: SessionStatus::Stopped,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: None,
            vibe_enabled: false,
            launched_with_vibe: false,
            work_type_pinned: false,
            child_launch: Default::default(),
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[test]
    fn watches_only_the_active_pr_draft_files() {
        let temporary = tempfile::tempdir().unwrap();
        let draft_root = temporary.path().join("pr-body-draft");
        let active_draft = draft_root.join("fixture-owner/fixture-repository/topic.md");
        let outside_draft = temporary.path().join("other/topic.md");
        std::fs::create_dir_all(active_draft.parent().unwrap()).unwrap();
        std::fs::create_dir_all(outside_draft.parent().unwrap()).unwrap();
        std::fs::write(&active_draft, "active draft").unwrap();
        std::fs::write(&outside_draft, "other review").unwrap();
        let _active_lock = LockGuard::acquire(&active_draft).unwrap();
        let _outside_lock = LockGuard::acquire(&outside_draft).unwrap();
        let review_id = format!(
            "{PR_DRAFT_REVIEW_MARKER}fixture-review\0v2\0{}\0{}\0",
            1,
            active_draft.display(),
        );
        let outside_id = format!(
            "{PR_DRAFT_REVIEW_MARKER}fixture-outside\0v2\0{}\0{}\0",
            2,
            outside_draft.display(),
        );
        let mut active_session = session(review_id);
        active_session.pending_human_review_ids.insert(outside_id);
        active_session
            .pending_human_review_ids
            .insert(format!("{PR_DRAFT_REVIEW_MARKER}legacy-pathless"));
        let canonical_root = std::fs::canonicalize(&draft_root).unwrap();

        assert_eq!(
            active_draft_paths(&[active_session], &canonical_root),
            vec![std::fs::canonicalize(&active_draft).unwrap()],
        );
    }

    #[test]
    fn session_updates_replace_the_watch_set_for_the_new_open_draft() {
        let temporary = tempfile::tempdir().unwrap();
        let draft_root = temporary.path().join("pr-body-draft");
        let previous_path = draft_root.join("fixture-owner/fixture-repository/previous.md");
        let next_path = draft_root.join("fixture-owner/fixture-repository/next.md");
        std::fs::create_dir_all(previous_path.parent().unwrap()).unwrap();
        std::fs::write(&previous_path, "previous draft").unwrap();
        std::fs::write(&next_path, "next draft").unwrap();
        let _previous_lock = LockGuard::acquire(&previous_path).unwrap();
        let _next_lock = LockGuard::acquire(&next_path).unwrap();
        let canonical_root = std::fs::canonicalize(&draft_root).unwrap();
        let previous_sessions = [session(format!(
            "{PR_DRAFT_REVIEW_MARKER}fixture-previous\0v2\0{}\0{}\0",
            1,
            previous_path.display(),
        ))];
        let next_sessions = [session(format!(
            "{PR_DRAFT_REVIEW_MARKER}fixture-next\0v2\0{}\0{}\0",
            2,
            next_path.display(),
        ))];
        let current_paths = active_draft_paths(&previous_sessions, &canonical_root);
        let expected_paths = active_draft_paths(&next_sessions, &canonical_root);
        let mut registered_paths = Vec::new();

        let replacement =
            replace_draft_watcher(&next_sessions, &canonical_root, &current_paths, |paths| {
                registered_paths = paths.to_vec();
                let (_sender, receiver) = tokio::sync::mpsc::unbounded_channel();
                Ok(((), receiver))
            })
            .unwrap()
            .map(|(_, _, paths)| paths);

        assert_eq!(
            (registered_paths, replacement),
            (expected_paths.clone(), Some(expected_paths)),
        );
    }

    #[tokio::test]
    async fn queued_session_store_notifications_are_drained_before_reload() {
        let (sender, mut receiver) = tokio::sync::broadcast::channel(4);
        sender.send(()).unwrap();
        sender.send(()).unwrap();
        sender.send(()).unwrap();
        receiver.recv().await.unwrap();

        let stream_remains_open = drain_session_store_events(&mut receiver);

        assert_eq!(
            (stream_remains_open, receiver.try_recv()),
            (
                true,
                Err(tokio::sync::broadcast::error::TryRecvError::Empty)
            ),
        );
    }

    #[rstest]
    #[case::target_file("target", true)]
    #[case::kqueue_parent_path("parent", true)]
    #[case::inotify_sibling_path("sibling", false)]
    #[case::outside("outside", false)]
    fn draft_events_are_limited_to_open_draft_parents(
        #[case] event_path: &str,
        #[case] expected: bool,
    ) {
        let paths = vec![PathBuf::from("/fixture/drafts/owner/repo/topic.md")];
        let path = match event_path {
            "target" => paths[0].clone(),
            "parent" => paths[0].parent().unwrap().to_path_buf(),
            "sibling" => paths[0].with_file_name("sibling.md"),
            "outside" => PathBuf::from("/fixture/other/file.md"),
            _ => unreachable!("case path must be recognized"),
        };
        let event =
            Ok(Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any))).add_path(path));

        assert_eq!(is_relevant_draft_event(&event, &paths), expected);
    }

    #[tokio::test(start_paused = true)]
    async fn debounces_draft_events_until_the_trailing_delay_expires() {
        let (filesystem_updates, filesystem_update_receiver) = watch::channel(0_u64);
        let (updates, mut update_receiver) = watch::channel(0_u64);
        tokio::spawn(debounce_draft_events(
            filesystem_update_receiver,
            updates,
            DRAFT_DOCUMENT_DEBOUNCE,
        ));

        filesystem_updates.send_modify(|revision| *revision += 1);
        tokio::task::yield_now().await;
        tokio::time::advance(DRAFT_DOCUMENT_DEBOUNCE / 2).await;
        filesystem_updates.send_modify(|revision| *revision += 1);
        tokio::task::yield_now().await;
        tokio::time::advance(DRAFT_DOCUMENT_DEBOUNCE - Duration::from_millis(1)).await;
        tokio::task::yield_now().await;
        let update_before_trailing_delay = *update_receiver.borrow();
        tokio::time::advance(Duration::from_millis(1)).await;
        update_receiver.changed().await.unwrap();
        let update_after_trailing_delay = *update_receiver.borrow_and_update();

        assert_eq!(
            (update_before_trailing_delay, update_after_trailing_delay),
            (0, 1)
        );
    }
}
