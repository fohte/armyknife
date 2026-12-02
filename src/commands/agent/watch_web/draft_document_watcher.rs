#[cfg(not(test))]
use notify::{RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use notify::RecommendedWatcher;
use tokio::sync::watch;

#[cfg(not(test))]
use crate::commands::ai::pr_draft::draft_dir;

const DRAFT_DOCUMENT_DEBOUNCE: Duration = Duration::from_millis(200);

pub(super) struct DraftDocumentWatcher {
    updates: watch::Sender<u64>,
    _watcher: Option<RecommendedWatcher>,
}

fn is_draft_event_path(event_path: &Path, canonical_draft_dir: &Path) -> bool {
    event_path.starts_with(canonical_draft_dir)
}

fn notify_draft_change(updates: &watch::Sender<u64>, paths: &[PathBuf], draft_dir: &Path) {
    if paths
        .iter()
        .any(|path| is_draft_event_path(path, draft_dir))
    {
        updates.send_modify(|revision| *revision = (*revision).saturating_add(1));
    }
}

async fn debounce_draft_events(
    mut filesystem_updates: watch::Receiver<u64>,
    updates: watch::Sender<u64>,
    debounce: Duration,
) {
    loop {
        if filesystem_updates.changed().await.is_err() {
            return;
        }
        loop {
            // Filesystem updates restart this timer to coalesce editor save bursts.
            // ast-grep-ignore: no-polling-timer
            tokio::select! {
                biased;
                changed = filesystem_updates.changed() => {
                    if changed.is_err() {
                        updates.send_modify(|revision| *revision = (*revision).saturating_add(1));
                        return;
                    }
                }
                () = tokio::time::sleep(debounce) => {
                    updates.send_modify(|revision| *revision = (*revision).saturating_add(1));
                    break;
                }
            }
        }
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
        let (filesystem_updates, filesystem_update_receiver) = watch::channel(0_u64);
        let event_sender = filesystem_updates.clone();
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
        tokio::spawn(debounce_draft_events(
            filesystem_update_receiver,
            updates.clone(),
            DRAFT_DOCUMENT_DEBOUNCE,
        ));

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
    use std::time::Duration;

    use rstest::rstest;
    use tokio::sync::watch;

    use super::{
        DRAFT_DOCUMENT_DEBOUNCE, debounce_draft_events, is_draft_event_path, notify_draft_change,
    };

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

    #[cfg(unix)]
    #[rstest]
    #[case::canonical_draft_directory(false, true)]
    #[case::symlinked_draft_directory(true, true)]
    fn canonicalized_draft_directory_matches_canonical_event_path(
        #[case] use_symlink: bool,
        #[case] expected_match: bool,
    ) -> std::io::Result<()> {
        use std::os::unix::fs::symlink;

        let temporary_directory = tempfile::tempdir()?;
        let actual_draft_dir = temporary_directory.path().join("draft-root");
        std::fs::create_dir_all(&actual_draft_dir)?;
        let draft_dir = if use_symlink {
            let symlinked_draft_dir = temporary_directory.path().join("draft-link");
            symlink(&actual_draft_dir, &symlinked_draft_dir)?;
            symlinked_draft_dir
        } else {
            actual_draft_dir
        };
        let canonical_draft_dir = std::fs::canonicalize(draft_dir)?;
        let canonical_event_path =
            canonical_draft_dir.join("fixture-owner/fixture-repository/topic.md");

        assert_eq!(
            is_draft_event_path(&canonical_event_path, &canonical_draft_dir),
            expected_match,
        );
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn debounces_draft_events_until_the_trailing_delay_expires() {
        let (filesystem_updates, filesystem_update_receiver) = watch::channel(0_u64);
        let (updates, mut update_receiver) = watch::channel(0_u64);
        tokio::spawn(debounce_draft_events(
            filesystem_update_receiver,
            updates,
            DRAFT_DOCUMENT_DEBOUNCE,
        ));

        filesystem_updates.send_modify(|revision| *revision += 1);
        tokio::task::yield_now().await;
        tokio::time::advance(DRAFT_DOCUMENT_DEBOUNCE / 2).await;
        filesystem_updates.send_modify(|revision| *revision += 1);
        tokio::task::yield_now().await;
        tokio::time::advance(DRAFT_DOCUMENT_DEBOUNCE - Duration::from_millis(1)).await;
        tokio::task::yield_now().await;
        let update_before_trailing_delay = *update_receiver.borrow();
        tokio::time::advance(Duration::from_millis(1)).await;
        update_receiver
            .changed()
            .await
            .expect("debounced update should arrive");
        let update_after_trailing_delay = *update_receiver.borrow_and_update();

        assert_eq!(
            (update_before_trailing_delay, update_after_trailing_delay),
            (0, 1)
        );
    }
}
