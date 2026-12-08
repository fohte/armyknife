use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;

use crate::shared::file_watch::register_files_and_directories;

type OutputEventCallback = Box<dyn FnMut(notify::Result<notify::Event>) + Send + 'static>;

trait OutputWatcher: Send {
    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()>;
}

impl OutputWatcher for RecommendedWatcher {
    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        Watcher::watch(self, path, mode)
    }
}

pub(super) fn watch_output_events(
    path: PathBuf,
) -> Result<impl futures_util::Stream<Item = notify::Result<notify::Event>> + Send> {
    watch_output_events_with(path, |callback| Ok(notify::recommended_watcher(callback)?))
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
    register_files_and_directories(std::slice::from_ref(&watched_path), &[], |path, mode| {
        watcher.watch(path, mode)
    })?;
    Ok(stream::unfold(
        (receiver, watcher, watched_path, parent),
        |(mut receiver, mut watcher, watched_path, parent)| async move {
            loop {
                let event = receiver.recv().await?;
                let rescan_event = event.as_ref().is_ok_and(notify::Event::need_rescan);
                let parent_event = event
                    .as_ref()
                    .is_ok_and(|event| is_output_parent_event(event, &parent));
                let direct_target_event = event.as_ref().is_ok_and(|event| {
                    event
                        .paths
                        .iter()
                        .any(|event_path| event_path == &watched_path)
                });
                if !rescan_event && !parent_event && !direct_target_event && event.is_ok() {
                    continue;
                }

                if let Err(error) = register_files_and_directories(
                    std::slice::from_ref(&watched_path),
                    &[],
                    |path, mode| watcher.watch(path, mode),
                ) {
                    tracing::warn!(%error, path = %watched_path.display(), "failed to refresh background task output watch");
                    return Some((Err(error), (receiver, watcher, watched_path, parent)));
                }

                return Some((event, (receiver, watcher, watched_path, parent)));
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
                && !is_output_parent_event(event, parent)
                && !event.need_rescan() =>
        {
            return;
        }
        Err(error) => {
            tracing::warn!(%error, path = %watched_path.display(), "background task output watcher failed");
        }
        _ => {}
    }

    // A queued event is enough because the consumer rereads the output after re-registering it.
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
    use notify::event::{AccessKind, AccessMode, DataChange, Flag, ModifyKind};
    use notify::{Event, EventKind, RecursiveMode};
    use rstest::{fixture, rstest};

    use super::*;
    use crate::commands::agent::watch_web::messages::background_task_outputs::output_updates;

    #[derive(Default)]
    struct FakeWatcher;

    impl OutputWatcher for FakeWatcher {
        fn watch(&mut self, _path: &Path, _mode: RecursiveMode) -> notify::Result<()> {
            Ok(())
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
    async fn output_watch_forwards_target_writes_and_ignores_unrelated_paths(
        output_file: OutputFile,
    ) {
        let output_path = canonical_output_path(&output_file.path).unwrap();
        let callback = Arc::new(Mutex::new(None));
        let registered_callback = Arc::clone(&callback);
        let events = watch_output_events_with(output_path.clone(), move |handler| {
            *registered_callback.lock().unwrap() = Some(handler);
            Ok(FakeWatcher)
        })
        .unwrap();
        let mut outputs = Box::pin(output_updates(output_path.clone(), events.map(|_| ())));
        let initial_output = outputs.next().await.unwrap();
        fs::write(&output_path, "updated output").unwrap();
        let mut callback = callback.lock().unwrap().take().unwrap();
        callback(Ok(
            Event::new(EventKind::Any).add_path(output_path.with_file_name("sibling.log"))
        ));
        callback(Ok(Event::new(EventKind::Modify(ModifyKind::Data(
            DataChange::Any,
        )))
        .add_path(output_path.clone())));
        let updated_output = outputs.next().await.unwrap();

        assert_eq!(
            (initial_output, updated_output),
            ("initial output".into(), "updated output".into())
        );
    }

    #[tokio::test]
    async fn output_created_after_watching_is_read_after_a_parent_event() {
        let directory = tempfile::tempdir().unwrap();
        let output_path = directory.path().join("output.log");
        let parent = fs::canonicalize(directory.path()).unwrap();
        let callback = Arc::new(Mutex::new(None));
        let registered_callback = Arc::clone(&callback);
        let events = watch_output_events_with(output_path.clone(), move |handler| {
            *registered_callback.lock().unwrap() = Some(handler);
            Ok(FakeWatcher)
        })
        .unwrap();
        let mut outputs = Box::pin(output_updates(output_path.clone(), events.map(|_| ())));
        let unavailable = outputs.next().await.unwrap();
        let created =
            Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any))).add_path(parent);
        fs::write(&output_path, "created output").unwrap();
        let mut callback = callback.lock().unwrap().take().unwrap();
        callback(Ok(created));
        let created_output = outputs.next().await.unwrap();

        assert_eq!(
            (unavailable, created_output),
            (
                "Output is unavailable for this task.".to_owned(),
                "created output".to_owned()
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn replacement_and_later_writes_remain_visible(output_file: OutputFile) {
        let output_path = canonical_output_path(&output_file.path).unwrap();
        let parent = fs::canonicalize(output_path.parent().unwrap()).unwrap();
        let replacement_path = output_path.with_file_name("replacement.log");
        let callback = Arc::new(Mutex::new(None));
        let registered_callback = Arc::clone(&callback);
        let events = watch_output_events_with(output_path.clone(), move |handler| {
            *registered_callback.lock().unwrap() = Some(handler);
            Ok(FakeWatcher)
        })
        .unwrap();
        let mut outputs = Box::pin(output_updates(output_path.clone(), events.map(|_| ())));
        let initial_output = outputs.next().await.unwrap();
        fs::write(&replacement_path, "replacement output").unwrap();
        fs::rename(&replacement_path, &output_path).unwrap();
        let parent_event =
            Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any))).add_path(parent);
        let mut callback = callback.lock().unwrap().take().unwrap();
        callback(Ok(parent_event));
        let replacement_output = outputs.next().await.unwrap();
        fs::write(&output_path, "replacement output with later write").unwrap();
        callback(Ok(Event::new(EventKind::Modify(ModifyKind::Data(
            DataChange::Any,
        )))
        .add_path(output_path.clone())));
        let later_output = outputs.next().await.unwrap();

        assert_eq!(
            (initial_output, replacement_output, later_output),
            (
                "initial output".into(),
                "replacement output".into(),
                "replacement output with later write".into(),
            ),
        );
    }

    #[rstest]
    #[tokio::test]
    async fn rescan_events_refresh_output_content(output_file: OutputFile) {
        let output_path = canonical_output_path(&output_file.path).unwrap();
        let callback = Arc::new(Mutex::new(None));
        let registered_callback = Arc::clone(&callback);
        let events = watch_output_events_with(output_path.clone(), move |handler| {
            *registered_callback.lock().unwrap() = Some(handler);
            Ok(FakeWatcher)
        })
        .unwrap();
        let mut outputs = Box::pin(output_updates(output_path.clone(), events.map(|_| ())));
        let initial_output = outputs.next().await.unwrap();
        fs::write(&output_path, "output after rescan").unwrap();
        let mut callback = callback.lock().unwrap().take().unwrap();
        callback(Ok(Event::new(EventKind::Other).set_flag(Flag::Rescan)));
        let rescanned_output = outputs.next().await.unwrap();

        assert_eq!(
            (initial_output, rescanned_output),
            ("initial output".into(), "output after rescan".into()),
        );
    }

    #[rstest]
    #[case::open(AccessKind::Open(AccessMode::Read))]
    #[case::close(AccessKind::Close(AccessMode::Read))]
    fn output_access_events_do_not_reenter_the_stream(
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
        let was_forwarded = receiver.try_recv().is_ok();

        assert_eq!(was_forwarded, false);
    }

    #[cfg(unix)]
    #[test]
    fn output_watcher_rejects_symlink_targets_before_registration() {
        let directory = tempfile::tempdir().unwrap();
        let target_path = directory.path().join("target.output");
        let output_path = directory.path().join("current.output");
        fs::write(&target_path, "fixture output").unwrap();
        std::os::unix::fs::symlink(&target_path, &output_path).unwrap();

        let error = watch_output_events_with(output_path, |_| Ok(FakeWatcher))
            .err()
            .map(|error| error.to_string());

        assert_eq!(
            error,
            Some("background task output path is a symlink".to_owned())
        );
    }
}
