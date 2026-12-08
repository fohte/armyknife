use std::future::{self, Future};
use std::path::{Path, PathBuf};
use std::pin::Pin;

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
    let parent = watched_path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("watched file path has no parent"))?
        .to_path_buf();
    let (sender, receiver) = mpsc::channel(1);
    let callback_path = watched_path.clone();
    let callback_parent = parent.clone();
    let callback: FileEventCallback = Box::new(move |event| {
        forward_matching_file_event(&sender, &callback_path, &callback_parent, event);
    });
    let mut watcher = register(callback)?;
    register_files_and_directories(std::slice::from_ref(&watched_path), &[], |path, mode| {
        watcher.watch(path, mode)
    })?;

    Ok(futures_util::stream::unfold(
        (receiver, watcher, watched_path, parent),
        |(mut receiver, mut watcher, watched_path, parent)| async move {
            let event = receiver.recv().await?;
            if let Err(error) = register_files_and_directories(
                std::slice::from_ref(&watched_path),
                &[],
                |path, mode| watcher.watch(path, mode),
            ) {
                tracing::warn!(%error, path = %watched_path.display(), "failed to refresh watched file paths");
                return Some((Err(error), (receiver, watcher, watched_path, parent)));
            }
            Some((event, (receiver, watcher, watched_path, parent)))
        },
    ))
}

pub(super) fn forward_matching_file_event(
    sender: &mpsc::Sender<notify::Result<notify::Event>>,
    watched_path: &Path,
    parent: &Path,
    event: notify::Result<notify::Event>,
) {
    match &event {
        Ok(event) if event.need_rescan() => {}
        Ok(event)
            if !event
                .paths
                .iter()
                .any(|event_path| event_path == watched_path || event_path == parent) =>
        {
            return;
        }
        Ok(event) if event.kind.is_access() => return,
        Err(error) => {
            tracing::warn!(%error, path = %watched_path.display(), "watched file watcher failed");
        }
        _ => {}
    }

    // Consumers reread the watched file, so a bounded channel coalesces write bursts.
    let _ = sender.try_send(event);
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use futures_util::StreamExt;
    use notify::event::{DataChange, ModifyKind};
    use notify::{Event, EventKind, RecursiveMode};
    use rstest::rstest;

    use super::{FileEventCallback, FileEventWatcher, canonical_file_path, watch_file_events_with};

    struct FakeWatcher {
        registrations: Arc<Mutex<Vec<(PathBuf, RecursiveMode)>>>,
    }

    impl FileEventWatcher for FakeWatcher {
        fn watch(&mut self, path: &std::path::Path, mode: RecursiveMode) -> notify::Result<()> {
            self.registrations
                .lock()
                .unwrap()
                .push((path.to_path_buf(), mode));
            Ok(())
        }
    }

    #[rstest]
    #[case::file_write(false)]
    #[case::kqueue_parent_event(true)]
    #[tokio::test]
    async fn registers_target_and_parent_again_before_forwarding_events(
        #[case] parent_event: bool,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("transcript.jsonl");
        std::fs::write(&path, "fixture transcript").unwrap();
        let watched_path = canonical_file_path(&path).unwrap();
        let parent = watched_path.parent().unwrap().to_path_buf();
        let registrations = Arc::new(Mutex::new(Vec::new()));
        let callback_slot = Arc::new(Mutex::new(None::<FileEventCallback>));
        let event_path = if parent_event {
            parent.clone()
        } else {
            watched_path.clone()
        };
        let kind = EventKind::Modify(ModifyKind::Data(DataChange::Any));
        let events = watch_file_events_with(path, {
            let registrations = Arc::clone(&registrations);
            let callback_slot = Arc::clone(&callback_slot);
            move |callback| {
                *callback_slot.lock().unwrap() = Some(callback);
                Ok(FakeWatcher { registrations })
            }
        })
        .unwrap();
        let mut events = Box::pin(events);
        {
            let mut callback = callback_slot.lock().unwrap().take().unwrap();
            callback(Ok(Event::new(kind).add_path(event_path.clone())));
        }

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

pub(super) fn sse_response(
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

pub(super) fn stop_on_shutdown<S>(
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
