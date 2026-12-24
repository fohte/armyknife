use std::future::{self, Future};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::SystemTime;

use anyhow::Result;
use axum::http::header::{CACHE_CONTROL, HeaderValue, X_CONTENT_TYPE_OPTIONS};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use futures_util::stream::Stream;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::{mpsc, watch};

use crate::shared::file_watch::register_files_and_directories;

pub(super) type FileEventCallback = Box<dyn FnMut(notify::Result<notify::Event>) + Send + 'static>;
pub(super) type FileEventStream = Pin<Box<dyn Stream<Item = notify::Result<notify::Event>> + Send>>;

pub(super) trait FileEventWatcher: Send {
    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()>;
}

impl FileEventWatcher for RecommendedWatcher {
    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        Watcher::watch(self, path, mode)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileSnapshot {
    device: u64,
    inode: u64,
    length: u64,
    modified: SystemTime,
}

impl FileSnapshot {
    fn read(path: &Path) -> Option<Self> {
        let metadata = std::fs::symlink_metadata(path).ok()?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return None;
        }
        Some(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            length: metadata.len(),
            modified: metadata.modified().ok()?,
        })
    }
}

pub(super) fn watch_file_events(
    path: PathBuf,
) -> Result<impl Stream<Item = notify::Result<notify::Event>> + Send> {
    watch_file_events_with(path, |callback| Ok(notify::recommended_watcher(callback)?))
}

pub(super) fn watch_file_events_with<W>(
    path: PathBuf,
    register: impl FnOnce(FileEventCallback) -> Result<W> + Send + 'static,
) -> Result<impl Stream<Item = notify::Result<notify::Event>> + Send>
where
    W: FileEventWatcher + 'static,
{
    let watched_path = canonical_file_path(&path)?;
    let (sender, receiver) = mpsc::channel(1);
    let callback_path = watched_path.clone();
    let callback: FileEventCallback = Box::new(move |event| {
        forward_matching_file_event(&sender, &callback_path, event);
    });
    let mut watcher = register(callback)?;
    register_files_and_directories(std::slice::from_ref(&watched_path), &[], |path, mode| {
        watcher.watch(path, mode)
    })?;
    let last_snapshot = FileSnapshot::read(&watched_path);

    Ok(futures_util::stream::unfold(
        (receiver, watcher, watched_path, last_snapshot),
        |(mut receiver, mut watcher, watched_path, mut last_snapshot)| async move {
            loop {
                let event = receiver.recv().await?;
                if let Err(error) = register_files_and_directories(
                    std::slice::from_ref(&watched_path),
                    &[],
                    |path, mode| watcher.watch(path, mode),
                ) {
                    tracing::warn!(%error, path = %watched_path.display(), "failed to refresh watched file paths");
                    return Some((Err(error), (receiver, watcher, watched_path, last_snapshot)));
                }

                let current_snapshot = FileSnapshot::read(&watched_path);
                let should_forward = should_forward_file_event(
                    &event,
                    &watched_path,
                    last_snapshot.as_ref(),
                    current_snapshot.as_ref(),
                );
                last_snapshot = current_snapshot;
                if should_forward {
                    return Some((event, (receiver, watcher, watched_path, last_snapshot)));
                }
            }
        },
    ))
}

fn should_forward_file_event(
    event: &notify::Result<notify::Event>,
    watched_path: &Path,
    previous_snapshot: Option<&FileSnapshot>,
    current_snapshot: Option<&FileSnapshot>,
) -> bool {
    match event {
        Err(_) => true,
        Ok(event) if event.need_rescan() => true,
        Ok(event) if event.kind.is_access() => false,
        Ok(event) if is_parent_only_event(event, watched_path) => {
            previous_snapshot != current_snapshot
        }
        Ok(event) => event.paths.iter().any(|path| path == watched_path),
    }
}

fn is_parent_only_event(event: &notify::Event, watched_path: &Path) -> bool {
    let Some(parent) = watched_path.parent() else {
        return false;
    };
    event.paths.iter().any(|path| path == parent)
        && !event.paths.iter().any(|path| path == watched_path)
}

pub(super) fn forward_matching_file_event(
    sender: &mpsc::Sender<notify::Result<notify::Event>>,
    watched_path: &Path,
    event: notify::Result<notify::Event>,
) {
    match &event {
        Ok(event) if event.need_rescan() => {}
        Ok(event) if event.kind.is_access() => return,
        Ok(event)
            if !event.paths.iter().any(|event_path| {
                event_path == watched_path
                    || watched_path
                        .parent()
                        .is_some_and(|parent| event_path == parent)
            }) =>
        {
            return;
        }
        Err(error) => {
            tracing::warn!(%error, path = %watched_path.display(), "watched file watcher failed");
        }
        _ => {}
    }

    // Consumers reread the target, so a bounded channel coalesces write bursts.
    let _ = sender.try_send(event);
}

