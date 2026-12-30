//! Marks a linked worktree while an agent session is being launched in it, as
//! the worktree looks unused until the agent's hooks record the session.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context, bail};

use crate::shared::file_lock::LockedFile;

use super::cmd::run_git;
use super::error::Result;
use super::file_lock::{open_lock_file, try_lock_exclusive, unlock};

const MARKER_FILE_NAME: &str = "armyknife-launching";
/// How long a finished launch still counts, to cover the delay before its
/// session is recorded.
const GRACE_PERIOD: Duration = Duration::from_secs(60);

/// Administrative directory (`<common-dir>/worktrees/<name>`) of the linked
/// worktree at `worktree_path`.
pub(crate) fn worktree_git_dir(worktree_path: &Path) -> Result<PathBuf> {
    let git_entry = worktree_path.join(".git");
    let git_entry_metadata = std::fs::metadata(&git_entry).with_context(|| {
        format!(
            "Failed to inspect linked worktree metadata at '{}'",
            git_entry.display()
        )
    })?;
    if !git_entry_metadata.is_file() {
        bail!(
            "Expected linked worktree metadata file at '{}'",
            git_entry.display()
        );
    }

    let git_dir = run_git(worktree_path, ["rev-parse", "--absolute-git-dir"])
        .context("Failed to resolve linked worktree Git directory")?;
    Ok(PathBuf::from(git_dir))
}

/// Locked while a launch runs. Dropping it without [`Self::finish`] removes the
/// marker, so a failed launch can be retried at once.
pub(crate) struct WorktreeLaunchMarker {
    file: LockedFile,
    path: PathBuf,
    finished: bool,
}

impl WorktreeLaunchMarker {
    pub(crate) fn place(git_dir: &Path) -> Result<Self> {
        let path = git_dir.join(MARKER_FILE_NAME);
        let file = open_lock_file(&path, "worktree launch marker")?;
        if !try_lock_exclusive(&file)
            .with_context(|| format!("Failed to lock {}", path.display()))?
        {
            bail!("Another launch holds {}", path.display());
        }
        let file = LockedFile::new(file);
        // A leftover file keeps its old mtime; refresh it so that this launch
        // still gets the grace period if it is killed.
        file.set_modified(SystemTime::now())
            .with_context(|| format!("Failed to update {}", path.display()))?;
        Ok(Self {
            file,
            path,
            finished: false,
        })
    }

    /// Starts the grace period of a launch that succeeded.
    pub(crate) fn finish(mut self) {
        self.finished = true;
        if let Err(error) = self.file.set_modified(SystemTime::now()) {
            eprintln!("warning: failed to update {}: {error}", self.path.display());
        }
    }
}

impl Drop for WorktreeLaunchMarker {
    fn drop(&mut self) {
        if !self.finished
            && let Err(error) = std::fs::remove_file(&self.path)
        {
            eprintln!("warning: failed to remove {}: {error}", self.path.display());
        }
    }
}

