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

pub(super) type FileEventCallback = Box<dyn FnMut(notify::Result<notify::Event>) + Send + 'static>;
pub(super) type FileEventStream = Pin<Box<dyn Stream<Item = notify::Result<notify::Event>> + Send>>;

pub(super) fn watch_file_events(
    path: PathBuf,
) -> Result<impl Stream<Item = notify::Result<notify::Event>> + Send> {
    watch_file_events_with(path, move |parent, callback| {
        let mut watcher: RecommendedWatcher = notify::recommended_watcher(callback)?;
        watcher.watch(&parent, RecursiveMode::NonRecursive)?;
        Ok(watcher)
    })
}

pub(super) fn watch_file_events_with<W>(
    path: PathBuf,
    register: impl FnOnce(PathBuf, FileEventCallback) -> Result<W> + Send + 'static,
) -> Result<impl Stream<Item = notify::Result<notify::Event>> + Send>
where
    W: Send + 'static,
{
    let watched_path = canonical_file_path(&path)?;
    let parent = watched_path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("watched file path has no parent"))?
        .to_path_buf();
    let (sender, receiver) = mpsc::channel(1);
    let callback: FileEventCallback = Box::new(move |event| {
        forward_matching_file_event(&sender, &watched_path, event);
    });
    let watcher = register(parent, callback)?;

    Ok(futures_util::stream::unfold(
        (receiver, watcher),
        |(mut receiver, _watcher)| async move {
            let event = receiver.recv().await?;
            Some((event, (receiver, _watcher)))
        },
    ))
}

pub(super) fn forward_matching_file_event(
    sender: &mpsc::Sender<notify::Result<notify::Event>>,
    watched_path: &Path,
    event: notify::Result<notify::Event>,
) {
    match &event {
        Ok(event) if event.need_rescan() => {}
        Ok(event)
            if !event
                .paths
                .iter()
                .any(|event_path| event_path == watched_path) =>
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