pub(super) fn canonical_file_path(path: &Path) -> Result<PathBuf> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("watched file path has no parent"))?;
    let file_name = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("watched file path has no file name"))?;
    let canonical_parent = std::fs::canonicalize(parent)?;
    let canonical_path = canonical_parent.join(file_name);

    match std::fs::symlink_metadata(&canonical_path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(anyhow::anyhow!("watched file path is a symlink"))
        }
        Ok(metadata) if metadata.is_file() => Ok(std::fs::canonicalize(canonical_path)?),
        Ok(_) => Err(anyhow::anyhow!("watched file path is not a file")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(canonical_path),
        Err(error) => Err(error.into()),
    }
}

pub(in crate::commands::agent::watch_web) fn sse_response(
    events: impl Stream<Item = Result<Event, std::convert::Infallible>> + Send + 'static,
) -> Response {
    let mut response = Sse::new(events)
        .keep_alive(KeepAlive::default())
        .into_response();
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
        .headers_mut()
        .insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response
}

pub(in crate::commands::agent::watch_web) fn stop_on_shutdown<S>(
    events: S,
    shutdown_signal: Option<watch::Receiver<bool>>,
) -> impl Stream<Item = S::Item> + Send + 'static
where
    S: Stream + Send + 'static,
{
    events.take_until(shutdown_future(shutdown_signal))
}

