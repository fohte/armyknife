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
    let (removed, would_remove) = bg_tasks::cleanup_empty_session_dirs(tasks_root, dry_run)?;
    Ok(Report {
        removed,
        would_remove,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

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
        fs::write(populated_dir.join("task.pending"), "{}").expect("pending marker");

        assert_eq!(
            (
                remove_empty_bg_task_dirs_in(tasks_root.path(), false).expect("sweep pass"),
                empty_dir.exists(),
                populated_dir.exists(),
            ),
            (
                Report {
                    removed: 1,
                    would_remove: 0,
                },
                false,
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
}
