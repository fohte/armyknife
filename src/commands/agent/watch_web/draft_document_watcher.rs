#[cfg(not(test))]
use notify::{RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use notify::RecommendedWatcher;
use tokio::sync::watch;

#[cfg(not(test))]
use crate::commands::ai::pr_draft::draft_dir;

pub(super) struct DraftDocumentWatcher {
    updates: watch::Sender<u64>,
    _watcher: Option<RecommendedWatcher>,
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
                    _watcher: None,
                })
            }
        }
    }

    #[cfg(test)]
    pub(super) fn without_watcher() -> Arc<Self> {
        let (updates, _) = watch::channel(0_u64);
        Arc::new(Self {
            updates,
            _watcher: None,
        })
    }

    #[cfg(not(test))]
    fn start() -> anyhow::Result<Self> {
        let draft_dir = draft_dir();
        std::fs::create_dir_all(&draft_dir)?;
        let draft_dir = std::fs::canonicalize(draft_dir)?;
        let (updates, _) = watch::channel(0_u64);
        let event_sender = updates.clone();
        let callback_draft_dir = draft_dir.clone();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
                Ok(event) => {
                    notify_draft_change(&event_sender, &event.paths, &callback_draft_dir);
                }
                Err(error) => {
                    tracing::warn!(%error, "PR draft filesystem watcher reported an error");
                    event_sender.send_modify(|revision| *revision = (*revision).saturating_add(1));
                }
            })?;
        watcher.watch(&draft_dir, RecursiveMode::Recursive)?;

        Ok(Self {
            updates,
            _watcher: Some(watcher),
        })
    }

    pub(super) fn subscribe(&self) -> watch::Receiver<u64> {
        self.updates.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rstest::rstest;
    use tokio::sync::watch;

    use super::notify_draft_change;

    #[rstest]
    #[case::draft_child(
        "/tmp/sample-draft-root",
        "/tmp/sample-draft-root/fixture-owner/fixture-repository/topic.md",
        1
    )]
    #[case::private_var_fsevents_path(
        "/private/var/folders/fixture/T/pr-body-draft",
        "/private/var/folders/fixture/T/pr-body-draft/fixture-owner/fixture-repository/topic.md",
        1
    )]
    #[case::outside_draft("/tmp/sample-draft-root", "/tmp/unrelated-document.md", 0)]
    fn notifies_only_for_paths_under_the_canonical_draft_directory(
        #[case] draft_dir: &str,
        #[case] event_path: &str,
        #[case] expected_revision: u64,
    ) {
        let draft_dir = PathBuf::from(draft_dir);
        let (updates, mut receiver) = watch::channel(0_u64);
        notify_draft_change(&updates, &[PathBuf::from(event_path)], &draft_dir);

        assert_eq!(*receiver.borrow_and_update(), expected_revision);
    }
}
