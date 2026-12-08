use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use anyhow::Result;
use notify::{RecursiveMode, Watcher};

use super::{ReceiptState, read_state, write_state};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TranscriptSnapshot {
    device: u64,
    inode: u64,
    length: u64,
    modified_seconds: i64,
    modified_nanoseconds: i64,
    changed_seconds: i64,
    changed_nanoseconds: i64,
}

impl TranscriptSnapshot {
    pub(super) fn read(path: &Path) -> Option<Self> {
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReceiptWatchSnapshot {
    directory: bool,
    device: u64,
    inode: u64,
}

impl ReceiptWatchSnapshot {
    fn read(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        (metadata.is_dir() || metadata.is_file()).then_some(Self {
            directory: metadata.is_dir(),
            device: metadata.dev(),
            inode: metadata.ino(),
        })
    }

    fn same_identity(self, other: Self) -> bool {
        (self.directory, self.device, self.inode) == (other.directory, other.device, other.inode)
    }
}

pub(super) trait ReceiptWatcherOps {
    fn watch_path(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()>;
    fn unwatch_path(&mut self, path: &Path) -> notify::Result<()>;
}

impl ReceiptWatcherOps for notify::RecommendedWatcher {
    fn watch_path(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        self.watch(path, mode)
    }

    fn unwatch_path(&mut self, path: &Path) -> notify::Result<()> {
        self.unwatch(path)
    }
}

#[derive(Default)]
pub(super) struct ReceiptWatchSet {
    paths: Vec<PathBuf>,
    snapshots: HashMap<PathBuf, ReceiptWatchSnapshot>,
}

pub(super) fn should_process_receipt_event(event: &notify::Result<notify::Event>) -> bool {
    match event {
        Ok(event) => !event.kind.is_access(),
        Err(_) => true,
    }
}

pub(super) fn event_forces_transcript_read(
    event: &notify::Event,
    directory: &Path,
    transcript_path: Option<&Path>,
) -> bool {
    event.paths.iter().any(|event_path| {
        event_path == &directory.join("state.json") || transcript_path == Some(event_path.as_path())
    })
}

fn receipt_watch_paths(directory: &Path, transcript_path: Option<&Path>) -> Vec<PathBuf> {
    let mut directories = Vec::new();
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut add_directory = |path: &Path| {
        if path.is_dir() && seen.insert(path.to_path_buf()) {
            directories.push(path.to_path_buf());
        }
    };
    if let Some(session_directory) = directory.parent() {
        if let Some(root) = session_directory.parent() {
            if let Some(root_parent) = root.parent() {
                add_directory(root_parent);
            }
            add_directory(root);
        }
        add_directory(session_directory);
    }
    add_directory(directory);
    if let Some(transcript_path) = transcript_path
        && let Some(parent) = transcript_path.parent()
    {
        if let Some(parent_parent) = parent.parent() {
            add_directory(parent_parent);
        }
        add_directory(parent);
    }
    directories.sort_by_key(|path| path.components().count());
    for path in [directory.join("state.json"), directory.join("pending")] {
        if path.is_file() && seen.insert(path.clone()) {
            files.push(path);
        }
    }
    if let Some(transcript_path) = transcript_path
        && transcript_path.is_file()
        && seen.insert(transcript_path.to_path_buf())
    {
        files.push(transcript_path.to_path_buf());
    }
    directories.extend(files);
    directories
}

pub(super) fn reset_receipt_directory_watches<W: ReceiptWatcherOps>(
    directory: &Path,
    transcript_path: Option<&Path>,
    watch_set: &mut ReceiptWatchSet,
    watcher: &mut W,
    event: Option<&notify::Event>,
    force_rewatch: bool,
) -> notify::Result<()> {
    let desired_paths = receipt_watch_paths(directory, transcript_path);
    let existing_paths = watch_set.paths.clone();
    for path in existing_paths {
        let previous = watch_set.snapshots.get(&path).copied();
        let current = ReceiptWatchSnapshot::read(&path);
        let force_path =
            force_rewatch || event.is_some_and(|event| is_lifecycle_event(event, &path));
        let should_rewatch = !desired_paths.contains(&path)
            || current.is_none()
            || force_path
            || !previous
                .zip(current)
                .is_some_and(|(previous, current)| previous.same_identity(current));

        if should_rewatch {
            unwatch_receipt_path(watcher, &path)?;
            watch_set.paths.retain(|watched| watched != &path);
            watch_set.snapshots.remove(&path);
        } else if let Some(current) = current {
            watch_set.snapshots.insert(path, current);
        }
    }

    for path in &desired_paths {
        if watch_set.paths.contains(path) {
            continue;
        }
        if let Some(snapshot) = watch_receipt_path(watcher, path)? {
            watch_set.snapshots.insert(path.clone(), snapshot);
            watch_set.paths.push(path.clone());
        }
    }
    let registered_paths = watch_set.paths.iter().cloned().collect::<HashSet<_>>();
    watch_set.paths = desired_paths
        .into_iter()
        .filter(|path| registered_paths.contains(path))
        .collect();
    Ok(())
}

fn watch_receipt_path<W: ReceiptWatcherOps>(
    watcher: &mut W,
    path: &Path,
) -> notify::Result<Option<ReceiptWatchSnapshot>> {
    loop {
        let Some(before) = ReceiptWatchSnapshot::read(path) else {
            if ReceiptWatchSnapshot::read(path).is_some() {
                continue;
            }
            return Ok(None);
        };
        match watcher.watch_path(path, RecursiveMode::NonRecursive) {
            Ok(()) => {}
            Err(error) if matches!(error.kind, notify::ErrorKind::PathNotFound) => {
                if ReceiptWatchSnapshot::read(path).is_some() {
                    continue;
                }
                return Ok(None);
            }
            Err(error) => return Err(error),
        }

        match ReceiptWatchSnapshot::read(path) {
            Some(after) if before.same_identity(after) => return Ok(Some(after)),
            Some(_) => unwatch_receipt_path(watcher, path)?,
            None => {
                unwatch_receipt_path(watcher, path)?;
                return Ok(None);
            }
        }
    }
}

fn unwatch_receipt_path<W: ReceiptWatcherOps>(watcher: &mut W, path: &Path) -> notify::Result<()> {
    match watcher.unwatch_path(path) {
        Ok(()) => Ok(()),
        Err(error)
            if matches!(
                error.kind,
                notify::ErrorKind::PathNotFound | notify::ErrorKind::WatchNotFound
            ) =>
        {
            Ok(())
        }
        Err(error) => Err(error),
    }
}

fn is_lifecycle_event(event: &notify::Event, path: &Path) -> bool {
    event.paths.iter().any(|event_path| event_path == path)
        && matches!(
            event.kind,
            notify::EventKind::Create(_)
                | notify::EventKind::Remove(_)
                | notify::EventKind::Modify(notify::event::ModifyKind::Name(_))
        )
}

pub(super) fn reconcile_receipt_watches_after_event<W: ReceiptWatcherOps>(
    event: &notify::Event,
    directory: &Path,
    transcript_path: Option<&Path>,
    watch_set: &mut ReceiptWatchSet,
    watcher: &mut W,
) -> notify::Result<()> {
    if event.need_rescan()
        || event.paths.iter().any(|event_path| {
            watch_set.paths.iter().any(|path| {
                path == event_path
                    || (watch_set
                        .snapshots
                        .get(path)
                        .is_some_and(|snapshot| snapshot.directory)
                        && event_path.parent().is_some_and(|parent| parent == path))
            })
        })
    {
        reset_receipt_directory_watches(
            directory,
            transcript_path,
            watch_set,
            watcher,
            Some(event),
            event.need_rescan(),
        )?;
    }
    Ok(())
}

pub(super) fn write_state_if_changed(directory: &Path, state: &ReceiptState) -> Result<bool> {
    if read_state(directory).as_ref() == Some(state) {
        return Ok(false);
    }
    write_state(directory, state)?;
    Ok(true)
}

pub(super) fn should_read_transcript(
    previous: &Option<(PathBuf, TranscriptSnapshot)>,
    path: &Path,
    current: Option<TranscriptSnapshot>,
    force_read: bool,
) -> bool {
    if force_read {
        return current.is_some();
    }
    let Some(current) = current else {
        return false;
    };
    previous
        .as_ref()
        .is_none_or(|(previous_path, previous_snapshot)| {
            previous_path != path || *previous_snapshot != current
        })
}

#[cfg(test)]
mod tests {
    use notify::event::{AccessKind, AccessMode};
    use notify::{Event, EventKind, RecursiveMode};
    use rstest::{fixture, rstest};
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::commands::agent::bg::receipt::{key_directory, write_state};

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum WatchCall {
        Watch(PathBuf, RecursiveMode),
        Unwatch(PathBuf),
    }

    #[derive(Default)]
    struct FakeWatcher {
        calls: Vec<WatchCall>,
        replace_on_watch: Option<(PathBuf, PathBuf)>,
        watch_not_found_on_unwatch: Option<PathBuf>,
    }

    impl ReceiptWatcherOps for FakeWatcher {
        fn watch_path(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
            self.calls.push(WatchCall::Watch(path.to_path_buf(), mode));
            if self
                .replace_on_watch
                .as_ref()
                .is_some_and(|(target, _)| target == path)
            {
                let (_, replacement) = self.replace_on_watch.take().unwrap();
                fs::rename(replacement, path)
                    .expect("receipt target should be replaced during watch registration");
            }
            Ok(())
        }

        fn unwatch_path(&mut self, path: &Path) -> notify::Result<()> {
            self.calls.push(WatchCall::Unwatch(path.to_path_buf()));
            if self.watch_not_found_on_unwatch.as_deref() == Some(path) {
                self.watch_not_found_on_unwatch = None;
                Err(notify::Error::watch_not_found())
            } else {
                Ok(())
            }
        }
    }

    struct ReceiptFixture {
        _temporary: tempfile::TempDir,
        root: PathBuf,
        directory: PathBuf,
        transcript: PathBuf,
    }

    #[fixture]
    fn receipt_fixture() -> ReceiptFixture {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("receipts");
        let directory = key_directory(&root, "session-fixture-a", "tool-fixture-a");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("pending"), "").unwrap();
        let transcript_directory = temporary.path().join("transcripts");
        fs::create_dir(&transcript_directory).unwrap();
        let transcript = transcript_directory.join("rollout.jsonl");
        fs::write(&transcript, "fixture transcript").unwrap();
        ReceiptFixture {
            _temporary: temporary,
            root,
            directory,
            transcript,
        }
    }

    #[rstest]
    fn watches_only_receipt_targets_and_transcript_non_recursively(
        receipt_fixture: ReceiptFixture,
    ) {
        let fixture = receipt_fixture;
        fs::write(fixture.directory.join("state.json"), "{}").unwrap();
        fs::write(fixture.directory.join(".lock"), "").unwrap();
        let mut watch_set = ReceiptWatchSet::default();
        let mut watcher = FakeWatcher::default();

        reset_receipt_directory_watches(
            &fixture.directory,
            Some(&fixture.transcript),
            &mut watch_set,
            &mut watcher,
            None,
            false,
        )
        .unwrap();

        let expected_paths = vec![
            fixture._temporary.path().to_path_buf(),
            fixture.root.clone(),
            fixture.transcript.parent().unwrap().to_path_buf(),
            fixture.directory.parent().unwrap().to_path_buf(),
            fixture.directory.clone(),
            fixture.directory.join("state.json"),
            fixture.directory.join("pending"),
            fixture.transcript.clone(),
        ];
        assert_eq!(
            (watch_set.paths, watcher.calls),
            (
                expected_paths.clone(),
                expected_paths
                    .into_iter()
                    .map(|path| WatchCall::Watch(path, RecursiveMode::NonRecursive))
                    .collect::<Vec<_>>(),
            ),
        );
    }

    #[rstest]
    fn recreated_receipt_files_are_registered_after_parent_directory_events(
        receipt_fixture: ReceiptFixture,
    ) {
        let fixture = receipt_fixture;
        let state_path = fixture.directory.join("state.json");
        let replacement_path = fixture.directory.join("replacement.json");
        fs::write(&state_path, "initial state").unwrap();
        fs::write(&replacement_path, "recreated state").unwrap();
        let mut watch_set = ReceiptWatchSet::default();
        let mut watcher = FakeWatcher::default();
        reset_receipt_directory_watches(
            &fixture.directory,
            Some(&fixture.transcript),
            &mut watch_set,
            &mut watcher,
            None,
            false,
        )
        .unwrap();
        watcher.watch_not_found_on_unwatch = Some(state_path.clone());
        fs::remove_file(&state_path).unwrap();
        fs::rename(&replacement_path, &state_path).unwrap();
        let parent_event = Event::new(EventKind::Modify(notify::event::ModifyKind::Data(
            notify::event::DataChange::Any,
        )))
        .add_path(fixture.directory.clone());

        reconcile_receipt_watches_after_event(
            &parent_event,
            &fixture.directory,
            Some(&fixture.transcript),
            &mut watch_set,
            &mut watcher,
        )
        .unwrap();

        assert_eq!(
            (watch_set.paths, watcher.calls),
            (
                vec![
                    fixture._temporary.path().to_path_buf(),
                    fixture.root.clone(),
                    fixture.transcript.parent().unwrap().to_path_buf(),
                    fixture.directory.parent().unwrap().to_path_buf(),
                    fixture.directory.clone(),
                    state_path.clone(),
                    fixture.directory.join("pending"),
                    fixture.transcript.clone(),
                ],
                vec![
                    WatchCall::Watch(
                        fixture._temporary.path().to_path_buf(),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(fixture.root.clone(), RecursiveMode::NonRecursive),
                    WatchCall::Watch(
                        fixture.transcript.parent().unwrap().to_path_buf(),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(
                        fixture.directory.parent().unwrap().to_path_buf(),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(fixture.directory.clone(), RecursiveMode::NonRecursive),
                    WatchCall::Watch(state_path.clone(), RecursiveMode::NonRecursive),
                    WatchCall::Watch(
                        fixture.directory.join("pending"),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(fixture.transcript.clone(), RecursiveMode::NonRecursive,),
                    WatchCall::Unwatch(state_path.clone()),
                    WatchCall::Watch(state_path, RecursiveMode::NonRecursive),
                ],
            ),
        );
    }

    #[rstest]
    #[case::kqueue_parent_path(true)]
    #[case::inotify_child_path(false)]
    fn registers_receipt_state_created_after_watching(
        #[case] report_parent_directory: bool,
        receipt_fixture: ReceiptFixture,
    ) {
        let state_path = receipt_fixture.directory.join("state.json");
        let mut watch_set = ReceiptWatchSet::default();
        let mut watcher = FakeWatcher::default();
        reset_receipt_directory_watches(
            &receipt_fixture.directory,
            Some(&receipt_fixture.transcript),
            &mut watch_set,
            &mut watcher,
            None,
            false,
        )
        .unwrap();
        fs::write(&state_path, "created after watcher setup").unwrap();
        let event_path = if report_parent_directory {
            receipt_fixture.directory.clone()
        } else {
            state_path.clone()
        };
        let event = Event::new(EventKind::Modify(notify::event::ModifyKind::Data(
            notify::event::DataChange::Any,
        )))
        .add_path(event_path);

        reconcile_receipt_watches_after_event(
            &event,
            &receipt_fixture.directory,
            Some(&receipt_fixture.transcript),
            &mut watch_set,
            &mut watcher,
        )
        .unwrap();

        assert_eq!(
            (watch_set.paths, watcher.calls),
            (
                vec![
                    receipt_fixture._temporary.path().to_path_buf(),
                    receipt_fixture.root.clone(),
                    receipt_fixture.transcript.parent().unwrap().to_path_buf(),
                    receipt_fixture.directory.parent().unwrap().to_path_buf(),
                    receipt_fixture.directory.clone(),
                    state_path.clone(),
                    receipt_fixture.directory.join("pending"),
                    receipt_fixture.transcript.clone(),
                ],
                vec![
                    WatchCall::Watch(
                        receipt_fixture._temporary.path().to_path_buf(),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(receipt_fixture.root, RecursiveMode::NonRecursive,),
                    WatchCall::Watch(
                        receipt_fixture.transcript.parent().unwrap().to_path_buf(),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(
                        receipt_fixture.directory.parent().unwrap().to_path_buf(),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(
                        receipt_fixture.directory.clone(),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(
                        receipt_fixture.directory.join("pending"),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(
                        receipt_fixture.transcript.clone(),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(state_path, RecursiveMode::NonRecursive),
                ],
            ),
        );
    }

    #[rstest]
    fn registers_a_transcript_created_after_watching_its_parent_directory(
        receipt_fixture: ReceiptFixture,
    ) {
        let fixture = receipt_fixture;
        fs::remove_file(&fixture.transcript).unwrap();
        let mut watch_set = ReceiptWatchSet::default();
        let mut watcher = FakeWatcher::default();
        reset_receipt_directory_watches(
            &fixture.directory,
            Some(&fixture.transcript),
            &mut watch_set,
            &mut watcher,
            None,
            false,
        )
        .unwrap();
        watcher.calls.clear();
        fs::write(
            &fixture.transcript,
            "transcript created after watcher setup",
        )
        .unwrap();
        let parent_event = Event::new(EventKind::Modify(notify::event::ModifyKind::Data(
            notify::event::DataChange::Any,
        )))
        .add_path(fixture.transcript.parent().unwrap().to_path_buf());

        reconcile_receipt_watches_after_event(
            &parent_event,
            &fixture.directory,
            Some(&fixture.transcript),
            &mut watch_set,
            &mut watcher,
        )
        .unwrap();

        assert_eq!(
            (
                watch_set.snapshots.get(&fixture.transcript).copied(),
                watcher.calls,
            ),
            (
                ReceiptWatchSnapshot::read(&fixture.transcript),
                vec![WatchCall::Watch(
                    fixture.transcript,
                    RecursiveMode::NonRecursive,
                )],
            ),
        );
    }

    #[rstest]
    fn replacement_during_watch_registration_retries_the_current_inode(
        receipt_fixture: ReceiptFixture,
    ) {
        let fixture = receipt_fixture;
        let replacement = fixture.transcript.with_file_name("replacement.jsonl");
        fs::write(&replacement, "replaced transcript").unwrap();
        let mut watch_set = ReceiptWatchSet::default();
        let mut watcher = FakeWatcher {
            replace_on_watch: Some((fixture.transcript.clone(), replacement)),
            ..FakeWatcher::default()
        };

        reset_receipt_directory_watches(
            &fixture.directory,
            Some(&fixture.transcript),
            &mut watch_set,
            &mut watcher,
            None,
            false,
        )
        .unwrap();

        let current = ReceiptWatchSnapshot::read(&fixture.transcript).unwrap();
        let expected_paths = vec![
            fixture._temporary.path().to_path_buf(),
            fixture.root.clone(),
            fixture.transcript.parent().unwrap().to_path_buf(),
            fixture.directory.parent().unwrap().to_path_buf(),
            fixture.directory.clone(),
            fixture.directory.join("pending"),
            fixture.transcript.clone(),
        ];
        assert_eq!(
            (
                watch_set.paths,
                watch_set.snapshots.get(&fixture.transcript).copied(),
                watcher.calls,
            ),
            (
                expected_paths,
                Some(current),
                vec![
                    WatchCall::Watch(
                        fixture._temporary.path().to_path_buf(),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(fixture.root, RecursiveMode::NonRecursive),
                    WatchCall::Watch(
                        fixture.transcript.parent().unwrap().to_path_buf(),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(
                        fixture.directory.parent().unwrap().to_path_buf(),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(fixture.directory, RecursiveMode::NonRecursive),
                    WatchCall::Watch(
                        fixture.directory.join("pending"),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(fixture.transcript.clone(), RecursiveMode::NonRecursive,),
                    WatchCall::Unwatch(fixture.transcript.clone()),
                    WatchCall::Watch(fixture.transcript, RecursiveMode::NonRecursive),
                ],
            ),
        );
    }

    #[rstest]
    #[case::state_json("state", true)]
    #[case::transcript("transcript", true)]
    #[case::unrelated_path("unrelated", false)]
    fn event_forces_a_transcript_read_only_for_receipt_targets(
        #[case] target: &str,
        #[case] expected: bool,
        receipt_fixture: ReceiptFixture,
    ) {
        let fixture = receipt_fixture;
        let path = match target {
            "state" => fixture.directory.join("state.json"),
            "transcript" => fixture.transcript.clone(),
            "unrelated" => fixture.directory.join("notes.txt"),
            _ => unreachable!("case target must be recognized"),
        };
        let event = Event::new(EventKind::Modify(notify::event::ModifyKind::Data(
            notify::event::DataChange::Any,
        )))
        .add_path(path);

        assert_eq!(
            event_forces_transcript_read(&event, &fixture.directory, Some(&fixture.transcript),),
            expected,
        );
    }

    #[rstest]
    #[case::open(AccessKind::Open(AccessMode::Read))]
    #[case::close(AccessKind::Close(AccessMode::Read))]
    fn receipt_access_events_are_discarded_before_reentering_the_wait_loop(
        #[case] access_kind: AccessKind,
    ) {
        let event = Ok(Event::new(EventKind::Access(access_kind)));

        assert!(!should_process_receipt_event(&event));
    }

    #[rstest]
    fn unchanged_receipt_state_is_not_rewritten_after_its_own_watcher_event(
        receipt_fixture: ReceiptFixture,
    ) {
        let fixture = receipt_fixture;
        let state = ReceiptState::Deferred {
            transcript_path: fixture.transcript.clone(),
            turn_id: "turn-fixture-a".to_owned(),
            transcript_size: None,
        };
        let updated_state = ReceiptState::Deferred {
            transcript_path: fixture.transcript.clone(),
            turn_id: "turn-fixture-a".to_owned(),
            transcript_size: Some(18),
        };
        write_state(&fixture.directory, &state).unwrap();
        let before = fs::read(fixture.directory.join("state.json")).unwrap();
        let transcript_snapshot = TranscriptSnapshot::read(&fixture.transcript).unwrap();
        let mut watch_set = ReceiptWatchSet::default();
        let mut watcher = FakeWatcher::default();
        reset_receipt_directory_watches(
            &fixture.directory,
            Some(&fixture.transcript),
            &mut watch_set,
            &mut watcher,
            None,
            false,
        )
        .unwrap();
        let initial_calls = watcher.calls.clone();
        let first_write = write_state_if_changed(&fixture.directory, &updated_state).unwrap();
        let after_first_write = fs::read(fixture.directory.join("state.json")).unwrap();
        let state_event = Event::new(EventKind::Modify(notify::event::ModifyKind::Data(
            notify::event::DataChange::Any,
        )))
        .add_path(fixture.directory.join("state.json"));
        let force_read = event_forces_transcript_read(
            &state_event,
            &fixture.directory,
            Some(&fixture.transcript),
        );
        let forced_read = should_read_transcript(
            &Some((fixture.transcript.clone(), transcript_snapshot)),
            &fixture.transcript,
            Some(transcript_snapshot),
            force_read,
        );
        reconcile_receipt_watches_after_event(
            &state_event,
            &fixture.directory,
            Some(&fixture.transcript),
            &mut watch_set,
            &mut watcher,
        )
        .unwrap();
        let second_write = write_state_if_changed(&fixture.directory, &updated_state).unwrap();
        let after = fs::read(fixture.directory.join("state.json")).unwrap();

        assert_eq!(
            (
                first_write,
                forced_read,
                second_write,
                watcher.calls,
                before != after_first_write,
                after_first_write == after,
            ),
            (true, true, false, initial_calls, true, true),
        );
    }

    #[test]
    fn same_size_transcript_replacement_is_read_again_by_inode() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("rollout.jsonl");
        let replacement = temporary.path().join("replacement.jsonl");
        fs::write(&path, "pending").unwrap();
        let previous_snapshot = TranscriptSnapshot::read(&path).unwrap();
        let previous = Some((path.clone(), previous_snapshot));
        fs::write(&replacement, "changed").unwrap();
        fs::rename(&replacement, &path).unwrap();
        let current_snapshot = TranscriptSnapshot::read(&path).unwrap();

        assert_eq!(
            (
                previous_snapshot.length,
                current_snapshot.length,
                previous_snapshot.inode == current_snapshot.inode,
                should_read_transcript(&previous, &path, Some(current_snapshot), false),
            ),
            (7, 7, false, true),
        );
    }
}
