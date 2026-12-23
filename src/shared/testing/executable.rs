//! An executable and the binary about to replace it, for tests of replacement
//! detection.

use std::fs;
use std::path::PathBuf;

use rstest::fixture;
use tempfile::TempDir;

use crate::shared::executable_replacement::ExecutableIdentity;

pub(crate) struct ExecutableReplacement {
    pub(crate) directory: TempDir,
    pub(crate) executable: PathBuf,
    pub(crate) replacement: PathBuf,
    /// Of `executable` before anything replaces it.
    pub(crate) identity: ExecutableIdentity,
}

#[fixture]
pub(crate) fn executable_replacement() -> ExecutableReplacement {
    let directory = tempfile::tempdir().expect("temporary directory should be created");
    let executable = directory.path().join("a");
    let replacement = directory.path().join("a.new");
    fs::write(&executable, "old binary").expect("initial executable should be written");
    fs::write(&replacement, "new binary").expect("replacement should be written");
    let identity = ExecutableIdentity::read(&executable)
        .expect("initial executable identity should be readable");
    ExecutableReplacement {
        directory,
        executable,
        replacement,
        identity,
    }
}
