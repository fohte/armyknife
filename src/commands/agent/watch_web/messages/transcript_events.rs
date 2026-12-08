use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::sse::Event;
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use futures_util::stream;

use crate::commands::agent::types::Session;

use super::file_events::{sse_response, stop_on_shutdown};
use super::routes::MessagesRouteState;

pub(super) async fn get_transcript_events(
    State((load_session, _, loaders)): State<MessagesRouteState>,
    AxumPath(session_id): AxumPath<String>,
) -> Response {
    let shutdown_signal = loaders.shutdown_signal.clone();
    let create_event_stream = Arc::clone(&loaders.transcript_event_stream);
    let log_session_id = session_id.clone();
    let result = tokio::task::spawn_blocking(
        move || -> Result<Option<(PathBuf, super::file_events::FileEventStream)>> {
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
            tracing::warn!(%error, session_id = %log_session_id, "failed to prepare transcript event stream");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
        Err(error) => {
            tracing::error!(%error, session_id = %log_session_id, "transcript event stream worker failed");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };

    // Signal on every (re)connect because changes before watcher registration are otherwise missed.
    let initial_path = path.clone();
    let events = stream::once(async move {
        tracing::debug!(path = %initial_path.display(), "subscribed to transcript changes");
        transcript_event()
    })
    .chain(changes.map(|_| transcript_event()))
    .map(Ok::<Event, std::convert::Infallible>);
    sse_response(stop_on_shutdown(events, shutdown_signal))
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

fn transcript_event() -> Event {
    Event::default().data("changed")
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

    use super::super::file_events::{
        FileEventCallback, FileEventWatcher, forward_matching_file_event, watch_file_events_with,
    };
    use crate::commands::agent::watch_web::messages::routes::{
        RouteLoaders, routes_with_proposals_and_peer_out_messages,
    };

    struct FakeFileWatcher;

    impl FileEventWatcher for FakeFileWatcher {
        fn watch(
            &mut self,
            _path: &std::path::Path,
            _mode: notify::RecursiveMode,
        ) -> notify::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn transcript_watcher_forwards_rescan_events_without_paths() {
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        let path = PathBuf::from("/fixture/transcript.jsonl");
        let rescan = notify::Event::new(notify::EventKind::Other).set_flag(Flag::Rescan);

        forward_matching_file_event(&sender, &path, path.parent().unwrap(), Ok(rescan));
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
        let registered_callback = Arc::new(Mutex::new(None::<FileEventCallback>));
        let callback_slot = Arc::clone(&registered_callback);
        let loaders = RouteLoaders::new(
            |_| Ok(Vec::new()),
            |_| Ok(Vec::new()),
            |_, _| Ok(()),
            |_| Ok(Vec::new()),
        )
        .with_transcript_event_stream(move |path: PathBuf| {
            let callback_slot = Arc::clone(&callback_slot);
            Ok(Box::pin(watch_file_events_with(path, move |callback| {
                *callback_slot.lock().unwrap() = Some(callback);
                Ok(FakeFileWatcher)
            })?))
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
        {
            let mut callback = registered_callback.lock().unwrap();
            callback.as_mut().unwrap()(Ok(notify::Event::new(notify::EventKind::Modify(
                notify::event::ModifyKind::Data(notify::event::DataChange::Any),
            ))
            .add_path(canonical_path)));
        }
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
