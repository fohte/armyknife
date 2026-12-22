use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use notify::RecursiveMode;

/// kqueue reports child changes on the parent without names, while file writes need per-file watches.
/// Call after each event, including for already registered paths: file watches bind to an inode, and missing targets are skipped until they exist.
pub(crate) fn register_files_and_directories(
    files: &[PathBuf],
    directories: &[PathBuf],
    mut register: impl FnMut(&Path, RecursiveMode) -> notify::Result<()>,
) -> notify::Result<()> {
    let mut watched_directories = directories.iter().cloned().collect::<BTreeSet<_>>();
    let watched_files = files.iter().cloned().collect::<BTreeSet<_>>();
    for file in files {
        if let Some(parent) = file.parent() {
            watched_directories.insert(parent.to_path_buf());
        }
    }

    for path in watched_directories
        .iter()
        .map(PathBuf::as_path)
        .chain(watched_files.iter().map(PathBuf::as_path))
    {
        match register(path, RecursiveMode::NonRecursive) {
            Ok(()) => {}
            Err(error) if matches!(error.kind, notify::ErrorKind::PathNotFound) => {}
            Err(error) if error.paths.iter().any(|error_path| error_path == path) => {
                return Err(error);
            }
            Err(error) => return Err(error.add_path(path.to_path_buf())),
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use notify::RecursiveMode;

    use super::register_files_and_directories;

    #[test]
    fn registers_each_parent_and_target_non_recursively_and_retries_missing_targets() {
        let temporary = tempfile::tempdir().unwrap();
        let parent = temporary.path().join("documents");
        std::fs::create_dir(&parent).unwrap();
        let first = parent.join("first.md");
        let second = parent.join("second.md");
        let extra_directory = temporary.path().join("extra");
        std::fs::create_dir(&extra_directory).unwrap();
        let files = vec![first.clone(), second.clone()];
        let directories = vec![extra_directory.clone()];
        let mut calls = Vec::new();

        let mut register = |path: &std::path::Path, mode| {
            calls.push((path.to_path_buf(), mode));
            if (path == first || path == second) && !path.exists() {
                return Err(notify::Error::path_not_found());
            }
            Ok(())
        };
        register_files_and_directories(&files, &directories, &mut register).unwrap();
        std::fs::write(&first, "new document").unwrap();
        register_files_and_directories(&files, &directories, &mut register).unwrap();

        let expected = vec![
            (parent.clone(), RecursiveMode::NonRecursive),
            (extra_directory.clone(), RecursiveMode::NonRecursive),
            (first.clone(), RecursiveMode::NonRecursive),
            (second.clone(), RecursiveMode::NonRecursive),
            (parent, RecursiveMode::NonRecursive),
            (extra_directory, RecursiveMode::NonRecursive),
            (first, RecursiveMode::NonRecursive),
            (second, RecursiveMode::NonRecursive),
        ];
        assert_eq!(calls, expected);
    }

    #[test]
    fn returns_registration_errors_other_than_missing_paths() {
        let path = PathBuf::from("/fixture/document.md");
        let error = register_files_and_directories(std::slice::from_ref(&path), &[], |_, _| {
            Err(notify::Error::generic("fixture watcher error"))
        })
        .err()
        .map(|error| {
            (
                matches!(error.kind, notify::ErrorKind::Generic(_)),
                error.paths,
            )
        });

        assert_eq!(
            error,
            Some((true, vec![path.parent().unwrap().to_path_buf()])),
        );
    }
}
