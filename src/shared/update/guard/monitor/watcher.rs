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
    let watched_paths = watched_paths_with_canonical_parents(
        &[
            state_dir.join("run-journal.jsonl"),
            state_dir.join(super::super::GUARD_FILE),
            installed_executable.to_owned(),
        ],
        |parent| fs::canonicalize(parent).ok(),
    );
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
    refresh_target_file_watches(
        &mut watcher,
        &[
            state_dir.join("run-journal.jsonl"),
            state_dir.join(super::super::GUARD_FILE),
            installed_executable.to_owned(),
        ],
    )?;
    Ok(watcher)
}

fn watched_paths_with_canonical_parents(
    paths: &[PathBuf],
    canonicalize_parent: impl Fn(&Path) -> Option<PathBuf>,
) -> Vec<PathBuf> {
    let mut watched_paths = paths.to_vec();
    for path in paths {
        let (Some(parent), Some(file_name)) = (path.parent(), path.file_name()) else {
            continue;
        };
        let Some(canonical_parent) = canonicalize_parent(parent) else {
            continue;
        };
        let canonical_path = canonical_parent.join(file_name);
        if !watched_paths.contains(&canonical_path) {
            watched_paths.push(canonical_path);
        }
        for directory in [parent, canonical_parent.as_path()] {
            if !watched_paths.contains(&directory.to_path_buf()) {
                watched_paths.push(directory.to_path_buf());
            }
        }
    }
    watched_paths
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
            match watcher.watch(journal_path, RecursiveMode::NonRecursive) {
                Ok(()) => {}
                Err(error) if matches!(error.kind, notify::ErrorKind::PathNotFound) => {
                    *watched_identity = None;
                    return Ok(());
                }
                Err(error) => return Err(error).context("failed to watch the run journal"),
            }
        }
        *watched_identity = identity;
    }
    Ok(())
}

pub(super) fn refresh_target_file_watches(
    watcher: &mut RecommendedWatcher,
    paths: &[PathBuf],
) -> Result<()> {
    refresh_target_file_watches_with(
        paths,
        |path| fs::metadata(path).map(|metadata| metadata.is_file()),
        |path| watcher.watch(path, RecursiveMode::NonRecursive),
    )
}

fn refresh_target_file_watches_with(
    paths: &[PathBuf],
    target_is_file: impl Fn(&Path) -> io::Result<bool>,
    mut register: impl FnMut(&Path) -> notify::Result<()>,
) -> Result<()> {
    for path in paths {
        match target_is_file(path) {
            Ok(true) => {
                if let Err(error) = register(path)
                    && !matches!(error.kind, notify::ErrorKind::PathNotFound)
                {
                    return Err(error).with_context(|| {
                        format!("failed to watch target file {}", path.display())
                    });
                }
            }
            Ok(false) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("failed to inspect a watched target file"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::{Path, PathBuf};

    use notify::EventKind;
    use notify::event::{AccessKind, AccessMode, DataChange, ModifyKind};
    use rstest::rstest;

    use super::{
        refresh_target_file_watches_with, should_wake_for_event,
        watched_paths_with_canonical_parents,
    };

    #[test]
    fn retries_target_registration_after_a_directory_event_finds_a_recreated_file() {
        let path = PathBuf::from("/state/update-guard.json");
        let exists = Cell::new(false);
        let mut registrations = Vec::new();

        refresh_target_file_watches_with(
            std::slice::from_ref(&path),
            |_| Ok(exists.get()),
            |path| {
                registrations.push(path.to_path_buf());
                Ok(())
            },
        )
        .expect("missing target should be skipped while its parent is watched");
        exists.set(true);
        refresh_target_file_watches_with(
            std::slice::from_ref(&path),
            |_| Ok(exists.get()),
            |path| {
                registrations.push(path.to_path_buf());
                Ok(())
            },
        )
        .expect("recreated target should be watched after the parent event");

        assert_eq!(registrations, vec![path]);
    }

    #[test]
    fn watches_paths_resolved_through_symlinked_parent_directories() {
        let original = vec![
            PathBuf::from("/alias/state/run-journal.jsonl"),
            PathBuf::from("/alias/install/a"),
        ];
        let watched = watched_paths_with_canonical_parents(&original, |parent| match parent {
            path if path == Path::new("/alias/state") => Some(PathBuf::from("/private/state")),
            path if path == Path::new("/alias/install") => Some(PathBuf::from("/private/install")),
            _ => None,
        });

        assert_eq!(
            watched,
            vec![
                PathBuf::from("/alias/state/run-journal.jsonl"),
                PathBuf::from("/alias/install/a"),
                PathBuf::from("/private/state/run-journal.jsonl"),
                PathBuf::from("/alias/state"),
                PathBuf::from("/private/state"),
                PathBuf::from("/private/install/a"),
                PathBuf::from("/alias/install"),
                PathBuf::from("/private/install"),
            ],
        );
    }

    fn watched_paths() -> Vec<PathBuf> {
        [
            "/state",
            "/install",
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
    #[case::state_directory_kqueue_data_change(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        "/state",
        true
    )]
    #[case::install_directory_kqueue_data_change(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        "/install",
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
        assert!(!should_wake_for_event(&kind, &paths, &watched_paths()));
    }
}
