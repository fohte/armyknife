//! File locks that keep sweep processes from acting on the same sessions at
//! once.

use std::fs::{self, File, TryLockError};
use std::path::Path;

use anyhow::{Context, Result};

use crate::shared::file_lock::LockedFile;

/// Held while sessions are acted on: by a one-shot run for its whole length,
/// and by the daemon for each wake-up.
pub(super) async fn lock_pass(sessions_dir: &Path) -> Result<LockedFile> {
    wait_for_lock(open(sessions_dir, "sweep.lock")?)
        .await
        .context("locking the sweep pass")
}

/// Held for the daemon's whole life so that only one runs. A second daemon waits
/// instead of failing, as launchd would otherwise start its own over and over
/// for as long as one run by hand lives.
pub(super) async fn lock_daemon(sessions_dir: &Path) -> Result<LockedFile> {
    let file = open(sessions_dir, "sweep-daemon.lock")?;
    match file.try_lock() {
        Ok(()) => Ok(LockedFile::new(file)),
        Err(TryLockError::WouldBlock) => {
            tracing::info!(event = "agent.sweep.daemon_lock_waiting");
            eprintln!("[armyknife] waiting for the running sweep daemon to end");
            wait_for_lock(file)
                .await
                .context("locking the sweep daemon")
        }
        Err(TryLockError::Error(error)) => Err(error).context("locking the sweep daemon"),
    }
}

async fn wait_for_lock(file: File) -> Result<LockedFile> {
    // The holder may keep the lock too long to block a runtime thread for it.
    Ok(tokio::task::spawn_blocking(move || file.lock().map(|()| LockedFile::new(file))).await??)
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
    use std::pin::pin;
    use std::time::Duration;

    use rstest::rstest;
    use tempfile::TempDir;
    use tokio::time::timeout;

    use super::*;

    #[rstest]
    #[tokio::test]
    async fn waits_for_a_pass_without_blocking_the_runtime() {
        let dir = TempDir::new().unwrap();
        let first = lock_pass(dir.path()).await.unwrap();

        // The release runs on the runtime's only thread, so this hangs if the
        // wait blocks it.
        let (second, ()) = tokio::join!(lock_pass(dir.path()), async { drop(first) });

        assert_eq!(second.map(drop).map_err(|error| error.to_string()), Ok(()));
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
        let probe_is_unlocked = probe
            .try_lock()
            .map_err(|error| std::io::Error::from(error).kind());

        assert_eq!(probe_is_unlocked, Ok(()));
        drop(cloned_file);
    }

    #[rstest]
    #[tokio::test]
    async fn makes_a_second_daemon_wait_for_the_running_one() {
        let dir = TempDir::new().unwrap();
        let first = lock_daemon(dir.path()).await.unwrap();
        // Releasing has to work while a child still shares the file.
        let cloned_file = first.try_clone().unwrap();
        let mut second = pin!(lock_daemon(dir.path()));

        let while_held = timeout(Duration::from_millis(50), &mut second).await;
        drop(first);
        let after_release = second.await;

        assert_eq!(
            (
                while_held.is_err(),
                after_release.map(drop).map_err(|error| error.to_string()),
            ),
            (true, Ok(())),
        );
        drop(cloned_file);
    }
}
