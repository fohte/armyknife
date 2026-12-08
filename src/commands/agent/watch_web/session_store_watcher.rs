use std::path::Path;

use notify::{RecursiveMode, Watcher};
use tokio::sync::broadcast;

use crate::commands::agent::session_store_event::forward_session_store_event;

pub(super) struct SessionStoreWatcher {
    _watcher: notify::RecommendedWatcher,
    events: broadcast::Sender<()>,
}

impl SessionStoreWatcher {
    pub(super) fn start(sessions_dir: &Path) -> notify::Result<Self> {
        let (events, _) = broadcast::channel(64);
        let event_sender = events.clone();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                forward_session_store_event(event, || {
                    let _ = event_sender.send(());
                });
            })?;
        watcher.watch(sessions_dir, RecursiveMode::Recursive)?;

        Ok(Self {
            _watcher: watcher,
            events,
        })
    }

    pub(super) fn start_or_warn(sessions_dir: &Path) -> Option<Self> {
        Self::start_or_warn_with(sessions_dir, Self::start)
    }

    fn start_or_warn_with(
        sessions_dir: &Path,
        start: impl FnOnce(&Path) -> notify::Result<Self>,
    ) -> Option<Self> {
        if let Err(error) = std::fs::create_dir_all(sessions_dir) {
            tracing::warn!(
                %error,
                path = %sessions_dir.display(),
                "failed to create session store directory; revisions will refresh on connection and web UI relays will sync only at startup or retry deadlines"
            );
            return None;
        }

        match start(sessions_dir) {
            Ok(watcher) => Some(watcher),
            Err(error) => {
                tracing::warn!(
                    %error,
                    "failed to start session store watcher; revisions will refresh on connection and web UI relays will sync only at startup or retry deadlines"
                );
                None
            }
        }
    }

    pub(super) fn subscribe(&self) -> broadcast::Receiver<()> {
        self.events.subscribe()
    }

    pub(super) fn subscribe_or_closed(watcher: Option<&Self>) -> broadcast::Receiver<()> {
        watcher
            .map(Self::subscribe)
            .unwrap_or_else(Self::closed_receiver)
    }

    fn closed_receiver() -> broadcast::Receiver<()> {
        let (sender, receiver) = broadcast::channel(1);
        drop(sender);
        receiver
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_missing_sessions_dir_before_starting_watcher() {
        let temp_dir = tempfile::tempdir().expect("temporary directory should be created");
        let sessions_dir = temp_dir.path().join("sessions");
        let started_before_directory_existed = std::cell::Cell::new(false);

        let watcher = SessionStoreWatcher::start_or_warn_with(&sessions_dir, |path| {
            started_before_directory_existed.set(!path.exists());
            Err(notify::Error::generic("fixture watcher error"))
        });

        assert_eq!(
            (
                watcher.is_none(),
                started_before_directory_existed.get(),
                sessions_dir.exists(),
            ),
            (true, false, true),
        );
    }
}
