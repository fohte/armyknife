use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use notify::event::{CreateKind, DataChange, ModifyKind, RemoveKind};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

const SESSION_DATABASE: &str = "sessions.db";
const SESSION_WAL: &str = "sessions.db-wal";
// SQLite WAL files start with a 32-byte header before committed frames.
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
        use std::os::unix::fs::MetadataExt;

        let metadata = std::fs::metadata(path).ok()?;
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

    fn same_file(self, other: Self) -> bool {
        (self.device, self.inode) == (other.device, other.inode)
    }
}

#[derive(Default)]
struct SessionStoreWatchSet {
    directory_registered: bool,
    targets: HashMap<PathBuf, Option<FileSnapshot>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SessionStoreUpdate {
    Changed,
    WatcherError,
}

trait SessionStoreWatcherOps {
    fn watch_path(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()>;
    fn unwatch_path(&mut self, path: &Path) -> notify::Result<()>;
}

impl SessionStoreWatcherOps for RecommendedWatcher {
    fn watch_path(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        self.watch(path, mode)
    }

    fn unwatch_path(&mut self, path: &Path) -> notify::Result<()> {
        self.unwatch(path)
    }
}

impl SessionStoreWatchSet {
    fn register<W: SessionStoreWatcherOps>(
        &mut self,
        directory: &Path,
        watcher: &mut W,
        force_rewatch: bool,
        force_rewatch_paths: &[PathBuf],
    ) -> notify::Result<bool> {
        if !self.directory_registered {
            watcher.watch_path(directory, RecursiveMode::NonRecursive)?;
            self.directory_registered = true;
        }

        let mut changed = false;
        for (path, is_database) in session_store_targets(directory) {
            let before = FileSnapshot::read(&path);
            let previous = self.targets.get(&path).copied();
            let force_target = force_rewatch || force_rewatch_paths.contains(&path);

            if previous.is_some_and(|previous| same_file(previous, before)) && !force_target {
                let previous = previous.flatten();
                if previous != before {
                    changed |= change_requires_refresh(is_database, before);
                }
                self.targets.insert(path, before);
                continue;
            }

            if previous.is_some_and(|previous| previous.is_some()) {
                if let Err(error) = watcher.unwatch_path(&path)
                    && !matches!(error.kind, notify::ErrorKind::PathNotFound)
                {
                    return Err(error);
                }
            }

            let (after, changed_during_registration) = register_session_target(&path, watcher)?;
            if let Some(previous) = previous {
                if previous.flatten() != after {
                    changed |= change_requires_refresh(is_database, after);
                }
            } else if changed_during_registration {
                changed |= change_requires_refresh(is_database, after);
            }
            self.targets.insert(path, after);
        }

        Ok(changed)
    }
}

fn same_file(previous: Option<FileSnapshot>, current: Option<FileSnapshot>) -> bool {
    match (previous, current) {
        (Some(previous), Some(current)) => previous.same_file(current),
        (None, None) => true,
        _ => false,
    }
}

fn register_session_target<W: SessionStoreWatcherOps>(
    path: &Path,
    watcher: &mut W,
) -> notify::Result<(Option<FileSnapshot>, bool)> {
    let mut changed_during_registration = false;
    loop {
        let Some(before) = FileSnapshot::read(path) else {
            if FileSnapshot::read(path).is_some() {
                changed_during_registration = true;
                continue;
            }
            return Ok((None, changed_during_registration));
        };

        match watcher.watch_path(path, RecursiveMode::NonRecursive) {
            Ok(()) => {}
            Err(error) if matches!(error.kind, notify::ErrorKind::PathNotFound) => {
                changed_during_registration = true;
                if FileSnapshot::read(path).is_none() {
                    return Ok((None, changed_during_registration));
                }
                continue;
            }
            Err(error) => return Err(error),
        }

        match FileSnapshot::read(path) {
            Some(after) if before.same_file(after) => {
                changed_during_registration |= before != after;
                return Ok((Some(after), changed_during_registration));
            }
            Some(_) => {
                changed_during_registration = true;
                if let Err(error) = watcher.unwatch_path(path)
                    && !matches!(error.kind, notify::ErrorKind::PathNotFound)
                {
                    return Err(error);
                }
            }
            None => {
                changed_during_registration = true;
                if let Err(error) = watcher.unwatch_path(path)
                    && !matches!(error.kind, notify::ErrorKind::PathNotFound)
                {
                    return Err(error);
                }
                return Ok((None, changed_during_registration));
            }
        }
    }
}

fn session_store_targets(directory: &Path) -> [(PathBuf, bool); 2] {
    [
        (directory.join(SESSION_DATABASE), true),
        (directory.join(SESSION_WAL), false),
    ]
}

fn change_requires_refresh(is_database: bool, snapshot: Option<FileSnapshot>) -> bool {
    is_database || snapshot.is_some_and(FileSnapshot::has_wal_frames)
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
        on_change: impl Fn(SessionStoreUpdate) + Send + 'static,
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
            .map_err(|error| notify::Error::generic(format!("failed to start watcher: {error}")))?;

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
                Err(notify::Error::generic(format!(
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
    on_change: impl Fn(SessionStoreUpdate) + Send + 'static,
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
    let mut watch_set = SessionStoreWatchSet::default();
    let initial_result = watch_set.register(&directory, &mut watcher, false, &[]);
    match initial_result {
        Ok(changed) => {
            if changed {
                on_change(SessionStoreUpdate::Changed);
            }
        }
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    }
    let _ = ready.send(Ok(()));

    while let Ok(message) = receiver.recv() {
        match message {
            WatcherMessage::Stop => return,
            WatcherMessage::Event(Ok(event)) => {
                let changed =
                    handle_session_store_event(&event, &directory, &mut watch_set, &mut watcher);
                if changed {
                    on_change(SessionStoreUpdate::Changed);
                }
            }
            WatcherMessage::Event(Err(error)) => {
                tracing::warn!(%error, "session store filesystem watcher reported an error");
                if let Err(error) = watch_set.register(&directory, &mut watcher, true, &[]) {
                    tracing::warn!(%error, "failed to restore session store filesystem watches");
                }
                on_change(SessionStoreUpdate::WatcherError);
            }
        }
    }
}

fn handle_session_store_event<W: SessionStoreWatcherOps>(
    event: &Event,
    directory: &Path,
    watch_set: &mut SessionStoreWatchSet,
    watcher: &mut W,
) -> bool {
    if event.need_rescan() {
        if let Err(error) = watch_set.register(directory, watcher, true, &[]) {
            tracing::warn!(%error, "failed to restore session store filesystem watches");
        }
        return true;
    }

    let targets = session_store_targets(directory);
    let direct_data_change = event
        .paths
        .iter()
        .any(|path| targets.iter().any(|(target, _)| path == target))
        && matches!(
            event.kind,
            EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Any)
        );
    if direct_data_change {
        return true;
    }

    let parent_changed = event.paths.iter().any(|path| path == directory)
        && matches!(
            event.kind,
            EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Any | ModifyKind::Name(_))
                | EventKind::Create(CreateKind::Any | CreateKind::Folder)
                | EventKind::Remove(RemoveKind::Any | RemoveKind::Folder)
        );
    let force_rewatch_paths = targets
        .iter()
        .filter(|(target, _)| event.paths.iter().any(|path| path == target))
        .filter(|_| {
            matches!(
                event.kind,
                EventKind::Create(CreateKind::Any | CreateKind::File)
                    | EventKind::Remove(RemoveKind::Any | RemoveKind::File)
                    | EventKind::Modify(ModifyKind::Name(_))
            )
        })
        .map(|(target, _)| target.clone())
        .collect::<Vec<_>>();
    let target_lifecycle_changed = !force_rewatch_paths.is_empty();
    if !parent_changed && !target_lifecycle_changed {
        return false;
    }

    match watch_set.register(directory, watcher, false, &force_rewatch_paths) {
        Ok(changed) => changed,
        Err(error) => {
            tracing::warn!(%error, "failed to refresh session store filesystem watches");
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use notify::event::{DataChange, ModifyKind};
    use rstest::{fixture, rstest};

    use super::*;

    #[derive(Default)]
    struct FakeWatcher {
        registrations: Vec<(PathBuf, RecursiveMode)>,
        unregistrations: Vec<PathBuf>,
        change_on_watch: Option<PathBuf>,
        replace_on_watch: Option<(PathBuf, PathBuf)>,
    }

    impl SessionStoreWatcherOps for FakeWatcher {
        fn watch_path(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
            self.registrations.push((path.to_path_buf(), mode));
            if self.change_on_watch.as_deref() == Some(path) {
                self.change_on_watch = None;
                fs::write(path, "changed during registration")
                    .expect("database should change during watch registration");
            }
            if self
                .replace_on_watch
                .as_ref()
                .is_some_and(|(target, _)| target == path)
            {
                let (_, replacement) = self.replace_on_watch.take().unwrap();
                fs::rename(replacement, path)
                    .expect("database should be replaced during watch registration");
            }
            Ok(())
        }

        fn unwatch_path(&mut self, path: &Path) -> notify::Result<()> {
            self.unregistrations.push(path.to_path_buf());
            Ok(())
        }
    }

    struct SessionStoreFixture {
        _root: tempfile::TempDir,
        directory: PathBuf,
        database: PathBuf,
    }

    #[fixture]
    fn session_store_fixture() -> SessionStoreFixture {
        let root = tempfile::tempdir().expect("fixture root should be created");
        let directory = root.path().join("sessions");
        fs::create_dir(&directory).expect("sessions directory should be created");
        let database = directory.join(SESSION_DATABASE);
        fs::write(&database, "database fixture").expect("database should be created");
        SessionStoreFixture {
            _root: root,
            directory,
            database,
        }
    }

    #[rstest]
    fn watches_only_existing_database_targets_and_their_parent_non_recursively(
        session_store_fixture: SessionStoreFixture,
    ) {
        let directory = session_store_fixture.directory.clone();
        fs::create_dir_all(directory.join("lock")).expect("lock directory should be created");
        fs::write(directory.join(SESSION_WAL), "wal").expect("WAL should be created");
        fs::write(directory.join("sessions.db-shm"), "shm").expect("shared memory should exist");
        fs::write(directory.join("lock/fixture.json"), "lock").expect("lock child should exist");
        let mut watcher = FakeWatcher::default();

        SessionStoreWatchSet::default()
            .register(&directory, &mut watcher, false, &[])
            .expect("fixed session store targets should be registered");

        assert_eq!(
            watcher.registrations,
            vec![
                (directory.clone(), RecursiveMode::NonRecursive),
                (
                    directory.join(SESSION_DATABASE),
                    RecursiveMode::NonRecursive
                ),
                (directory.join(SESSION_WAL), RecursiveMode::NonRecursive),
            ],
        );
    }

    #[rstest]
    #[case::wal_header_create("sessions.db-wal", 32, false)]
    #[case::shared_memory_create("sessions.db-shm", 64, false)]
    #[case::wal_frames_create("sessions.db-wal", 64, true)]
    fn parent_events_recheck_fixed_targets_without_assuming_a_child_name(
        #[case] name: &str,
        #[case] length: usize,
        #[case] expected_refresh: bool,
        session_store_fixture: SessionStoreFixture,
    ) {
        let directory = session_store_fixture.directory;
        let mut watch_set = SessionStoreWatchSet::default();
        let mut watcher = FakeWatcher::default();
        watch_set
            .register(&directory, &mut watcher, false, &[])
            .expect("initial targets should be registered");
        fs::write(directory.join(name), vec![b'x'; length]).expect("child should be created");
        let event = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
            .add_path(directory.clone());

        let should_refresh =
            handle_session_store_event(&event, &directory, &mut watch_set, &mut watcher);

        assert_eq!(should_refresh, expected_refresh);
    }

    #[rstest]
    fn wal_lifecycle_rearms_the_watch_without_refreshing_until_frames_exist(
        session_store_fixture: SessionStoreFixture,
    ) {
        let directory = session_store_fixture.directory;
        let wal_path = directory.join(SESSION_WAL);
        let mut watch_set = SessionStoreWatchSet::default();
        let mut watcher = FakeWatcher::default();
        watch_set
            .register(&directory, &mut watcher, false, &[])
            .expect("initial targets should be registered");
        let parent_event = || {
            Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
                .add_path(directory.clone())
        };

        fs::write(&wal_path, vec![b'h'; WAL_HEADER_SIZE as usize])
            .expect("WAL header should be created");
        let header_creation =
            handle_session_store_event(&parent_event(), &directory, &mut watch_set, &mut watcher);
        fs::remove_file(&wal_path).expect("WAL should be removed");
        let removal =
            handle_session_store_event(&parent_event(), &directory, &mut watch_set, &mut watcher);

        assert_eq!(
            (
                header_creation,
                removal,
                watcher.registrations,
                watcher.unregistrations,
            ),
            (
                false,
                false,
                vec![
                    (directory.clone(), RecursiveMode::NonRecursive),
                    (
                        directory.join(SESSION_DATABASE),
                        RecursiveMode::NonRecursive,
                    ),
                    (wal_path.clone(), RecursiveMode::NonRecursive),
                ],
                vec![wal_path],
            ),
        );
    }

    #[rstest]
    fn target_data_change_during_registration_keeps_the_watch(
        session_store_fixture: SessionStoreFixture,
    ) {
        let directory = session_store_fixture.directory;
        let database = session_store_fixture.database;
        let mut watch_set = SessionStoreWatchSet::default();
        let mut watcher = FakeWatcher {
            change_on_watch: Some(database.clone()),
            ..FakeWatcher::default()
        };
        let changed = watch_set
            .register(&directory, &mut watcher, false, &[])
            .expect("target registration should finish");
        let later_change = handle_session_store_event(
            &Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
                .add_path(database.clone()),
            &directory,
            &mut watch_set,
            &mut watcher,
        );

        assert_eq!(
            (
                changed,
                later_change,
                watcher.registrations,
                watcher.unregistrations,
            ),
            (
                true,
                true,
                vec![
                    (directory.clone(), RecursiveMode::NonRecursive),
                    (database.clone(), RecursiveMode::NonRecursive),
                ],
                Vec::new(),
            ),
        );
    }

    #[rstest]
    fn target_replacement_during_registration_retries_the_new_inode(
        session_store_fixture: SessionStoreFixture,
    ) {
        let directory = session_store_fixture.directory;
        let database = session_store_fixture.database;
        let replacement = directory.join("replacement.db");
        fs::write(&replacement, "replacement database").expect("replacement database should exist");
        let mut watch_set = SessionStoreWatchSet::default();
        let mut watcher = FakeWatcher {
            replace_on_watch: Some((database.clone(), replacement)),
            ..FakeWatcher::default()
        };

        let changed = watch_set
            .register(&directory, &mut watcher, false, &[])
            .expect("replacement should be watched before registration finishes");

        assert_eq!(
            (
                changed,
                watch_set.targets.get(&database).copied().flatten(),
                FileSnapshot::read(&database),
                watcher.registrations,
                watcher.unregistrations,
            ),
            (
                true,
                FileSnapshot::read(&database),
                FileSnapshot::read(&database),
                vec![
                    (directory.clone(), RecursiveMode::NonRecursive),
                    (database.clone(), RecursiveMode::NonRecursive),
                    (database.clone(), RecursiveMode::NonRecursive),
                ],
                vec![database],
            ),
        );
    }

    #[rstest]
    #[case::kqueue_parent_path(true)]
    #[case::inotify_target_path(false)]
    fn recreated_database_stays_watched_for_later_writes(
        #[case] report_parent_directory: bool,
        session_store_fixture: SessionStoreFixture,
    ) {
        let directory = session_store_fixture.directory;
        let database = session_store_fixture.database;
        let replacement = directory.join("replacement.db");
        fs::write(&replacement, "replacement database").expect("replacement database should exist");
        let old_snapshot = FileSnapshot::read(&database).expect("database should exist");
        let mut watch_set = SessionStoreWatchSet::default();
        let mut watcher = FakeWatcher::default();
        watch_set
            .register(&directory, &mut watcher, false, &[])
            .expect("initial targets should be registered");
        fs::remove_file(&database).expect("old database should be removed");
        fs::rename(&replacement, &database).expect("database should be recreated");
        let new_snapshot = FileSnapshot::read(&database).expect("recreated database should exist");
        let recreation_event = if report_parent_directory {
            Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
                .add_path(directory.clone())
        } else {
            Event::new(EventKind::Create(CreateKind::File)).add_path(database.clone())
        };

        let recreation_refresh =
            handle_session_store_event(&recreation_event, &directory, &mut watch_set, &mut watcher);
        let later_write_refresh = handle_session_store_event(
            &Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
                .add_path(database.clone()),
            &directory,
            &mut watch_set,
            &mut watcher,
        );

        assert_eq!(
            (
                old_snapshot.same_file(new_snapshot),
                recreation_refresh,
                later_write_refresh,
                watch_set.targets.get(&database).copied().flatten(),
                watcher.registrations,
                watcher.unregistrations,
            ),
            (
                false,
                true,
                true,
                Some(new_snapshot),
                vec![
                    (directory.clone(), RecursiveMode::NonRecursive),
                    (database.clone(), RecursiveMode::NonRecursive),
                    (database.clone(), RecursiveMode::NonRecursive),
                ],
                vec![database],
            ),
        );
    }

    #[test]
    fn direct_database_and_wal_data_events_refresh_the_store() {
        let directory = PathBuf::from("/sessions");
        let mut watch_set = SessionStoreWatchSet::default();
        let mut watcher = FakeWatcher::default();
        let cases = [SESSION_DATABASE, SESSION_WAL].map(|name| {
            Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
                .add_path(directory.join(name))
        });

        let refreshes = cases.map(|event| {
            handle_session_store_event(&event, &directory, &mut watch_set, &mut watcher)
        });

        assert_eq!(refreshes, [true, true]);
    }
}
