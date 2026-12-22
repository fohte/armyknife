use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use anyhow::{Context, Result};

use crate::shared::file_lock::LockedFile;

pub(super) struct FileLock {
    _file: LockedFile,
}

impl FileLock {
    pub(super) fn acquire(path: &Path, on_wait: impl FnOnce()) -> Result<Self> {
        let file = open_lock_file(path)?;
        if try_lock_file(&file).with_context(|| format!("failed to lock {}", path.display()))? {
            return Ok(Self {
                _file: LockedFile::new(file),
            });
        }
        on_wait();
        lock_file(&file).with_context(|| format!("failed to lock {}", path.display()))?;
        Ok(Self {
            _file: LockedFile::new(file),
        })
    }

    pub(super) fn try_acquire(path: &Path) -> Result<Option<Self>> {
        let file = open_lock_file(path)?;
        if try_lock_file(&file).with_context(|| format!("failed to lock {}", path.display()))? {
            Ok(Some(Self {
                _file: LockedFile::new(file),
            }))
        } else {
            Ok(None)
        }
    }
}

fn open_lock_file(path: &Path) -> Result<File> {
    let parent = path
        .parent()
        .with_context(|| format!("lock file has no parent: {}", path.display()))?;
    fs::create_dir_all(parent)
        .with_context(|| format!("failed to create lock directory {}", parent.display()))?;
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .with_context(|| format!("failed to open lock file {}", path.display()))
}

#[cfg(unix)]
fn lock_file(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    loop {
        // SAFETY: the lock file remains open for the lifetime of FileLock.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(not(unix))]
fn lock_file(_file: &File) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "update locking is supported only on Unix",
    ))
}

#[cfg(unix)]
fn try_lock_file(file: &File) -> io::Result<bool> {
    use std::os::fd::AsRawFd;

    loop {
        // SAFETY: the lock file remains open for the lifetime of FileLock.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(true);
        }
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        if error.kind() == io::ErrorKind::WouldBlock {
            return Ok(false);
        }
        return Err(error);
    }
}

#[cfg(not(unix))]
fn try_lock_file(_file: &File) -> io::Result<bool> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "update locking is supported only on Unix",
    ))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use anyhow::{Context, Result};
    use rstest::rstest;
    use tempfile::TempDir;

    use super::{FileLock, open_lock_file, try_lock_file};

    fn acquire(path: &Path) -> Result<FileLock> {
        FileLock::acquire(path, || {})
    }

    fn try_acquire(path: &Path) -> Result<FileLock> {
        FileLock::try_acquire(path)?.context("expected the update lock to be available")
    }

    #[rstest]
    #[case::acquire(acquire)]
    #[case::try_acquire(try_acquire)]
    fn unlocks_when_a_cloned_file_descriptor_remains_open(
        #[case] acquire_lock: fn(&Path) -> Result<FileLock>,
    ) {
        let dir = TempDir::new().unwrap();
        let lock_path = dir.path().join("update.lock");
        let lock = acquire_lock(&lock_path).unwrap();
        let cloned_file = lock._file.try_clone().unwrap();

        drop(lock);

        let probe = open_lock_file(&lock_path).unwrap();
        assert!(try_lock_file(&probe).unwrap());

        drop(cloned_file);
    }
}