fn shutdown_future(
    shutdown_signal: Option<watch::Receiver<bool>>,
) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    match shutdown_signal {
        Some(mut signal) => Box::pin(async move {
            loop {
                let is_shutdown = *signal.borrow();
                if is_shutdown || signal.changed().await.is_err() {
                    return;
                }
            }
        }),
        None => Box::pin(future::pending()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use futures_util::{FutureExt, StreamExt};
    use notify::event::{AccessKind, AccessMode, DataChange, ModifyKind};
    use notify::{Event, EventKind, RecursiveMode};
    use rstest::{fixture, rstest};

    use super::{
        FileEventCallback, FileEventWatcher, canonical_file_path, forward_matching_file_event,
        watch_file_events_with,
    };

    struct FileFixture {
        _temporary: tempfile::TempDir,
        path: PathBuf,
    }

    #[fixture]
    fn file_fixture() -> FileFixture {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("transcript.jsonl");
        std::fs::write(&path, "fixture transcript").unwrap();
        FileFixture {
            _temporary: temporary,
            path,
        }
    }

    struct FakeWatcher {
        registrations: Arc<Mutex<Vec<(PathBuf, RecursiveMode)>>>,
    }

    impl FileEventWatcher for FakeWatcher {
        fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
            self.registrations
                .lock()
                .unwrap()
                .push((path.to_path_buf(), mode));
            if path.exists() {
                Ok(())
            } else {
                Err(notify::Error::path_not_found())
            }
        }
    }

    #[rstest]
    #[case::file_write(false)]
    #[case::kqueue_parent_event(true)]
    #[tokio::test]
    async fn registers_target_and_parent_again_before_forwarding_changed_files(
        file_fixture: FileFixture,
        #[case] parent_event: bool,
    ) {
        let watched_path = canonical_file_path(&file_fixture.path).unwrap();
        let parent = watched_path.parent().unwrap().to_path_buf();
        let registrations = Arc::new(Mutex::new(Vec::new()));
        let callback_slot = Arc::new(Mutex::new(None::<FileEventCallback>));
        let event_path = if parent_event {
            parent.clone()
        } else {
            watched_path.clone()
        };
        let kind = EventKind::Modify(ModifyKind::Data(DataChange::Any));
        let events = watch_file_events_with(file_fixture.path.clone(), {
            let registrations = Arc::clone(&registrations);
            let callback_slot = Arc::clone(&callback_slot);
            move |callback| {
                *callback_slot.lock().unwrap() = Some(callback);
                Ok(FakeWatcher { registrations })
            }
        })
        .unwrap();
        let mut events = Box::pin(events);
        std::fs::write(&file_fixture.path, "updated fixture transcript").unwrap();
        callback_slot.lock().unwrap().take().unwrap()(Ok(
            Event::new(kind).add_path(event_path.clone())
        ));

        let forwarded_event = events
            .next()
            .await
            .unwrap()
            .map(|event| (event.kind, event.paths))
            .unwrap();
        let expected_registrations = vec![
            (parent.clone(), RecursiveMode::NonRecursive),
            (watched_path.clone(), RecursiveMode::NonRecursive),
            (parent, RecursiveMode::NonRecursive),
            (watched_path, RecursiveMode::NonRecursive),
        ];

        assert_eq!(
            (forwarded_event, registrations.lock().unwrap().clone(),),
            ((kind, vec![event_path]), expected_registrations),
        );
    }

    #[tokio::test]
    async fn registers_a_file_created_after_the_watch_starts() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("new-transcript.jsonl");
        let parent = std::fs::canonicalize(temporary.path()).unwrap();
        let registrations = Arc::new(Mutex::new(Vec::new()));
        let callback_slot = Arc::new(Mutex::new(None::<FileEventCallback>));
        let events = watch_file_events_with(path.clone(), {
            let registrations = Arc::clone(&registrations);
            let callback_slot = Arc::clone(&callback_slot);
            move |callback| {
                *callback_slot.lock().unwrap() = Some(callback);
                Ok(FakeWatcher { registrations })
            }
        })
        .unwrap();
        let mut events = Box::pin(events);
        std::fs::write(&path, "created transcript").unwrap();
        let parent_event = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
            .add_path(parent.clone());
        callback_slot.lock().unwrap().take().unwrap()(Ok(parent_event.clone()));

        let forwarded_event = events
            .next()
            .await
            .unwrap()
            .map(|event| (event.kind, event.paths))
            .unwrap();
        let expected_registrations = vec![
            (parent.clone(), RecursiveMode::NonRecursive),
            (path.clone(), RecursiveMode::NonRecursive),
            (parent, RecursiveMode::NonRecursive),
            (path, RecursiveMode::NonRecursive),
        ];

        assert_eq!(
            (forwarded_event, registrations.lock().unwrap().clone(),),
            (
                (parent_event.kind, parent_event.paths),
                expected_registrations
            ),
        );
    }

    #[tokio::test]
    async fn parent_events_without_target_changes_rearm_watches_without_forwarding() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("transcript.jsonl");
        std::fs::write(&path, "fixture transcript").unwrap();
        let watched_path = canonical_file_path(&path).unwrap();
        let parent = watched_path.parent().unwrap().to_path_buf();
        let registrations = Arc::new(Mutex::new(Vec::new()));
        let callback_slot = Arc::new(Mutex::new(None::<FileEventCallback>));
        let events = watch_file_events_with(path.clone(), {
            let registrations = Arc::clone(&registrations);
            let callback_slot = Arc::clone(&callback_slot);
            move |callback| {
                *callback_slot.lock().unwrap() = Some(callback);
                Ok(FakeWatcher { registrations })
            }
        })
        .unwrap();
        let mut events = Box::pin(events);
        let parent_event = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
            .add_path(parent.clone());
        callback_slot.lock().unwrap().as_mut().unwrap()(Ok(parent_event));
        let unrelated_parent_event_was_forwarded = events.next().now_or_never().is_some();

        std::fs::write(&path, "updated fixture transcript").unwrap();
        let target_event = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
            .add_path(watched_path.clone());
        callback_slot.lock().unwrap().as_mut().unwrap()(Ok(target_event.clone()));
        let forwarded_event = events
            .next()
            .await
            .unwrap()
            .map(|event| (event.kind, event.paths))
            .ok();
        let expected_registrations = vec![
            (parent.clone(), RecursiveMode::NonRecursive),
            (watched_path.clone(), RecursiveMode::NonRecursive),
            (parent.clone(), RecursiveMode::NonRecursive),
            (watched_path.clone(), RecursiveMode::NonRecursive),
            (parent, RecursiveMode::NonRecursive),
            (watched_path.clone(), RecursiveMode::NonRecursive),
        ];

        assert_eq!(
            (
                unrelated_parent_event_was_forwarded,
                forwarded_event,
                registrations.lock().unwrap().clone(),
            ),
            (
                false,
                Some((target_event.kind, target_event.paths)),
                expected_registrations,
            ),
        );
    }

    #[test]
    fn does_not_forward_access_or_unrelated_file_events() {
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        let path = PathBuf::from("/fixture/transcript.jsonl");
        let access = Event::new(EventKind::Access(AccessKind::Open(AccessMode::Read)))
            .add_path(path.clone());
        let sibling = path.with_file_name("sibling.jsonl");
        let unrelated =
            Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any))).add_path(sibling);

        forward_matching_file_event(&sender, &path, Ok(access));
        let access_was_forwarded = receiver.try_recv().is_ok();
        forward_matching_file_event(&sender, &path, Ok(unrelated));
        let unrelated_was_forwarded = receiver.try_recv().is_ok();

        assert_eq!(
            (access_was_forwarded, unrelated_was_forwarded),
            (false, false)
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_targets_before_registering_them() {
        let temporary = tempfile::tempdir().unwrap();
        let target = temporary.path().join("target.jsonl");
        let path = temporary.path().join("transcript.jsonl");
        std::fs::write(&target, "fixture transcript").unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let registrations = Arc::new(Mutex::new(Vec::new()));

        let error = watch_file_events_with(path, move |_| Ok(FakeWatcher { registrations }))
            .err()
            .map(|error| error.to_string());

        assert_eq!(error, Some("watched file path is a symlink".to_owned()));
    }

    #[cfg(unix)]
    #[test]
    fn canonicalizes_paths_through_symlinked_parent_directories() {
        let temporary = tempfile::tempdir().unwrap();
        let actual_directory = temporary.path().join("actual");
        let alias_directory = temporary.path().join("alias");
        std::fs::create_dir(&actual_directory).unwrap();
        std::os::unix::fs::symlink(&actual_directory, &alias_directory).unwrap();
        let actual_path = actual_directory.join("transcript.jsonl");
        let aliased_path = alias_directory.join("transcript.jsonl");
        std::fs::write(&actual_path, "fixture transcript").unwrap();

        assert_eq!(
            canonical_file_path(&aliased_path).unwrap(),
            std::fs::canonicalize(&actual_path).unwrap(),
        );
    }
}
