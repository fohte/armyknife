use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::self_check::SelfCheckRejected;
use super::versions::validate_version;

const REJECTED_VERSION_FILE: &str = ".rejected-version";

pub(super) fn record_manual_update_result(
    root: &Path,
    current_version: &str,
    target_version: &str,
    invoked_from_kept: bool,
    track_guard: bool,
    track_update: impl FnOnce(&str, &str),
) -> Result<()> {
    if invoked_from_kept && self_update::version::bump_is_greater(target_version, current_version)?
    {
        record_manual_rejection(root, current_version);
    } else if track_guard {
        track_update(current_version, target_version);
    }
    Ok(())
}

pub(super) fn record_manual_rejection(root: &Path, version: &str) {
    if let Err(error) = write_rejected_version(root, version) {
        eprintln!("Failed to record rejected update version; manual action is required: {error}");
    }
}

pub(super) fn record_auto_rejection(root: &Path, version: &str, error: &anyhow::Error) {
    if error.downcast_ref::<SelfCheckRejected>().is_some()
        && let Err(marker_error) = write_rejected_version(root, version)
    {
        eprintln!("Failed to record rejected update version: {marker_error}");
    }
}

pub(super) fn rejected_version(root: &Path) -> Option<String> {
    fs::read_to_string(rejected_version_path(root))
        .ok()
        .map(|version| version.trim().to_owned())
        .filter(|version| !version.is_empty())
}

pub(super) fn is_auto_version_rejected(
    rejected_version: Option<&str>,
    target_version: &str,
) -> Result<bool> {
    let Some(rejected_version) = rejected_version else {
        return Ok(false);
    };
    let Ok(rejected_version) = validate_version(rejected_version) else {
        return Ok(false);
    };
    Ok(!self_update::version::bump_is_greater(
        rejected_version,
        target_version,
    )?)
}

pub(super) fn write_rejected_version(root: &Path, version: &str) -> Result<()> {
    fs::create_dir_all(root).context("failed to create the update state directory")?;
    fs::write(rejected_version_path(root), version)
        .context("failed to record the rejected update version")
}

pub(super) fn clear_rejected_version(root: &Path) {
    if let Err(error) = fs::remove_file(rejected_version_path(root))
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("Failed to clear rejected update version: {error}");
    }
}

fn rejected_version_path(root: &Path) -> PathBuf {
    root.join(REJECTED_VERSION_FILE)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use rstest::{fixture, rstest};

    use super::super::self_check::SelfCheckRejected;
    use super::{
        is_auto_version_rejected, record_auto_rejection, record_manual_update_result,
        rejected_version_path,
    };

    #[fixture]
    fn temp_directory() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[rstest]
    #[case::same_rejected_release(Some("1.2.4"), "1.2.4", true)]
    #[case::older_release(Some("1.2.4"), "1.2.3", true)]
    #[case::new_release(Some("1.2.4"), "1.2.5", false)]
    #[case::no_rejection(None, "1.2.4", false)]
    fn skips_rejected_release_until_a_newer_release_is_available(
        #[case] rejected: Option<&str>,
        #[case] latest: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(
            is_auto_version_rejected(rejected, latest).unwrap(),
            expected
        );
    }

    #[rstest]
    #[case::restoring_from_kept("1.2.3", "1.2.2", true, true, Some("1.2.3"), None)]
    #[case::ordinary_upgrade("1.2.3", "1.2.4", false, true, None, Some(("1.2.3", "1.2.4")))]
    #[case::kept_executable_upgrade("1.2.3", "1.2.4", true, true, None, Some(("1.2.3", "1.2.4")))]
    #[case::forced_upgrade("1.2.3", "1.2.4", false, false, None, None)]
    fn records_manual_update_result(
        #[case] current_version: &str,
        #[case] target_version: &str,
        #[case] invoked_from_kept: bool,
        #[case] track_guard: bool,
        #[case] expected_rejected: Option<&str>,
        #[case] expected_tracked: Option<(&str, &str)>,
        temp_directory: tempfile::TempDir,
    ) {
        let root = temp_directory.path().join("versions");
        let mut tracked = None;

        let result = record_manual_update_result(
            &root,
            current_version,
            target_version,
            invoked_from_kept,
            track_guard,
            |current, target| tracked = Some((current.to_string(), target.to_string())),
        );

        assert_eq!(
            (
                result.is_ok(),
                fs::read_to_string(rejected_version_path(&root)).ok(),
                tracked,
            ),
            (
                true,
                expected_rejected.map(str::to_owned),
                expected_tracked.map(|(current, target)| (current.to_string(), target.to_string())),
            ),
        );
    }

    #[rstest]
    fn keeps_manual_restoration_successful_when_rejection_cannot_be_recorded(
        temp_directory: tempfile::TempDir,
    ) {
        let root = temp_directory.path().join("versions");
        fs::write(&root, "not a directory").unwrap();
        let mut tracked = false;

        let result = record_manual_update_result(&root, "1.2.3", "1.2.2", true, true, |_, _| {
            tracked = true;
        });

        assert_eq!(
            (result.is_ok(), tracked, root.is_file()),
            (true, false, true)
        );
    }

    #[rstest]
    fn records_auto_rejection_after_a_self_check_failure(temp_directory: tempfile::TempDir) {
        let error = anyhow::Error::new(SelfCheckRejected::new("self-check failed"));

        record_auto_rejection(temp_directory.path(), "1.2.4", &error);

        assert_eq!(
            fs::read_to_string(rejected_version_path(temp_directory.path())).unwrap(),
            "1.2.4",
        );
    }

    #[rstest]
    fn leaves_the_rejection_marker_unchanged_for_transient_auto_errors(
        temp_directory: tempfile::TempDir,
    ) {
        let marker = rejected_version_path(temp_directory.path());
        fs::write(&marker, "1.2.5").unwrap();
        let error = anyhow::anyhow!("release download failed");

        record_auto_rejection(temp_directory.path(), "1.2.4", &error);

        assert_eq!(fs::read_to_string(marker).unwrap(), "1.2.5");
    }
}
