use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

use super::super::versions::{
    copy_executable_atomically, files_equal, replaced_binary_path, versioned_binary_path,
};
use super::current::CurrentVersionSource;

pub(super) fn preserve_previous_version(
    install_exe: &Path,
    root: &Path,
    current_version: &str,
    source: CurrentVersionSource,
) -> Result<()> {
    if source == CurrentVersionSource::Unknown {
        copy_executable_atomically(install_exe, &replaced_binary_path(root))?;
        return Ok(());
    }

    let previous = versioned_binary_path(root, current_version)?;
    match fs::symlink_metadata(&previous) {
        Ok(metadata) => {
            anyhow::ensure!(
                metadata.file_type().is_file(),
                "recorded version {current_version} may be stale; refusing to overwrite kept binary at {}",
                previous.display()
            );
            if files_equal(install_exe, &previous)? {
                return Ok(());
            }
            anyhow::ensure!(
                source != CurrentVersionSource::Recorded && source != CurrentVersionSource::Pending,
                "recorded version {current_version} may be stale; refusing to overwrite kept binary at {} because its contents differ from the installed executable",
                previous.display()
            );
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            copy_executable_atomically(install_exe, &previous)?;
        }
        Err(error) => {
            return Err(error)
                .with_context(|| format!("failed to inspect kept binary {}", previous.display()));
        }
    }
    Ok(())
}
