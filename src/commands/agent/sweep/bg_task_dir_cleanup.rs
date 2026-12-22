use std::path::Path;

use anyhow::Result;

use super::super::bg_tasks;

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Report {
    pub removed: usize,
    pub would_remove: usize,
}

pub(super) fn remove_empty_bg_task_dirs(dry_run: bool) -> Result<Report> {
    let tasks_root = bg_tasks::tasks_dir()?;
    remove_empty_bg_task_dirs_in(&tasks_root, dry_run)
}

fn remove_empty_bg_task_dirs_in(tasks_root: &Path, dry_run: bool) -> Result<Report> {
    let count = bg_tasks::cleanup_empty_session_dirs(tasks_root, dry_run)?;
    Ok(if dry_run {
        Report {
            would_remove: count,
            ..Report::default()
        }
    } else {
        Report {
            removed: count,
            ..Report::default()
        }
    })
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File, FileTimes};
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::{Report, remove_empty_bg_task_dirs_in};

    #[fixture]
    fn tasks_root() -> TempDir {
        TempDir::new().expect("task registry root")
    }

    fn create_session_dir(root: &Path, name: &str) -> std::path::PathBuf {
        let path = root.join(name);
        fs::create_dir(&path).expect("session directory");
        path
    }

    #[rstest]
    fn sweep_removes_only_empty_session_directories(tasks_root: TempDir) {
        let empty_dir = create_session_dir(
            tasks_root.path(),
            &crate::shared::hex::encode(b"empty-session"),
        );
        let populated_dir = create_session_dir(
            tasks_root.path(),
            &crate::shared::hex::encode(b"populated-session"),
        );
        let non_session_dir = create_session_dir(tasks_root.path(), "not-a-session");
        let symlink_target = create_session_dir(tasks_root.path(), "symlink-target");
        let symlink_path = tasks_root
            .path()
            .join(crate::shared::hex::encode(b"symlink-session"));
        std::os::unix::fs::symlink(&symlink_target, &symlink_path)
            .expect("session directory symlink");
        fs::write(populated_dir.join("task.pending"), "{}").expect("pending marker");

        assert_eq!(
            (
                remove_empty_bg_task_dirs_in(tasks_root.path(), false).expect("sweep pass"),
                empty_dir.exists(),
                populated_dir.exists(),
                non_session_dir.exists(),
                symlink_path.exists(),
                symlink_target.exists(),
            ),
            (
                Report {
                    removed: 1,
                    would_remove: 0,
                },
                false,
                true,
                true,
                true,
                true,
            ),
        );
    }

    #[rstest]
    fn dry_run_reports_empty_directories_without_removing_them(tasks_root: TempDir) {
        let empty_dir = create_session_dir(
            tasks_root.path(),
            &crate::shared::hex::encode(b"empty-session"),
        );

        assert_eq!(
            (
                remove_empty_bg_task_dirs_in(tasks_root.path(), true).expect("sweep pass"),
                empty_dir.exists(),
            ),
            (
                Report {
                    removed: 0,
                    would_remove: 1,
                },
                true,
            ),
        );
    }

    #[rstest]
    fn dry_run_counts_a_directory_emptied_by_stale_marker_cleanup(tasks_root: TempDir) {
        let session_id = "fixture-session";
        let session_dir = create_session_dir(
            tasks_root.path(),
            &crate::shared::hex::encode(session_id.as_bytes()),
        );
        let marker = session_dir.join("00000000-0000-4000-8000-000000000001.pending");
        fs::write(&marker, "invalid marker").expect("stale marker");
        File::open(&marker)
            .expect("stale marker should be opened")
            .set_times(
                FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(10 * 60)),
            )
            .expect("stale marker time should be set");

        assert_eq!(
            (
                super::super::super::bg_tasks::scan_pending_in_with_cleanup(
                    tasks_root.path(),
                    session_id,
                    false,
                )
                .map(|scan| (scan.pending, scan.stale_cleared))
                .map_err(|error| error.to_string()),
                remove_empty_bg_task_dirs_in(tasks_root.path(), true).expect("sweep pass"),
                session_dir.exists(),
            ),
            (
                Ok((false, true)),
                Report {
                    removed: 0,
                    would_remove: 1,
                },
                true,
            ),
        );
    }
}
