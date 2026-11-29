use std::path::{Path, PathBuf};
#[cfg(not(test))]
use std::sync::Weak;
#[cfg(not(test))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use notify::RecommendedWatcher;
#[cfg(not(test))]
use notify::{RecursiveMode, Watcher};
use tokio::sync::watch;

#[cfg(not(test))]
use crate::commands::ai::pr_draft::draft_dir;

pub(super) struct DraftDocumentWatcher {
    updates: watch::Sender<u64>,
    _watcher: Arc<Mutex<Option<RecommendedWatcher>>>,
}

fn notify_draft_change(updates: &watch::Sender<u64>, paths: &[PathBuf], draft_dir: &Path) {
    if paths.iter().any(|path| path.starts_with(draft_dir)) {
        updates.send_modify(|revision| *revision = (*revision).saturating_add(1));
    }
}

impl DraftDocumentWatcher {
    #[cfg(not(test))]
    pub(super) fn start_or_warn() -> Arc<Self> {
        match Self::start() {
            Ok(watcher) => Arc::new(watcher),
            Err(error) => {
                tracing::warn!(%error, "failed to start PR draft watcher; open drafts will refresh on focus");
                let (updates, _) = watch::channel(0_u64);
                Arc::new(Self {
                    updates,
                    _watcher: Arc::new(Mutex::new(None)),
                })
            }
        }
    }

    #[cfg(test)]
    pub(super) fn without_watcher() -> Arc<Self> {
        let (updates, _) = watch::channel(0_u64);
        Arc::new(Self {
            updates,
            _watcher: Arc::new(Mutex::new(None)),
        })
    }

    #[cfg(not(test))]
    fn start() -> notify::Result<Self> {
        let draft_dir = draft_dir();
        let parent_dir = draft_dir
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let (updates, _) = watch::channel(0_u64);
        let watched_draft_dir = Arc::new(AtomicBool::new(false));
        let watcher_holder = Arc::new(Mutex::new(None));
        let watcher_ref: Weak<Mutex<Option<RecommendedWatcher>>> = Arc::downgrade(&watcher_holder);
        let event_sender = updates.clone();
        let callback_watched_dir = Arc::clone(&watched_draft_dir);
        let callback_draft_dir = draft_dir.clone();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
                Ok(event) => {
                    if !callback_watched_dir.load(Ordering::Relaxed)
                        && callback_draft_dir.exists()
                        && let Some(watcher_holder) = watcher_ref.upgrade()
                        && let Ok(mut watcher_holder) = watcher_holder.lock()
                        && let Some(watcher) = watcher_holder.as_mut()
                    {
                        match watcher.watch(&callback_draft_dir, RecursiveMode::Recursive) {
                            Ok(()) => callback_watched_dir.store(true, Ordering::Relaxed),
                            Err(error) => tracing::warn!(
                                %error,
                                path = %callback_draft_dir.display(),
                                "failed to watch PR draft directory"
                            ),
                        }
                    }
                    notify_draft_change(&event_sender, &event.paths, &callback_draft_dir);
                }
                Err(error) => {
                    tracing::warn!(%error, "PR draft filesystem watcher reported an error");
                    event_sender.send_modify(|revision| *revision = (*revision).saturating_add(1));
                }
            })?;

        if draft_dir.exists() {
            watcher.watch(&draft_dir, RecursiveMode::Recursive)?;
            watched_draft_dir.store(true, Ordering::Relaxed);
        } else {
            watcher.watch(&parent_dir, RecursiveMode::NonRecursive)?;
        }
        *watcher_holder
            .lock()
            .map_err(|_| notify::Error::generic("PR draft watcher lock was poisoned"))? =
            Some(watcher);

        Ok(Self {
            updates,
            _watcher: watcher_holder,
        })
    }

    pub(super) fn subscribe(&self) -> watch::Receiver<u64> {
        self.updates.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tokio::sync::watch;

    use super::notify_draft_change;

    #[test]
    fn only_draft_directory_changes_trigger_refreshes() {
        let draft_dir = PathBuf::from("/tmp/sample-draft-root");
        let (updates, mut receiver) = watch::channel(0_u64);
        notify_draft_change(
            &updates,
            &[draft_dir.join("fixture-owner/fixture-repository/topic.md")],
            &draft_dir,
        );
        let after_draft_change = *receiver.borrow_and_update();
        notify_draft_change(
            &updates,
            &[PathBuf::from("/tmp/unrelated-document.md")],
            &draft_dir,
        );
        let after_unrelated_change = *receiver.borrow();

        assert_eq!((after_draft_change, after_unrelated_change), (1, 1));
    }
}
