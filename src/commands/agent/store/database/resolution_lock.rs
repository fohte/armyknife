use std::fs::{self, OpenOptions};
use std::path::Path;

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

use crate::shared::file_lock::LockedFile;

pub(super) fn lock_resolution_file(
    sessions_dir: &Path,
    lock_directory: &str,
    key: &str,
) -> Result<LockedFile> {
    let key_hash = Sha256::digest(key.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join("");
    lock_file(sessions_dir, lock_directory, &format!("{key_hash}.lock"))
}

pub(super) fn lock_file(
    sessions_dir: &Path,
    lock_directory: &str,
    file_name: &str,
) -> Result<LockedFile> {
    let lock_dir = sessions_dir.join(lock_directory);
    fs::create_dir_all(&lock_dir)
        .with_context(|| format!("creating lock directory {}", lock_dir.display()))?;
    // Stable lock files avoid a deletion race between waiting clients.
    let lock_path = lock_dir.join(file_name);
    let lock_file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .with_context(|| format!("opening lock file {}", lock_path.display()))?;
    lock_file
        .lock()
        .with_context(|| format!("locking file {}", lock_path.display()))?;
    Ok(LockedFile::new(lock_file))
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;

    use super::lock_file;

    #[test]
    fn unlocks_while_a_cloned_file_descriptor_remains_open() {
        let directory = tempfile::tempdir().unwrap();
        let locked_file = lock_file(directory.path(), "locks", "fixture.lock").unwrap();
        let cloned_file = locked_file.try_clone().unwrap();
        drop(locked_file);

        let probe = OpenOptions::new()
            .write(true)
            .open(directory.path().join("locks/fixture.lock"))
            .unwrap();
        assert_eq!(
            probe
                .try_lock()
                .map_err(|error| std::io::Error::from(error).kind()),
            Ok(()),
        );

        drop(cloned_file);
    }
}
