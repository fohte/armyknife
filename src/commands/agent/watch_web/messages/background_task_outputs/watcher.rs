use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;

type OutputEventCallback = Box<dyn FnMut(notify::Result<notify::Event>) + Send + 'static>;

trait OutputWatcher: Send {
    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()>;
    fn unwatch(&mut self, path: &Path) -> notify::Result<()>;
}

impl OutputWatcher for RecommendedWatcher {
    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        Watcher::watch(self, path, mode)
    }

    fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        Watcher::unwatch(self, path)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct OutputFileSnapshot {
    device: u64,
    inode: u64,
    length: u64,
    modified_seconds: i64,
    modified_nanoseconds: i64,
    changed_seconds: i64,
    changed_nanoseconds: i64,
}

impl OutputFileSnapshot {
    fn read(path: &Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;

        let metadata = fs::symlink_metadata(path).ok()?;
        (metadata.is_file() && !metadata.file_type().is_symlink()).then_some(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            length: metadata.len(),
            modified_seconds: metadata.mtime(),
            modified_nanoseconds: metadata.mtime_nsec(),
            changed_seconds: metadata.ctime(),
            changed_nanoseconds: metadata.ctime_nsec(),
        })
    }

    fn same_file(self, other: Self) -> bool {
        (self.device, self.inode) == (other.device, other.inode)
    }
}

fn rewatch_output_file<W: OutputWatcher>(
    watcher: &mut W,
    path: &Path,
    previous: &mut Option<Option<OutputFileSnapshot>>,
    force_rewatch: bool,
) -> notify::Result<bool> {
    let known = previous.is_some();
    let mut changed_during_registration = false;
    let mut force_rewatch = force_rewatch;
    loop {
        let previous_snapshot = (*previous).flatten();
        let Some(before) = OutputFileSnapshot::read(path) else {
            if previous_snapshot.is_some() {
                unwatch_output_file(watcher, path)?;
                *previous = Some(None);
            }
            if OutputFileSnapshot::read(path).is_some() {
                changed_during_registration = true;
                force_rewatch = true;
                continue;
            }
            *previous = Some(None);
            return Ok(known && previous_snapshot.is_some() || changed_during_registration);
        };

        let same_identity = previous_snapshot.is_some_and(|previous| previous.same_file(before));
        let should_watch = force_rewatch || !known || !same_identity;
        if should_watch && previous_snapshot.is_some() {
            unwatch_output_file(watcher, path)?;
            *previous = Some(None);
        }
        if should_watch {
            match watcher.watch(path, RecursiveMode::NonRecursive) {
                Ok(()) => {}
                Err(error) if matches!(error.kind, notify::ErrorKind::PathNotFound) => {
                    changed_during_registration = true;
                    force_rewatch = true;
                    continue;
                }
                Err(error) => return Err(error),
            }
        }

        let after = OutputFileSnapshot::read(path);
        match after {
            Some(after) if before.same_file(after) => {
                let changed = (known && previous_snapshot != Some(after))
                    || before != after
                    || changed_during_registration;
                *previous = Some(Some(after));
                return Ok(changed);
            }
            Some(_) => {
                changed_during_registration = true;
                unwatch_output_file(watcher, path)?;
                *previous = Some(None);
                force_rewatch = true;
            }
            None => {
                changed_during_registration = true;
                unwatch_output_file(watcher, path)?;
                *previous = Some(None);
                return Ok(true);
            }
        }
    }
}

