use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use anyhow::{Context, Result};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use super::{GuardWake, JournalFileIdentity};

pub(super) fn journal_watcher(
    state_dir: &Path,
    installed_executable: &Path,
    sender: mpsc::Sender<GuardWake>,
) -> Result<RecommendedWatcher> {
    let watched_paths = [
        state_dir.join("run-journal.jsonl"),
        state_dir.join(super::super::GUARD_FILE),
        installed_executable.to_owned(),
    ];
    let mut watcher =
        notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
            Ok(event) if should_wake_for_event(&event.kind, &event.paths, &watched_paths) => {
                let _ = sender.send(GuardWake::Journal);
            }
            Ok(_) => {}
            Err(error) => {
                let _ = sender.send(GuardWake::WatchError(error.to_string()));
            }
        })?;
    watcher.watch(state_dir, RecursiveMode::NonRecursive)?;
    if let Some(parent) = installed_executable.parent()
        && parent != state_dir
    {
        watcher.watch(parent, RecursiveMode::NonRecursive)?;
    }
    Ok(watcher)
}

fn should_wake_for_event(
    kind: &notify::EventKind,
    paths: &[PathBuf],
    watched_paths: &[PathBuf],
) -> bool {
    !matches!(kind, notify::EventKind::Access(_))
        && paths
            .iter()
            .any(|path| watched_paths.iter().any(|watched| path == watched))
}

pub(super) fn refresh_journal_watch(
    watcher: &mut RecommendedWatcher,
    journal_path: &Path,
    watched_identity: &mut Option<JournalFileIdentity>,
) -> Result<()> {
    let identity = match fs::metadata(journal_path) {
        Ok(metadata) => Some(JournalFileIdentity {
            device: metadata.dev(),
            inode: metadata.ino(),
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).context("failed to inspect the run journal"),
    };
    if identity != *watched_identity {
        if identity.is_some() {
            watcher.watch(journal_path, RecursiveMode::NonRecursive)?;
        }
        *watched_identity = identity;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use notify::EventKind;
    use notify::event::{AccessKind, AccessMode, DataChange, ModifyKind};
    use rstest::rstest;

    use super::should_wake_for_event;

    fn watched_paths() -> Vec<PathBuf> {
        [
            "/state/run-journal.jsonl",
            "/state/update-guard.json",
            "/install/a",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect()
    }

    #[rstest]
    #[case::journal_append(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        "/state/run-journal.jsonl",
        true
    )]
    #[case::guard_state(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        "/state/update-guard.json",
        true
    )]
    #[case::installed_executable(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        "/install/a",
        true
    )]
    #[case::unrelated_file(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        "/state/update-guard.lock",
        false
    )]
    #[case::self_open(
        EventKind::Access(AccessKind::Open(AccessMode::Read)),
        "/state/run-journal.jsonl",
        false
    )]
    fn filters_watcher_events_by_kind_and_path(
        #[case] kind: EventKind,
        #[case] path: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(
            should_wake_for_event(&kind, &[PathBuf::from(path)], &watched_paths()),
            expected,
        );
    }

    #[rstest]
    #[case::no_paths(EventKind::Modify(ModifyKind::Data(DataChange::Any)), Vec::new())]
    #[case::only_unwatched_path(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        vec![PathBuf::from("/state/temporary-file")]
    )]
    fn ignores_events_without_a_watched_path(#[case] kind: EventKind, #[case] paths: Vec<PathBuf>) {
        assert_eq!(
            should_wake_for_event(&kind, &paths, &watched_paths()),
            false
        );
    }
}
