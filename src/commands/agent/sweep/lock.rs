//! File locks that keep sweep processes from acting on the same sessions at
//! once.

use std::fs::{self, File, TryLockError};
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::shared::file_lock::LockedFile;

/// Held while sessions are acted on: by a one-shot run for its whole length,
/// and by the daemon for each wake-up.
pub(super) async fn lock_pass(sessions_dir: &Path) -> Result<LockedFile> {
    let file = open(sessions_dir, "sweep.lock")?;
    // The holder may be a whole sweep run, too long to block a runtime thread.
    let file = tokio::task::spawn_blocking(move || file.lock().map(|()| file))
        .await?
        .context("locking the sweep pass")?;
    Ok(LockedFile::new(file))
}

/// Held for the daemon's whole life so that only one runs.
pub(super) fn lock_daemon(sessions_dir: &Path) -> Result<LockedFile> {
    let file = open(sessions_dir, "sweep-daemon.lock")?;
    match file.try_lock() {
        Ok(()) => Ok(LockedFile::new(file)),
        Err(TryLockError::WouldBlock) => bail!("another sweep daemon is already running"),
        Err(TryLockError::Error(error)) => Err(error).context("locking the sweep daemon"),
    }
}

fn open(sessions_dir: &Path, name: &str) -> Result<File> {
    fs::create_dir_all(sessions_dir)
        .with_context(|| format!("creating sessions dir {}", sessions_dir.display()))?;
    let path = sessions_dir.join(name);
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use tempfile::TempDir;

    use super::*;

    #[rstest]
    #[tokio::test]
    async fn waits_for_a_pass_without_blocking_the_runtime() {
        let dir = TempDir::new().unwrap();
        let first = lock_pass(dir.path()).await.unwrap();

        // The release runs on the runtime's only thread, so this hangs if the
        // wait blocks it.
        let (second, ()) = tokio::join!(lock_pass(dir.path()), async { drop(first) });
        let second_result = second.map(drop).map_err(|error| error.to_string());

        assert_eq!(second_result, Ok(()));
    }

    #[rstest]
    #[tokio::test]
    async fn unlocks_a_pass_while_a_cloned_descriptor_remains_open() {
        let dir = TempDir::new().unwrap();
        let lock = lock_pass(dir.path()).await.unwrap();
        let cloned_file = lock.try_clone().unwrap();
        drop(lock);

        let probe = File::options()
            .write(true)
            .open(dir.path().join("sweep.lock"))
            .unwrap();
        let probe_is_unlocked = probe.try_lock().is_ok();

        assert_eq!(
            (probe_is_unlocked, cloned_file.metadata().is_ok()),
            (true, true),
        );
    }

    #[rstest]
    fn allows_one_daemon_at_a_time() {
        let dir = TempDir::new().unwrap();
        let try_lock = || {
            lock_daemon(dir.path())
                .map(drop)
                .map_err(|error| error.to_string())
        };
        let first = lock_daemon(dir.path()).unwrap();
        let cloned_file = first.try_clone().unwrap();

        let while_held = try_lock();
        drop(first);
        let after_release = try_lock();

        assert_eq!(
            (while_held, after_release, cloned_file.metadata().is_ok()),
            (
                Err("another sweep daemon is already running".to_string()),
                Ok(()),
                true,
            ),
        );
    }
}
