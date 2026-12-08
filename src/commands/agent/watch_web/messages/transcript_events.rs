use std::future::{self, Future};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use anyhow::Result;
use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, HeaderValue, X_CONTENT_TYPE_OPTIONS};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use futures_util::stream::{self, Stream};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::{mpsc, watch};

use crate::commands::agent::types::Session;

use super::routes::MessagesRouteState;

type TranscriptEventCallback = Box<dyn FnMut(notify::Result<notify::Event>) + Send + 'static>;

pub(super) async fn get_transcript_events(
    State((load_session, _, loaders)): State<MessagesRouteState>,
    AxumPath(session_id): AxumPath<String>,
) -> Response {
    let shutdown_signal = loaders.shutdown_signal.clone();
    let create_event_stream = Arc::clone(&loaders.transcript_event_stream);
    let result = tokio::task::spawn_blocking(
        move || -> Result<Option<(PathBuf, super::routes::TranscriptEventStream)>> {
            let Some(session) = load_session(&session_id)? else {
                return Ok(None);
            };
            let Some(path) = transcript_path(&session)? else {
                return Ok(None);
            };
            let events = create_event_stream(path.clone())?;
            Ok(Some((path, events)))
        },
    )
    .await;

    let (path, changes) = match result {
        Ok(Ok(Some(watch))) => watch,
        Ok(Ok(None)) => return StatusCode::NOT_FOUND.into_response(),
        Ok(Err(error)) => {
            tracing::warn!(%error, session_id, "failed to prepare transcript event stream");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        Err(error) => {
            tracing::error!(%error, session_id, "transcript event stream worker failed");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };

    let initial_path = path.clone();
    let events = stream::once(async move {
        tracing::debug!(path = %initial_path.display(), "subscribed to transcript changes");
        transcript_event()
    })
    .chain(changes.map(|_| transcript_event()))
    .map(Ok::<Event, std::convert::Infallible>);
    transcript_event_stream_response(stop_on_shutdown(events, shutdown_signal))
}

fn transcript_path(session: &Session) -> Result<Option<PathBuf>> {
    let Some(path) = session.transcript_path.as_deref() else {
        return Ok(None);
    };
    let codex_home = crate::shared::dirs::codex_home_dir();
    let archived_path =
        super::archived_codex_transcript_path(session.engine, Some(path), codex_home.as_deref())?;
    Ok(Some(archived_path.unwrap_or_else(|| path.to_path_buf())))
}

pub(super) fn watch_transcript_events(
    path: PathBuf,
) -> Result<impl Stream<Item = notify::Result<notify::Event>> + Send> {
    watch_transcript_events_with(path, move |parent, callback| {
        let mut watcher: RecommendedWatcher = notify::recommended_watcher(callback)?;
        watcher.watch(&parent, RecursiveMode::NonRecursive)?;
        Ok(watcher)
    })
}

fn watch_transcript_events_with<W>(
    path: PathBuf,
    register: impl FnOnce(PathBuf, TranscriptEventCallback) -> Result<W> + Send + 'static,
) -> Result<impl Stream<Item = notify::Result<notify::Event>> + Send>
where
    W: Send + 'static,
{
    let watched_path = canonical_transcript_path(&path)?;
    let parent = watched_path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("transcript path has no parent"))?
        .to_path_buf();
    let (sender, receiver) = mpsc::channel(1);
    let callback: TranscriptEventCallback = Box::new(move |event| {
        forward_matching_transcript_event(&sender, &watched_path, event);
    });
    let watcher = register(parent, callback)?;

    Ok(stream::unfold(
        (receiver, watcher),
        |(mut receiver, _watcher)| async move {
            let event = receiver.recv().await?;
            Some((event, (receiver, _watcher)))
        },
    ))
}

fn forward_matching_transcript_event(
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
            tracing::warn!(%error, path = %watched_path.display(), "transcript file watcher failed");
        }
        _ => {}
    }

    // Each event triggers a full message refetch, so a bounded channel coalesces write bursts.
    let _ = sender.try_send(event);
}