fn unwatch_output_file<W: OutputWatcher>(watcher: &mut W, path: &Path) -> notify::Result<()> {
    match watcher.unwatch(path) {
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

pub(super) fn watch_output_events(
    path: PathBuf,
) -> Result<impl futures_util::Stream<Item = notify::Result<notify::Event>> + Send> {
    watch_output_events_with(path, move |callback| {
        let watcher: RecommendedWatcher = notify::recommended_watcher(callback)?;
        Ok(watcher)
    })
}

fn watch_output_events_with<W>(
    path: PathBuf,
    register: impl FnOnce(OutputEventCallback) -> Result<W> + Send + 'static,
) -> Result<impl futures_util::Stream<Item = notify::Result<notify::Event>> + Send>
where
    W: OutputWatcher + 'static,
{
    use futures_util::stream;

    let watched_path = canonical_output_path(&path)?;
    let parent = watched_path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("background task output path has no parent"))?
        .to_path_buf();
    let (sender, receiver) = mpsc::channel(1);
    let callback_path = watched_path.clone();
    let callback_parent = parent.clone();
    let callback: OutputEventCallback = Box::new(move |event| {
        forward_matching_output_event(&sender, &callback_path, &callback_parent, event);
    });
    let mut watcher = register(callback)?;
    // kqueue reports child creation or replacement on the directory. File writes need a per-file
    // watch bound to the current inode.
    watcher.watch(&parent, RecursiveMode::NonRecursive)?;
    let mut target_snapshot = None;
    rewatch_output_file(&mut watcher, &watched_path, &mut target_snapshot, false)?;

    Ok(stream::unfold(
        (receiver, watcher, watched_path, parent, target_snapshot),
        |(mut receiver, mut watcher, watched_path, parent, mut target_snapshot)| async move {
            loop {
                let event = receiver.recv().await?;
                let parent_event = event
                    .as_ref()
                    .is_ok_and(|event| is_output_parent_event(event, &parent));
                let direct_target_event = event.as_ref().is_ok_and(|event| {
                    event
                        .paths
                        .iter()
                        .any(|event_path| event_path == &watched_path)
                });
                if parent_event {
                    match rewatch_output_file(
                        &mut watcher,
                        &watched_path,
                        &mut target_snapshot,
                        false,
                    ) {
                        Ok(true) => {
                            return Some((
                                event,
                                (receiver, watcher, watched_path, parent, target_snapshot),
                            ));
                        }
                        Ok(false) if !direct_target_event => continue,
                        Ok(false) => {}
                        Err(error) => {
                            tracing::warn!(%error, path = %watched_path.display(), "failed to refresh background task output watch");
                            return Some((
                                Err(error),
                                (receiver, watcher, watched_path, parent, target_snapshot),
                            ));
                        }
                    }
                }

                if direct_target_event {
                    let force_rewatch = event.as_ref().is_ok_and(is_output_file_lifecycle_event);
                    if let Err(error) = rewatch_output_file(
                        &mut watcher,
                        &watched_path,
                        &mut target_snapshot,
                        force_rewatch,
                    ) {
                        tracing::warn!(%error, path = %watched_path.display(), "failed to refresh background task output watch");
                        return Some((
                            Err(error),
                            (receiver, watcher, watched_path, parent, target_snapshot),
                        ));
                    }
                    return Some((
                        event,
                        (receiver, watcher, watched_path, parent, target_snapshot),
                    ));
                }

                if event.is_err() {
                    return Some((
                        event,
                        (receiver, watcher, watched_path, parent, target_snapshot),
                    ));
                }
            }
        },
    ))
}

fn forward_matching_output_event(
    sender: &mpsc::Sender<notify::Result<notify::Event>>,
    watched_path: &Path,
    parent: &Path,
    event: notify::Result<notify::Event>,
) {
    match &event {
        Ok(event) if event.kind.is_access() => return,
        Ok(event)
            if !event
                .paths
                .iter()
                .any(|event_path| event_path == watched_path)
                && !is_output_parent_event(event, parent) =>
        {
            return;
        }
        Err(error) => {
            tracing::warn!(%error, path = %watched_path.display(), "background task output watcher failed");
        }
        _ => {}
    }

    // Dropping events is safe only because the consumer compares the target's current metadata,
    // not just the queued event.
    let _ = sender.try_send(event);
}

fn is_output_parent_event(event: &notify::Event, parent: &Path) -> bool {
    event.paths.iter().any(|event_path| event_path == parent)
        && matches!(
            event.kind,
            notify::EventKind::Modify(
                notify::event::ModifyKind::Data(_) | notify::event::ModifyKind::Any
            )
        )
}

fn is_output_file_lifecycle_event(event: &notify::Event) -> bool {
    matches!(
        event.kind,
        notify::EventKind::Create(notify::event::CreateKind::Any | notify::event::CreateKind::File)
            | notify::EventKind::Remove(
                notify::event::RemoveKind::Any | notify::event::RemoveKind::File
            )
            | notify::EventKind::Modify(notify::event::ModifyKind::Name(_))
    )
}

fn canonical_output_path(path: &Path) -> Result<PathBuf> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("background task output path has no parent"))?;
    let file_name = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("background task output path has no file name"))?;
    let canonical_parent = fs::canonicalize(parent)?;
    let canonical_path = canonical_parent.join(file_name);

    match fs::symlink_metadata(&canonical_path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(anyhow::anyhow!("background task output path is a symlink"))
        }
        Ok(metadata) if metadata.is_file() => Ok(fs::canonicalize(canonical_path)?),
        Ok(_) => Err(anyhow::anyhow!("background task output path is not a file")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(canonical_path),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use futures_util::StreamExt;
    use notify::event::{AccessKind, AccessMode, ModifyKind};
    use notify::{Event, EventKind, RecursiveMode};
    use rstest::{fixture, rstest};

    use super::*;
    use crate::commands::agent::watch_web::messages::background_task_outputs::output_updates;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum WatchCall {
        Watch(PathBuf, RecursiveMode),
        Unwatch(PathBuf),
    }

    #[derive(Default)]
    struct FakeWatcher {
        calls: Arc<Mutex<Vec<WatchCall>>>,
        replace_on_watch: Option<(PathBuf, PathBuf)>,
        watch_not_found_on_unwatch: Option<PathBuf>,
        fail_watch_once: Option<PathBuf>,
    }

    impl OutputWatcher for FakeWatcher {
        fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
            self.calls
                .lock()
                .unwrap()
                .push(WatchCall::Watch(path.to_path_buf(), mode));
            if self.fail_watch_once.as_deref() == Some(path) {
                self.fail_watch_once = None;
                return Err(notify::Error::generic("fixture watch error"));
            }
            if self
                .replace_on_watch
                .as_ref()
                .is_some_and(|(target, _)| target == path)
            {
                let (_, replacement) = self.replace_on_watch.take().unwrap();
                fs::rename(replacement, path)
                    .expect("output should be replaced during watch registration");
            }
            Ok(())
        }

        fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
            self.calls
                .lock()
                .unwrap()
                .push(WatchCall::Unwatch(path.to_path_buf()));
            if self.watch_not_found_on_unwatch.as_deref() == Some(path) {
                self.watch_not_found_on_unwatch = None;
                Err(notify::Error::watch_not_found())
            } else {
                Ok(())
            }
        }
    }

    struct OutputFile {
        _directory: tempfile::TempDir,
        path: PathBuf,
    }

    #[fixture]
    fn output_file() -> OutputFile {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("output.log");
        fs::write(&path, "initial output").unwrap();
        OutputFile {
            _directory: directory,
            path,
        }
    }

    #[rstest]
    #[tokio::test]
    async fn output_watch_filters_unrelated_paths_and_forwards_target_data_changes(
        output_file: OutputFile,
    ) {
        let output_path = canonical_output_path(&output_file.path).unwrap();
        let callback = Arc::new(Mutex::new(None));
        let registered_callback = Arc::clone(&callback);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let registered_calls = Arc::clone(&calls);
        let events = watch_output_events_with(output_path.clone(), move |handler| {
            *registered_callback.lock().unwrap() = Some(handler);
            Ok(FakeWatcher {
                calls: registered_calls,
                ..FakeWatcher::default()
            })
        })
        .unwrap();
        let mut outputs = Box::pin(output_updates(output_path.clone(), events.map(|_| ())));
        let initial_output = outputs.next().await.unwrap();

        fs::write(&output_path, "updated output").unwrap();
        let mut callback = callback.lock().unwrap().take().unwrap();
        callback(Ok(
            Event::new(EventKind::Any).add_path(output_path.with_file_name("other.output"))
        ));
        callback(Ok(Event::new(EventKind::Modify(ModifyKind::Data(
            notify::event::DataChange::Any,
        )))
        .add_path(output_path.clone())));
        let updated_output = outputs.next().await.unwrap();

        assert_eq!(
            (
                initial_output,
                updated_output,
                calls.lock().unwrap().clone(),
            ),
            (
                "initial output".to_owned(),
                "updated output".to_owned(),
                vec![
                    WatchCall::Watch(
                        output_path.parent().unwrap().to_path_buf(),
                        RecursiveMode::NonRecursive,
                    ),
                    WatchCall::Watch(output_path, RecursiveMode::NonRecursive),
                ],
            ),
        );
    }

    #[tokio::test]
    async fn missing_output_is_registered_after_a_parent_path_event() {
        let directory = tempfile::tempdir().unwrap();
        let output_path = directory.path().join("output.log");
        let expected_parent = fs::canonicalize(directory.path()).unwrap();
        let callback = Arc::new(Mutex::new(None));
        let registered_callback = Arc::clone(&callback);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let registered_calls = Arc::clone(&calls);
        let events = watch_output_events_with(output_path.clone(), move |handler| {
            *registered_callback.lock().unwrap() = Some(handler);
            Ok(FakeWatcher {
                calls: registered_calls,
                ..FakeWatcher::default()
            })
        })
        .unwrap();
        let mut events = Box::pin(events);
        let created = Event::new(EventKind::Modify(ModifyKind::Data(
            notify::event::DataChange::Any,
        )))
        .add_path(expected_parent.clone());
        let written = Event::new(EventKind::Modify(ModifyKind::Data(
            notify::event::DataChange::Any,
        )))
        .add_path(output_path.clone());
        fs::write(&output_path, "fixture output").unwrap();
        let mut callback = callback.lock().unwrap().take().unwrap();
        callback(Ok(created.clone()));
        let received_create = events.next().await.unwrap().unwrap();
        callback(Ok(written.clone()));
        let received_write = events.next().await.unwrap().unwrap();

        assert_eq!(
            (
                received_create,
                received_write,
                calls.lock().unwrap().clone(),
            ),
            (
                created,
                written,
                vec![
                    WatchCall::Watch(expected_parent, RecursiveMode::NonRecursive),
                    WatchCall::Watch(output_path, RecursiveMode::NonRecursive),
                ],
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn recreated_output_keeps_forwarding_later_writes_after_parent_events(
        output_file: OutputFile,
    ) {
        let output_path = canonical_output_path(&output_file.path).unwrap();
        let parent = fs::canonicalize(output_path.parent().unwrap()).unwrap();
        let replacement_path = output_path.with_file_name("replacement.log");
        let callback = Arc::new(Mutex::new(None));
        let registered_callback = Arc::clone(&callback);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let registered_calls = Arc::clone(&calls);
        let events = watch_output_events_with(output_path.clone(), move |handler| {
            *registered_callback.lock().unwrap() = Some(handler);
            Ok(FakeWatcher {
                calls: registered_calls,
                ..FakeWatcher::default()
            })
        })
        .unwrap();
        let mut outputs = Box::pin(output_updates(output_path.clone(), events.map(|_| ())));
        let initial_output = outputs.next().await.unwrap();
        fs::write(&replacement_path, "replacement output").unwrap();
        fs::rename(&replacement_path, &output_path).unwrap();
        let mut callback = callback.lock().unwrap().take().unwrap();
        callback(Ok(Event::new(EventKind::Modify(ModifyKind::Data(
            notify::event::DataChange::Any,
        )))
        .add_path(parent.clone())));
        let recreated_output = outputs.next().await.unwrap();
        fs::write(&output_path, "replacement output with later write").unwrap();
        callback(Ok(Event::new(EventKind::Modify(ModifyKind::Data(
            notify::event::DataChange::Any,
        )))
        .add_path(output_path.clone())));
        let later_output = outputs.next().await.unwrap();

        assert_eq!(
            (
                initial_output,
                recreated_output,
                later_output,
                calls.lock().unwrap().clone(),
            ),
            (
                "initial output".to_owned(),
                "replacement output".to_owned(),
                "replacement output with later write".to_owned(),
                vec![
                    WatchCall::Watch(parent, RecursiveMode::NonRecursive),
                    WatchCall::Watch(output_path.clone(), RecursiveMode::NonRecursive),
                    WatchCall::Unwatch(output_path.clone()),
                    WatchCall::Watch(output_path, RecursiveMode::NonRecursive),
                ],
            ),
        );
    }

    #[rstest]
    fn unrelated_parent_changes_keep_the_target_watch_without_triggering_a_refresh(
        output_file: OutputFile,
    ) {
        let path = output_file.path;
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut watcher = FakeWatcher {
            calls: Arc::clone(&calls),
            ..FakeWatcher::default()
        };
        let mut snapshot = None;
        let initial_change =
            rewatch_output_file(&mut watcher, &path, &mut snapshot, false).unwrap();
        let unrelated_change =
            rewatch_output_file(&mut watcher, &path, &mut snapshot, false).unwrap();

        assert_eq!(
            (
                initial_change,
                unrelated_change,
                calls.lock().unwrap().clone(),
            ),
            (
                false,
                false,
                vec![WatchCall::Watch(path, RecursiveMode::NonRecursive)],
            ),
        );
    }

    #[test]
    fn replacement_rearms_the_new_inode_and_requests_one_refresh() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("output.log");
        let replacement = directory.path().join("replacement.log");
        fs::write(&path, "old output").unwrap();
        let old_snapshot = OutputFileSnapshot::read(&path).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut watcher = FakeWatcher {
            calls: Arc::clone(&calls),
            ..FakeWatcher::default()
        };
        let mut snapshot = None;
        rewatch_output_file(&mut watcher, &path, &mut snapshot, false).unwrap();
        fs::write(&replacement, "new output").unwrap();
        fs::rename(&replacement, &path).unwrap();
        let replacement_snapshot = OutputFileSnapshot::read(&path).unwrap();
        watcher.watch_not_found_on_unwatch = Some(path.clone());

        let changed = rewatch_output_file(&mut watcher, &path, &mut snapshot, true).unwrap();

        assert_eq!(
            (
                old_snapshot.same_file(replacement_snapshot),
                changed,
                calls.lock().unwrap().clone(),
            ),
            (
                false,
                true,
                vec![
                    WatchCall::Watch(path.clone(), RecursiveMode::NonRecursive),
                    WatchCall::Unwatch(path.clone()),
                    WatchCall::Watch(path, RecursiveMode::NonRecursive),
                ],
            ),
        );
    }

    #[test]
    fn failed_replacement_registration_can_be_retried_without_the_old_watch() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("output.log");
        let replacement = directory.path().join("replacement.log");
        fs::write(&path, "old output").unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut watcher = FakeWatcher {
            calls: Arc::clone(&calls),
            ..FakeWatcher::default()
        };
        let mut snapshot = None;
        rewatch_output_file(&mut watcher, &path, &mut snapshot, false).unwrap();
        fs::write(&replacement, "new output").unwrap();
        fs::rename(&replacement, &path).unwrap();
        watcher.watch_not_found_on_unwatch = Some(path.clone());
        watcher.fail_watch_once = Some(path.clone());

        let failed = rewatch_output_file(&mut watcher, &path, &mut snapshot, true).is_err();
        let state_after_failure = snapshot;
        let retried = rewatch_output_file(&mut watcher, &path, &mut snapshot, false).unwrap();

        assert_eq!(
            (
                failed,
                state_after_failure,
                retried,
                snapshot.flatten(),
                OutputFileSnapshot::read(&path),
                calls.lock().unwrap().clone(),
            ),
            (
                true,
                Some(None),
                true,
                OutputFileSnapshot::read(&path),
                OutputFileSnapshot::read(&path),
                vec![
                    WatchCall::Watch(path.clone(), RecursiveMode::NonRecursive),
                    WatchCall::Unwatch(path.clone()),
                    WatchCall::Watch(path.clone(), RecursiveMode::NonRecursive),
                    WatchCall::Watch(path, RecursiveMode::NonRecursive),
                ],
            ),
        );
    }

    #[test]
    fn replacement_during_watch_registration_retries_the_current_inode() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("output.log");
        let replacement = directory.path().join("replacement.log");
        fs::write(&path, "old output").unwrap();
        fs::write(&replacement, "new output").unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut watcher = FakeWatcher {
            calls: Arc::clone(&calls),
            replace_on_watch: Some((path.clone(), replacement)),
            ..FakeWatcher::default()
        };
        let mut snapshot = None;

        let changed = rewatch_output_file(&mut watcher, &path, &mut snapshot, false).unwrap();

        assert_eq!(
            (
                changed,
                snapshot
                    .flatten()
                    .unwrap()
                    .same_file(OutputFileSnapshot::read(&path).unwrap()),
                calls.lock().unwrap().clone(),
            ),
            (
                true,
                true,
                vec![
                    WatchCall::Watch(path.clone(), RecursiveMode::NonRecursive),
                    WatchCall::Unwatch(path.clone()),
                    WatchCall::Watch(path, RecursiveMode::NonRecursive),
                ],
            ),
        );
    }

    #[rstest]
    #[case::open(AccessKind::Open(AccessMode::Read))]
    #[case::close(AccessKind::Close(AccessMode::Read))]
    fn output_access_events_do_not_trigger_rereads(
        #[case] access_kind: AccessKind,
        output_file: OutputFile,
    ) {
        let watched_path = output_file.path;
        let parent = watched_path.parent().unwrap().to_path_buf();
        let (sender, mut receiver) = mpsc::channel(1);

        forward_matching_output_event(
            &sender,
            &watched_path,
            &parent,
            Ok(Event::new(EventKind::Access(access_kind)).add_path(watched_path.clone())),
        );
        let access_was_forwarded = receiver.try_recv().is_ok();
        let modification = EventKind::Modify(ModifyKind::Any);
        forward_matching_output_event(
            &sender,
            &watched_path,
            &parent,
            Ok(Event::new(modification).add_path(watched_path.clone())),
        );
        let forwarded_modification = receiver
            .try_recv()
            .ok()
            .and_then(std::result::Result::ok)
            .map(|event| (event.kind, event.paths));

        assert_eq!(
            (access_was_forwarded, forwarded_modification),
            (false, Some((modification, vec![watched_path]))),
        );
    }

    #[cfg(unix)]
    #[test]
    fn output_watcher_rejects_symlink_targets_before_registration() {
        let directory = tempfile::tempdir().unwrap();
        let target_path = directory.path().join("target.output");
        let output_path = directory.path().join("current.output");
        fs::write(&target_path, "fixture output").unwrap();
        std::os::unix::fs::symlink(&target_path, &output_path).unwrap();

        let error = watch_output_events_with(output_path, |_| Ok(FakeWatcher::default()))
            .err()
            .map(|error| error.to_string());

        assert_eq!(
            error,
            Some("background task output path is a symlink".to_owned()),
        );
    }

    #[cfg(unix)]
    #[test]
    fn output_path_is_canonicalized_through_symlinked_parent_directories() {
        let directory = tempfile::tempdir().unwrap();
        let actual_directory = directory.path().join("actual");
        let alias_directory = directory.path().join("alias");
        fs::create_dir(&actual_directory).unwrap();
        std::os::unix::fs::symlink(&actual_directory, &alias_directory).unwrap();
        let actual_path = actual_directory.join("output.log");
        let aliased_path = alias_directory.join("output.log");
        fs::write(&actual_path, "fixture output").unwrap();

        assert_eq!(
            canonical_output_path(&aliased_path).unwrap(),
            fs::canonicalize(&actual_path).unwrap(),
        );
    }
}
