use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use notify::event::{DataChange, ModifyKind};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::shared::file_watch::register_files_and_directories;

const SESSION_DATABASE: &str = "sessions.db";
const SESSION_WAL: &str = "sessions.db-wal";
const WAL_HEADER_SIZE: u64 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileSnapshot {
    device: u64,
    inode: u64,
    length: u64,
    modified_seconds: i64,
    modified_nanoseconds: i64,
    changed_seconds: i64,
    changed_nanoseconds: i64,
}

impl FileSnapshot {
    fn read(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        metadata.is_file().then_some(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            length: metadata.len(),
            modified_seconds: metadata.mtime(),
            modified_nanoseconds: metadata.mtime_nsec(),
            changed_seconds: metadata.ctime(),
            changed_nanoseconds: metadata.ctime_nsec(),
        })
    }

    fn has_wal_frames(self) -> bool {
        self.length > WAL_HEADER_SIZE
    }
}

#[derive(Default)]
struct SessionStoreEventState {
    database: Option<FileSnapshot>,
    wal: Option<FileSnapshot>,
}

impl SessionStoreEventState {
    fn read(directory: &Path) -> Self {
        Self {
            database: FileSnapshot::read(&directory.join(SESSION_DATABASE)),
            wal: FileSnapshot::read(&directory.join(SESSION_WAL)),
        }
    }
}

fn session_store_files(directory: &Path) -> [PathBuf; 2] {
    [
        directory.join(SESSION_DATABASE),
        directory.join(SESSION_WAL),
    ]
}

fn register_session_store_files(
    watcher: &mut RecommendedWatcher,
    directory: &Path,
) -> notify::Result<()> {
    register_session_store_files_with(directory, |path, mode| watcher.watch(path, mode))
}

fn register_session_store_files_with(
    directory: &Path,
    register: impl FnMut(&Path, RecursiveMode) -> notify::Result<()>,
) -> notify::Result<()> {
    let files = session_store_files(directory);
    register_files_and_directories(&files, &[directory.to_path_buf()], register)
}

enum WatcherMessage {
    Event(notify::Result<Event>),
    Stop,
}

pub(super) struct SessionStoreFileWatcher {
    sender: Sender<WatcherMessage>,
    worker: Option<JoinHandle<()>>,
}

impl SessionStoreFileWatcher {
    pub(super) fn start(
        directory: &Path,
        on_change: impl Fn() + Send + 'static,
    ) -> notify::Result<Self> {
        let directory = directory.to_path_buf();
        let (sender, receiver) = mpsc::channel();
        let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
        let worker_sender = sender.clone();
        let worker = thread::Builder::new()
            .name("session-store-watcher".to_owned())
            .spawn(move || {
                run_session_store_watcher(
                    directory,
                    receiver,
                    worker_sender,
                    ready_sender,
                    on_change,
                );
            })
            .map_err(|error| {
                notify::Error::generic(&format!("failed to start watcher: {error}"))
            })?;

        match ready_receiver.recv() {
            Ok(Ok(())) => Ok(Self {
                sender,
                worker: Some(worker),
            }),
            Ok(Err(error)) => {
                let _ = worker.join();
                Err(error)
            }
            Err(error) => {
                let _ = worker.join();
                Err(notify::Error::generic(&format!(
                    "session store watcher stopped during setup: {error}"
                )))
            }
        }
    }
}