/// Whether a launch in the worktree of `git_dir` is running or has just finished.
pub(crate) fn has_recent_launch(git_dir: &Path) -> Result<bool> {
    let path = git_dir.join(MARKER_FILE_NAME);
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(error).with_context(|| format!("Failed to open {}", path.display()));
        }
    };
    if !try_lock_exclusive(&file).with_context(|| format!("Failed to lock {}", path.display()))? {
        return Ok(true);
    }
    let modified = file.metadata().and_then(|metadata| metadata.modified());
    unlock(&file);
    let modified = modified.with_context(|| format!("Failed to read {}", path.display()))?;
    Ok(modified.elapsed().unwrap_or_default() <= GRACE_PERIOD)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[derive(Clone, Copy)]
    enum InvalidWorktree {
        MissingDirectory,
        MissingMetadata,
        MetadataIsDirectory,
    }

    #[rstest]
    #[case::missing_directory(
        InvalidWorktree::MissingDirectory,
        "Failed to inspect linked worktree metadata at '<worktree>/.git'"
    )]
    #[case::missing_metadata(
        InvalidWorktree::MissingMetadata,
        "Failed to inspect linked worktree metadata at '<worktree>/.git'"
    )]
    #[case::metadata_is_directory(
        InvalidWorktree::MetadataIsDirectory,
        "Expected linked worktree metadata file at '<worktree>/.git'"
    )]
    fn refuses_unusable_worktrees_before_running_git(
        #[case] invalid_worktree: InvalidWorktree,
        #[case] expected_error: &str,
    ) {
        let parent = tempfile::tempdir().unwrap();
        let worktree_path = match invalid_worktree {
            InvalidWorktree::MissingDirectory => parent.path().join("missing-worktree"),
            InvalidWorktree::MissingMetadata | InvalidWorktree::MetadataIsDirectory => {
                let path = parent.path().join("worktree");
                std::fs::create_dir(&path).unwrap();
                if matches!(invalid_worktree, InvalidWorktree::MetadataIsDirectory) {
                    std::fs::create_dir(path.join(".git")).unwrap();
                }
                path
            }
        };

        let result = worktree_git_dir(&worktree_path)
            .err()
            .map(|error| error.to_string())
            .map(|error| error.replace(worktree_path.to_string_lossy().as_ref(), "<worktree>"));

        assert_eq!(result, Some(expected_error.to_string()));
    }

    enum Launch {
        Absent,
        Running,
        Finished,
        Expired,
        Failed,
    }

    #[rstest]
    #[case::never_launched(Launch::Absent, false)]
    #[case::running_past_the_grace_period(Launch::Running, true)]
    #[case::just_finished_after_a_long_launch(Launch::Finished, true)]
    #[case::finished_long_ago(Launch::Expired, false)]
    #[case::failed(Launch::Failed, false)]
    fn detects_a_recent_launch(#[case] launch: Launch, #[case] expected: bool) {
        let git_dir = tempfile::tempdir().unwrap();
        let place = || WorktreeLaunchMarker::place(git_dir.path()).unwrap();
        // An aged marker only counts through its lock or a later `finish`.
        let age = || {
            open_lock_file(&git_dir.path().join(MARKER_FILE_NAME), "test")
                .unwrap()
                .set_modified(SystemTime::now() - GRACE_PERIOD - Duration::from_secs(1))
                .unwrap();
        };
        let _running = match launch {
            Launch::Absent => None,
            Launch::Running => {
                let marker = place();
                age();
                Some(marker)
            }
            Launch::Finished => {
                let marker = place();
                age();
                marker.finish();
                None
            }
            Launch::Expired => {
                place().finish();
                age();
                None
            }
            Launch::Failed => {
                drop(place());
                None
            }
        };

        assert_eq!(has_recent_launch(git_dir.path()).unwrap(), expected);
    }

    #[test]
    fn a_second_launch_leaves_the_running_marker_in_place() {
        let git_dir = tempfile::tempdir().unwrap();
        let _running = WorktreeLaunchMarker::place(git_dir.path()).unwrap();

        let second = WorktreeLaunchMarker::place(git_dir.path()).map(|_| ());

        assert_eq!(
            (second.is_err(), has_recent_launch(git_dir.path()).unwrap()),
            (true, true),
        );
    }

    #[test]
    fn finish_unlocks_marker_while_a_cloned_file_descriptor_remains_open() {
        let git_dir = tempfile::tempdir().unwrap();
        let marker = WorktreeLaunchMarker::place(git_dir.path()).unwrap();
        let cloned_file = marker.file.try_clone().unwrap();

        marker.finish();
        cloned_file
            .set_modified(SystemTime::now() - GRACE_PERIOD - Duration::from_secs(1))
            .unwrap();

        assert!(!has_recent_launch(git_dir.path()).unwrap());
    }

    #[test]
    fn drop_unlocks_marker_while_a_cloned_file_descriptor_remains_open() {
        let git_dir = tempfile::tempdir().unwrap();
        let marker = WorktreeLaunchMarker::place(git_dir.path()).unwrap();
        let cloned_file = marker.file.try_clone().unwrap();
        let probe = File::open(&marker.path).unwrap();

        drop(marker);

        assert!(try_lock_exclusive(&probe).unwrap());
        drop(cloned_file);
    }
}
