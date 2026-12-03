use std::path::{Path, PathBuf};

use anyhow::Result;

use super::super::rejected::{record_manual_rejection, record_manual_update_result};
use super::super::versions::{install_location, installed_version};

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

pub(super) fn record_update_result(
    root: &Path,
    update_install: &UpdateInstall,
    target_version: &str,
    invoked_from_kept: bool,
    installed_executable_existed: bool,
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
