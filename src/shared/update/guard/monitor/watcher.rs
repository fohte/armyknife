use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use anyhow::{Context, Result};
use notify::{RecommendedWatcher, Watcher};

use super::GuardWake;
use crate::shared::file_watch::register_files_and_directories;

pub(super) fn journal_watcher(
    state_dir: &Path,
    installed_executable: &Path,
    sender: mpsc::Sender<GuardWake>,
) -> Result<RecommendedWatcher> {
    let target_paths = [
        state_dir.join("run-journal.jsonl"),
        state_dir.join(super::super::GUARD_FILE),
        installed_executable.to_owned(),
    ];
    let watched_paths =
        watched_paths_with_canonical_parents(&target_paths, |parent| fs::canonicalize(parent).ok());
    let mut watcher =
        notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
            Ok(event) if should_wake_for_event(&event, &watched_paths) => {
                let _ = sender.send(GuardWake::Journal);
            }
            Ok(_) => {}
            Err(error) => {
                let _ = sender.send(GuardWake::WatchError(error.to_string()));
            }
        })?;
    register_target_file_watches(&mut watcher, &target_paths)?;
    Ok(watcher)
}

fn watch_files_and_directories_with_canonical_parents(
    paths: &[PathBuf],
    canonicalize_parent: impl Fn(&Path) -> Option<PathBuf>,
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut files = paths.to_vec();
    let mut directories = Vec::new();
    for path in paths {
        let (Some(parent), Some(file_name)) = (path.parent(), path.file_name()) else {
            continue;
        };
        if !directories.contains(&parent.to_path_buf()) {
            directories.push(parent.to_path_buf());
        }
        let Some(canonical_parent) = canonicalize_parent(parent) else {
            continue;
        };
        let canonical_path = canonical_parent.join(file_name);
        if !files.contains(&canonical_path) {
            files.push(canonical_path);
        }
        if !directories.contains(&canonical_parent) {
            directories.push(canonical_parent);
        }
    }
    (files, directories)
}

fn watched_paths_with_canonical_parents(
    paths: &[PathBuf],
    canonicalize_parent: impl Fn(&Path) -> Option<PathBuf>,
) -> Vec<PathBuf> {
    let (mut files, directories) =
        watch_files_and_directories_with_canonical_parents(paths, canonicalize_parent);
    for directory in directories {
        if !files.contains(&directory) {
            files.push(directory);
        }
    }
    files
}

fn should_wake_for_event(event: &notify::Event, watched_paths: &[PathBuf]) -> bool {
    !matches!(event.kind, notify::EventKind::Access(_))
        && (event.need_rescan()
            || event
                .paths
                .iter()
                .any(|path| watched_paths.iter().any(|watched| path == watched)))
}

pub(super) fn register_target_file_watches(
    watcher: &mut RecommendedWatcher,
    paths: &[PathBuf],
) -> Result<()> {
    let (files, directories) =
        watch_files_and_directories_with_canonical_parents(paths, |parent| {
            fs::canonicalize(parent).ok()
        });
    register_files_and_directories(&files, &directories, |path, mode| watcher.watch(path, mode))
        .context("failed to refresh update guard filesystem watches")
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use notify::EventKind;
    use notify::event::{AccessKind, AccessMode, DataChange, Flag, ModifyKind};
    use rstest::rstest;

    use super::{should_wake_for_event, watched_paths_with_canonical_parents};

    #[test]
    fn watches_paths_resolved_through_symlinked_parent_directories() {
        let original = vec![
            PathBuf::from("/fixture-alias/state/run-journal.jsonl"),
            PathBuf::from("/fixture-alias/install/armyknife"),
        ];
        let watched = watched_paths_with_canonical_parents(&original, |parent| match parent {
            path if path == Path::new("/fixture-alias/state") => {
                Some(PathBuf::from("/fixture-private/state"))
            }
            path if path == Path::new("/fixture-alias/install") => {
                Some(PathBuf::from("/fixture-private/install"))
            }
            _ => None,
        });

        assert_eq!(
            watched,
            vec![
                PathBuf::from("/fixture-alias/state/run-journal.jsonl"),
                PathBuf::from("/fixture-alias/install/armyknife"),
                PathBuf::from("/fixture-private/state/run-journal.jsonl"),
                PathBuf::from("/fixture-private/install/armyknife"),
                PathBuf::from("/fixture-alias/state"),
                PathBuf::from("/fixture-private/state"),
                PathBuf::from("/fixture-alias/install"),
                PathBuf::from("/fixture-private/install"),
            ],
        );
    }

    fn watched_paths() -> Vec<PathBuf> {
        [
            "/fixture/state",
            "/fixture/install",
            "/fixture/state/run-journal.jsonl",
            "/fixture/state/update-guard.json",
            "/fixture/install/armyknife",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect()
    }

    #[rstest]
    #[case::journal_append(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        "/fixture/state/run-journal.jsonl",
        true
    )]
    #[case::guard_state(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        "/fixture/state/update-guard.json",
        true
    )]
    #[case::installed_executable(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        "/fixture/install/armyknife",
        true
    )]
    #[case::state_directory_kqueue_data_change(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        "/fixture/state",
        true
    )]
    #[case::install_directory_kqueue_data_change(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        "/fixture/install",
        true
    )]
    #[case::unrelated_file(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        "/fixture/state/unrelated-lock",
        false
    )]
    #[case::self_open(
        EventKind::Access(AccessKind::Open(AccessMode::Read)),
        "/fixture/state/run-journal.jsonl",
        false
    )]
    fn filters_watcher_events_by_kind_and_path(
        #[case] kind: EventKind,
        #[case] path: &str,
        #[case] expected: bool,
    ) {
        let event = notify::Event::new(kind).add_path(path.into());

        assert_eq!(should_wake_for_event(&event, &watched_paths()), expected);
    }

    #[test]
    fn rescan_events_wake_the_guard_without_a_matching_path() {
        let event = notify::Event::new(EventKind::Other).set_flag(Flag::Rescan);

        assert_eq!(should_wake_for_event(&event, &watched_paths()), true);
    }

    #[rstest]
    #[case::no_paths(EventKind::Modify(ModifyKind::Data(DataChange::Any)), Vec::new())]
    #[case::only_unwatched_path(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        vec![PathBuf::from("/fixture/state/temporary-file")]
    )]
    fn ignores_events_without_a_watched_path(#[case] kind: EventKind, #[case] paths: Vec<PathBuf>) {
        let event = paths
            .into_iter()
            .fold(notify::Event::new(kind), |event, path| event.add_path(path));

        assert_eq!(should_wake_for_event(&event, &watched_paths()), false);
    }
}