impl Drop for SessionStoreFileWatcher {
    fn drop(&mut self) {
        let _ = self.sender.send(WatcherMessage::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run_session_store_watcher(
    directory: PathBuf,
    receiver: Receiver<WatcherMessage>,
    sender: Sender<WatcherMessage>,
    ready: mpsc::SyncSender<notify::Result<()>>,
    on_change: impl Fn() + Send + 'static,
) {
    let callback_sender = sender.clone();
    let mut watcher = match notify::recommended_watcher(move |event| {
        let _ = callback_sender.send(WatcherMessage::Event(event));
    }) {
        Ok(watcher) => watcher,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    if let Err(error) = register_session_store_files(&mut watcher, &directory) {
        let _ = ready.send(Err(error));
        return;
    }
    let mut event_state = SessionStoreEventState::read(&directory);
    let _ = ready.send(Ok(()));

    while let Ok(message) = receiver.recv() {
        match message {
            WatcherMessage::Stop => return,
            WatcherMessage::Event(event) => {
                if handle_session_store_event(event, &directory, &mut event_state, |path, mode| {
                    watcher.watch(path, mode)
                }) {
                    on_change();
                }
            }
        }
    }
}

fn handle_session_store_event(
    event: notify::Result<Event>,
    directory: &Path,
    event_state: &mut SessionStoreEventState,
    register: impl FnMut(&Path, RecursiveMode) -> notify::Result<()>,
) -> bool {
    let mut register = register;
    match event {
        Ok(event) => {
            let database_path = directory.join(SESSION_DATABASE);
            let wal_path = directory.join(SESSION_WAL);
            let touches = |path: &Path| event.paths.iter().any(|event_path| event_path == path);
            let parent_change = touches(directory) && !event.kind.is_access();
            let data_change = matches!(
                event.kind,
                EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Any)
            );
            let lifecycle_change = matches!(
                event.kind,
                EventKind::Create(_)
                    | EventKind::Remove(_)
                    | EventKind::Modify(ModifyKind::Name(_))
            );
            let database_change = data_change && touches(&database_path);
            let wal_data_change = data_change && touches(&wal_path);
            let database_lifecycle_change = lifecycle_change && touches(&database_path);
            let wal_lifecycle_change = lifecycle_change && touches(&wal_path);
            let target_lifecycle_change = database_lifecycle_change || wal_lifecycle_change;
            if !event.need_rescan()
                && !parent_change
                && !database_change
                && !wal_data_change
                && !target_lifecycle_change
            {
                return false;
            }

            if let Err(error) = register_session_store_files_with(directory, &mut register) {
                tracing::warn!(%error, "failed to refresh session store filesystem watches");
                return true;
            }

            let current = SessionStoreEventState::read(directory);
            let database_replaced = event_state.database != current.database;
            let wal_changed = event_state.wal != current.wal;
            *event_state = current;

            if event.need_rescan()
                || database_change
                || database_lifecycle_change
                || database_replaced
            {
                return true;
            }

            let wal_has_frames = event_state.wal.is_some_and(FileSnapshot::has_wal_frames);
            if wal_has_frames && (wal_data_change || wal_lifecycle_change || wal_changed) {
                return true;
            }

            false
        }
        Err(error) => {
            tracing::warn!(%error, "session store filesystem watcher reported an error");
            if let Err(error) = register_session_store_files_with(directory, &mut register) {
                tracing::warn!(%error, "failed to restore session store filesystem watches");
            }
            *event_state = SessionStoreEventState::read(directory);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use notify::event::{DataChange, Flag, ModifyKind};
    use notify::{Event, EventKind, RecursiveMode};
    use rstest::{fixture, rstest};

    use super::{FileSnapshot, SessionStoreEventState, handle_session_store_event};

    struct SessionStoreFixture {
        _temporary: tempfile::TempDir,
        directory: PathBuf,
        database: PathBuf,
        wal: PathBuf,
    }

    #[fixture]
    fn session_store_fixture() -> SessionStoreFixture {
        let temporary = tempfile::tempdir().unwrap();
        let directory = temporary.path().join("sessions");
        fs::create_dir(&directory).unwrap();
        let database = directory.join("sessions.db");
        let wal = directory.join("sessions.db-wal");
        fs::write(&database, "fixture database").unwrap();
        SessionStoreFixture {
            _temporary: temporary,
            directory,
            database,
            wal,
        }
    }

    fn handle(
        event: Event,
        fixture: &SessionStoreFixture,
        state: &mut SessionStoreEventState,
    ) -> bool {
        handle_session_store_event(Ok(event), &fixture.directory, state, |_, _| Ok(()))
    }

    fn parent_event(directory: &Path) -> Event {
        Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
            .add_path(directory.to_path_buf())
    }

    #[rstest]
    fn database_replacement_notifies_after_a_parent_event(
        session_store_fixture: SessionStoreFixture,
    ) {
        let fixture = session_store_fixture;
        let replacement = fixture.directory.join("replacement.db");
        let mut state = SessionStoreEventState::read(&fixture.directory);
        fs::write(&replacement, "new database").unwrap();
        fs::rename(replacement, &fixture.database).unwrap();

        assert_eq!(
            handle(parent_event(&fixture.directory), &fixture, &mut state),
            true,
        );
    }

    #[rstest]
    fn empty_wal_lifecycle_does_not_request_refresh(session_store_fixture: SessionStoreFixture) {
        let fixture = session_store_fixture;
        let mut state = SessionStoreEventState::read(&fixture.directory);

        fs::write(&fixture.wal, vec![0; 32]).unwrap();
        let created_empty_wal = handle(parent_event(&fixture.directory), &fixture, &mut state);
        fs::remove_file(&fixture.wal).unwrap();
        let removed_empty_wal = handle(parent_event(&fixture.directory), &fixture, &mut state);

        assert_eq!((created_empty_wal, removed_empty_wal), (false, false));
    }

    #[rstest]
    fn frame_bearing_wal_data_change_notifies(session_store_fixture: SessionStoreFixture) {
        let fixture = session_store_fixture;
        fs::write(&fixture.wal, vec![0; 40]).unwrap();
        let mut state = SessionStoreEventState::read(&fixture.directory);
        fs::write(&fixture.wal, vec![1; 48]).unwrap();
        let event = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
            .add_path(fixture.wal.clone());

        assert_eq!(handle(event, &fixture, &mut state), true);
    }

    #[rstest]
    fn unchanged_wal_has_no_refresh_on_parent_changes(session_store_fixture: SessionStoreFixture) {
        let fixture = session_store_fixture;
        fs::write(&fixture.wal, vec![0; 40]).unwrap();
        let mut state = SessionStoreEventState::read(&fixture.directory);
        let snapshot = FileSnapshot::read(&fixture.wal);

        assert_eq!(
            (
                handle(parent_event(&fixture.directory), &fixture, &mut state),
                snapshot
            ),
            (false, state.wal),
        );
    }

    #[rstest]
    fn database_data_events_request_a_refresh(session_store_fixture: SessionStoreFixture) {
        let fixture = session_store_fixture;
        let mut state = SessionStoreEventState::read(&fixture.directory);
        let event = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
            .add_path(fixture.database.clone());

        assert_eq!(handle(event, &fixture, &mut state), true);
    }

    #[rstest]
    fn rescan_events_request_a_refresh(session_store_fixture: SessionStoreFixture) {
        let fixture = session_store_fixture;
        let mut state = SessionStoreEventState::read(&fixture.directory);
        let event = Event::new(EventKind::Other).set_flag(Flag::Rescan);

        assert_eq!(handle(event, &fixture, &mut state), true);
    }

    #[rstest]
    fn watcher_errors_request_a_refresh_and_restore_target_watches(
        session_store_fixture: SessionStoreFixture,
    ) {
        let fixture = session_store_fixture;
        let mut state = SessionStoreEventState::read(&fixture.directory);
        let mut registrations = Vec::new();
        let refreshed = handle_session_store_event(
            Err(notify::Error::generic("fixture watcher error")),
            &fixture.directory,
            &mut state,
            |path, mode| {
                registrations.push((path.to_path_buf(), mode));
                Ok(())
            },
        );

        assert_eq!(
            (refreshed, registrations),
            (
                true,
                vec![
                    (fixture.directory, RecursiveMode::NonRecursive),
                    (fixture.database, RecursiveMode::NonRecursive),
                    (fixture.wal, RecursiveMode::NonRecursive),
                ],
            ),
        );
    }

    #[rstest]
    fn failed_watch_restoration_still_requests_a_refresh(
        session_store_fixture: SessionStoreFixture,
    ) {
        let fixture = session_store_fixture;
        let mut state = SessionStoreEventState::read(&fixture.directory);
        let refreshed = handle_session_store_event(
            Ok(parent_event(&fixture.directory)),
            &fixture.directory,
            &mut state,
            |_, _| Err(notify::Error::generic("fixture registration error")),
        );

        assert_eq!(refreshed, true);
    }
}