fn canonical_transcript_path(path: &Path) -> Result<PathBuf> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("transcript path has no parent"))?;
    let file_name = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("transcript path has no file name"))?;
    let canonical_parent = std::fs::canonicalize(parent)?;
    let canonical_path = canonical_parent.join(file_name);

    match std::fs::symlink_metadata(&canonical_path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(anyhow::anyhow!("transcript path is a symlink"))
        }
        Ok(metadata) if metadata.is_file() => Ok(std::fs::canonicalize(canonical_path)?),
        Ok(_) => Err(anyhow::anyhow!("transcript path is not a file")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(canonical_path),
        Err(error) => Err(error.into()),
    }
}

fn transcript_event() -> Event {
    Event::default().data("changed")
}

fn transcript_event_stream_response(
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

fn stop_on_shutdown<S>(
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
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use futures_util::StreamExt;
    use notify::event::Flag;
    use serde_json::json;
    use tower::ServiceExt;

    use crate::commands::agent::types::Session;

    use super::{
        TranscriptEventCallback, forward_matching_transcript_event, watch_transcript_events_with,
    };
    use crate::commands::agent::watch_web::messages::routes::{
        RouteLoaders, routes_with_proposals_and_peer_out_messages,
    };

    #[test]
    fn transcript_watcher_forwards_rescan_events_without_paths() {
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        let path = PathBuf::from("/fixture/transcript.jsonl");
        let rescan = notify::Event::new(notify::EventKind::Other).set_flag(Flag::Rescan);

        forward_matching_transcript_event(&sender, &path, Ok(rescan));
        let forwarded_rescan = receiver
            .try_recv()
            .ok()
            .and_then(Result::ok)
            .map(|event| (event.need_rescan(), event.paths));

        assert_eq!(forwarded_rescan, Some((true, Vec::new())));
    }

    #[tokio::test]
    async fn transcript_events_route_emits_an_event_after_the_watched_file_changes() {
        let directory = tempfile::tempdir().unwrap();
        let transcript_path = directory.path().join("fixture-transcript.jsonl");
        fs::write(&transcript_path, "initial transcript").unwrap();
        let canonical_path = fs::canonicalize(&transcript_path).unwrap();
        let registered_callback = Arc::new(Mutex::new(None::<TranscriptEventCallback>));
        let callback_slot = Arc::clone(&registered_callback);
        let loaders = RouteLoaders::new(
            |_| Ok(Vec::new()),
            |_| Ok(Vec::new()),
            |_, _| Ok(()),
            |_| Ok(Vec::new()),
        )
        .with_transcript_event_stream(move |path: PathBuf| {
            let callback_slot = Arc::clone(&callback_slot);
            Ok(Box::pin(watch_transcript_events_with(
                path,
                move |_, callback| {
                    *callback_slot.lock().unwrap() = Some(callback);
                    Ok(())
                },
            )?))
        });
        let session: Session = serde_json::from_value(json!({
            "session_id": "fixture-session",
            "cwd": "/fixture/project",
            "status": "ended",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
            "transcript_path": transcript_path,
        }))
        .unwrap();
        let router = routes_with_proposals_and_peer_out_messages(
            move |id| Ok((id == "fixture-session").then(|| session.clone())),
            |_| Ok(None),
            loaders,
        );
        let response = router
            .oneshot(
                Request::builder()
                    .uri("/sessions/fixture-session/messages/events")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let metadata = (
            response.status(),
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned),
            response
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned),
            response
                .headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned),
        );
        let mut body = response.into_body().into_data_stream();
        let initial_event = body.next().await.unwrap().unwrap().to_vec();

        writeln!(
            fs::OpenOptions::new()
                .append(true)
                .open(&transcript_path)
                .unwrap(),
            "appended transcript"
        )
        .unwrap();
        let mut callback = registered_callback.lock().unwrap();
        callback.as_mut().unwrap()(Ok(notify::Event::new(notify::EventKind::Modify(
            notify::event::ModifyKind::Data(notify::event::DataChange::Any),
        ))
        .add_path(canonical_path)));
        drop(callback);
        let changed_event = body.next().await.unwrap().unwrap().to_vec();

        assert_eq!(
            (metadata, initial_event, changed_event),
            (
                (
                    StatusCode::OK,
                    Some("text/event-stream".to_owned()),
                    Some("no-store".to_owned()),
                    Some("nosniff".to_owned()),
                ),
                indoc::indoc! {"
                    data: changed

                "}
                .as_bytes()
                .to_vec(),
                indoc::indoc! {"
                    data: changed

                "}
                .as_bytes()
                .to_vec(),
            ),
        );
    }
}
