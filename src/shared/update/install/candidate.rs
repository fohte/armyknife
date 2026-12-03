use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

pub(super) fn discard_candidate(candidate: &Path) -> Result<()> {
    match fs::remove_file(candidate) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error)
                .with_context(|| format!("failed to remove candidate {}", candidate.display()));
        }
    }
    if let Some(parent) = candidate.parent() {
        match fs::remove_dir(parent) {
            Ok(()) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::DirectoryNotEmpty
                ) => {}
            Err(error) => {
                return Err(error).with_context(|| {
                    format!(
                        "failed to remove empty candidate directory {}",
                        parent.display()
                    )
                });
            }
        }
    }
    Ok(())
}
