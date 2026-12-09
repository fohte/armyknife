use std::path::Path;
use std::sync::Mutex;

use tokio::sync::broadcast;

use crate::commands::agent::session_store_event::SessionStoreFileWatcher;

pub(super) struct SessionStoreWatcher {
    _watcher: SessionStoreFileWatcher,
    events: SessionStoreEventChannel,
}

struct SessionStoreEventChannel {
    sender: broadcast::Sender<()>,
    initial_receiver: Mutex<Option<broadcast::Receiver<()>>>,
}

impl SessionStoreEventChannel {
    fn new() -> Self {
        let (sender, initial_receiver) = broadcast::channel(64);
        Self {
            sender,
            initial_receiver: Mutex::new(Some(initial_receiver)),
        }
    }

    fn sender(&self) -> broadcast::Sender<()> {
        self.sender.clone()
    }

    fn subscribe(&self) -> broadcast::Receiver<()> {
        self.initial_receiver
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .unwrap_or_else(|| self.sender.subscribe())
    }
}

impl SessionStoreWatcher {
    pub(super) fn start(sessions_dir: &Path) -> notify::Result<Self> {
        let events = SessionStoreEventChannel::new();
        let event_sender = events.sender();
        let watcher = SessionStoreFileWatcher::start(sessions_dir, move || {
            let _ = event_sender.send(());
        })?;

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
    fn first_subscriber_receives_early_updates_and_later_subscribers_only_get_new_updates() {
        let events = SessionStoreEventChannel::new();
        let sender = events.sender();
        let _ = sender.send(());
        let mut first = events.subscribe();
        let mut second = events.subscribe();
        let early_updates = (first.try_recv().is_ok(), second.try_recv().is_ok());
        let _ = sender.send(());
        let later_updates = (first.try_recv().is_ok(), second.try_recv().is_ok());

        assert_eq!(
            (early_updates, later_updates),
            ((true, false), (true, true))
        );
    }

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
