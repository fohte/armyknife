use std::path::{Path, PathBuf};

use anyhow::Result;

use super::super::rejected::{record_manual_rejection, record_manual_update_result};
use super::super::versions::{install_location, installed_version, is_kept_executable};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CurrentVersionSource {
    Verified,
    Recorded,
    Pending,
    Unknown,
}

pub(super) struct UpdateInstall {
    pub(super) executable: PathBuf,
    pub(super) version: String,
    pub(super) source: CurrentVersionSource,
}

pub(super) fn version_source_for_executable(
    root: &Path,
    executable: &Path,
) -> Result<CurrentVersionSource> {
    Ok(if is_kept_executable(root, executable)? {
        CurrentVersionSource::Recorded
    } else {
        CurrentVersionSource::Verified
    })
}

pub(super) fn current_install_for_update<P>(
    root: &Path,
    running_executable: &Path,
    probe: P,
) -> Result<UpdateInstall>
where
    P: FnOnce(&Path, Option<&str>) -> Result<Option<String>>,
{
    let location = install_location(root, running_executable)?;
    let executable = location.executable;
    let Some(recorded_version) = location.version else {
        let version = installed_version(&executable)?;
        return Ok(UpdateInstall {
            executable,
            version,
            source: CurrentVersionSource::Verified,
        });
    };
    if !executable.is_file() {
        return Ok(UpdateInstall {
            executable,
            version: recorded_version,
            source: if location.pending_version {
                CurrentVersionSource::Pending
            } else {
                CurrentVersionSource::Recorded
            },
        });
    }
    match probe(&executable, Some(&recorded_version))? {
        Some(version) => Ok(UpdateInstall {
            executable,
            version,
            source: CurrentVersionSource::Verified,
        }),
        None => Ok(UpdateInstall {
            executable,
            version: recorded_version,
            source: CurrentVersionSource::Unknown,
        }),
    }
}

pub(super) fn current_install_for_auto_update<P>(
    root: &Path,
    running_executable: &Path,
    probe: P,
) -> Result<Option<UpdateInstall>>
where
    P: FnOnce(&Path, Option<&str>) -> Result<Option<String>>,
{
    let update_install = current_install_for_update(root, running_executable, probe)?;
    if matches!(
        update_install.source,
        CurrentVersionSource::Unknown | CurrentVersionSource::Pending
    ) {
        return Ok(None);
    }
    Ok(Some(update_install))
}

pub(super) fn record_update_result(
    root: &Path,
    update_install: &UpdateInstall,
    target_version: &str,
    invoked_from_kept: bool,
    installed_executable_existed: bool,
    track_guard: bool,
    track_update: impl FnOnce(&str, &str),
) -> Result<bool> {
    match update_install.source {
        CurrentVersionSource::Unknown => Ok(true),
        CurrentVersionSource::Pending => Ok(false),
        CurrentVersionSource::Recorded if invoked_from_kept && !installed_executable_existed => {
            record_manual_rejection(root, &update_install.version);
            Ok(false)
        }
        CurrentVersionSource::Verified | CurrentVersionSource::Recorded => {
            record_manual_update_result(
                root,
                &update_install.version,
                target_version,
                invoked_from_kept,
                track_guard,
                track_update,
            )?;
            Ok(false)
        }
    }
}

pub(super) fn target_for_current_request(
    current_version: &str,
    installed_executable_exists: bool,
) -> Option<String> {
    (!installed_executable_exists).then(|| current_version.to_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use rstest::rstest;

    use super::{
        CurrentVersionSource, current_install_for_auto_update, version_source_for_executable,
    };
    use crate::shared::update::versions::{
        record_install_location, record_pending_install_location, verified_installed_version,
    };

    fn verify_installed_version_without_a_probe(
        root: &Path,
        executable: &Path,
        preferred: Option<&str>,
    ) -> anyhow::Result<Option<String>> {
        verified_installed_version(root, executable, preferred, |_| {
            Err(anyhow::anyhow!("version probe timed out"))
        })
    }

    #[rstest]
    #[case::kept_binary(true, CurrentVersionSource::Recorded)]
    #[case::installed_binary(false, CurrentVersionSource::Verified)]
    fn classifies_the_running_binary_for_previous_version_backup(
        #[case] running_from_kept_directory: bool,
        #[case] expected: CurrentVersionSource,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let kept = root.join("1.2.3").join("a");
        let installed = directory.path().join("bin").join("a");
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        fs::create_dir_all(installed.parent().unwrap()).unwrap();
        fs::write(&kept, b"kept").unwrap();
        fs::write(&installed, b"installed").unwrap();
        let executable = if running_from_kept_directory {
            kept
        } else {
            installed
        };

        assert_eq!(
            version_source_for_executable(&root, &executable).unwrap(),
            expected,
        );
    }

    #[test]
    fn uses_a_verified_version_for_auto_update_from_a_kept_binary() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let kept = root.join("1.2.2").join("a");
        let actual = root.join("1.2.3").join("a");
        let installed = directory.path().join("bin").join("a");
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        fs::create_dir_all(actual.parent().unwrap()).unwrap();
        fs::create_dir_all(installed.parent().unwrap()).unwrap();
        fs::write(&kept, b"kept").unwrap();
        fs::write(&actual, b"installed").unwrap();
        fs::write(&installed, b"installed").unwrap();
        record_install_location(&root, &installed, "1.2.2").unwrap();

        let current = current_install_for_auto_update(&root, &kept, |executable, preferred| {
            verify_installed_version_without_a_probe(&root, executable, preferred)
        })
        .unwrap()
        .unwrap();

        assert_eq!(
            (current.executable, current.version, current.source),
            (
                installed,
                "1.2.3".to_string(),
                CurrentVersionSource::Verified,
            ),
        );
    }

    #[rstest]
    #[case::recorded_location(false, Some(CurrentVersionSource::Recorded))]
    #[case::interrupted_activation(true, None)]
    fn handles_missing_install_for_auto_update(
        #[case] pending: bool,
        #[case] expected_source: Option<CurrentVersionSource>,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let kept = root.join("1.2.2").join("a");
        let installed = directory.path().join("bin").join("a");
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        fs::write(&kept, b"kept").unwrap();
        if pending {
            record_pending_install_location(&root, &installed, "1.2.3", "1.2.2").unwrap();
        } else {
            record_install_location(&root, &installed, "1.2.3").unwrap();
        }
        let mut probed = false;

        let current = current_install_for_auto_update(&root, &kept, |_, _| {
            probed = true;
            Ok(None)
        })
        .unwrap();
        let actual = current.map(|current| (current.version, current.source));

        assert_eq!(
            (actual, probed),
            (
                expected_source.map(|source| ("1.2.3".to_string(), source)),
                false,
            ),
        );
    }

    #[test]
    fn skips_auto_update_when_a_kept_binary_cannot_identify_the_install() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let kept = root.join("1.2.2").join("a");
        let installed = directory.path().join("bin").join("a");
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        fs::create_dir_all(installed.parent().unwrap()).unwrap();
        fs::write(&kept, b"kept").unwrap();
        fs::write(&installed, b"unrecognized executable").unwrap();
        record_install_location(&root, &installed, "1.2.3").unwrap();

        let current = current_install_for_auto_update(&root, &kept, |executable, preferred| {
            verify_installed_version_without_a_probe(&root, executable, preferred)
        })
        .unwrap();

        assert!(current.is_none());
    }
}
