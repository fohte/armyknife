use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use anyhow::{Context, Result};

pub(super) struct FileLock {
    _file: File,
}

impl FileLock {
    pub(super) fn acquire(path: &Path, on_wait: impl FnOnce()) -> Result<Self> {
        let file = open_lock_file(path)?;
        if try_lock_file(&file).with_context(|| format!("failed to lock {}", path.display()))? {
            return Ok(Self { _file: file });
        }
        on_wait();
        lock_file(&file).with_context(|| format!("failed to lock {}", path.display()))?;
        Ok(Self { _file: file })
    }

    pub(super) fn try_acquire(path: &Path) -> Result<Option<Self>> {
        let file = open_lock_file(path)?;
        if try_lock_file(&file).with_context(|| format!("failed to lock {}", path.display()))? {
            Ok(Some(Self { _file: file }))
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
