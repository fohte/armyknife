use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::{
    UpdateLock, canonicalize_allow_missing, files_equal, installed_version, is_kept_executable,
    validate_version, verified_installed_version, versioned_binary_path,
};

const INSTALL_LOCATION_FILE: &str = ".install-location.json";

#[derive(serde::Deserialize, serde::Serialize)]
struct StoredInstallLocation {
    executable: PathBuf,
    version: String,
    #[serde(default)]
    pending_version: Option<String>,
}

pub(in crate::shared::update) struct InstallLocation {
    pub(in crate::shared::update) executable: PathBuf,
    pub(in crate::shared::update) version: Option<String>,
    pub(in crate::shared::update) pending_version: bool,
}

fn install_location_recorded(root: &Path) -> Result<bool> {
    match fs::symlink_metadata(root.join(INSTALL_LOCATION_FILE)) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).context("failed to inspect the installed executable location"),
    }
}

pub(in crate::shared::update) fn record_active_install_location(
    root: &Path,
    executable: &Path,
    version: &str,
) -> Result<()> {
    if install_location_recorded(root)? {
        if !install_location_needs_version_refresh(root, executable, version)?
            || is_kept_executable(root, executable)?
        {
            return Ok(());
        }
        let Some(_lock) = UpdateLock::try_acquire(root)? else {
            return Ok(());
        };
        refresh_install_location_version(root, executable, version)?;
        return Ok(());
    }
    if is_kept_executable(root, executable)? {
        return Ok(());
    }
    let Some(_lock) = UpdateLock::try_acquire(root)? else {
        return Ok(());
    };
    if install_location_recorded(root)? {
        if install_location_needs_version_refresh(root, executable, version)?
            && !is_kept_executable(root, executable)?
        {
            refresh_install_location_version(root, executable, version)?;
        }
        return Ok(());
    }
    record_install_location(root, executable, version)
}

fn install_location_needs_version_refresh(
    root: &Path,
    executable: &Path,
    version: &str,
) -> Result<bool> {
    let stored = read_install_location(root)?;
    install_location_needs_version_refresh_from(&stored, executable, version)
}

fn refresh_install_location_version(root: &Path, executable: &Path, version: &str) -> Result<()> {
    let mut stored = read_install_location(root)?;
    if !install_location_needs_version_refresh_from(&stored, executable, version)? {
        return Ok(());
    }
    if canonicalize_allow_missing(&stored.executable)? != canonicalize_allow_missing(executable)? {
        return Ok(());
    }
    let resolved_pending_version = if stored.pending_version.is_some() {
        Some(resolved_install_location_version(root, &stored)?)
    } else {
        None
    };
    let preferred_version = resolved_pending_version
        .as_deref()
        .or(Some(stored.version.as_str()));
    let Some(installed_version) = verified_installed_version(
        root,
        &stored.executable,
        preferred_version,
        installed_version,
    )?
    else {
        anyhow::bail!(
            "could not verify the installed executable version from {}",
            stored.executable.display()
        );
    };
    stored.version = resolved_pending_version
        .filter(|version| version == &installed_version)
        .unwrap_or(installed_version);
    stored.pending_version = None;
    write_install_location(root, &stored)?;
    Ok(())
}

fn read_install_location(root: &Path) -> Result<StoredInstallLocation> {
    let path = root.join(INSTALL_LOCATION_FILE);
    let contents = fs::read(&path).with_context(|| {
        format!(
            "failed to read the installed executable location from {}",
            path.display()
        )
    })?;
    serde_json::from_slice(&contents).context("installed executable location is invalid")
}

fn install_location_needs_version_refresh_from(
    stored: &StoredInstallLocation,
    executable: &Path,
    version: &str,
) -> Result<bool> {
    if !stored.executable.is_absolute()
        || (stored.pending_version.is_none()
            && validate_version(&stored.version)? == validate_version(version)?)
    {
        return Ok(false);
    }
    Ok(canonicalize_allow_missing(&stored.executable)? == canonicalize_allow_missing(executable)?)
}

pub(in crate::shared::update) fn install_location(
    root: &Path,
    running_executable: &Path,
) -> Result<InstallLocation> {
    if !is_kept_executable(root, running_executable)? {
        return Ok(InstallLocation {
            executable: running_executable.to_owned(),
            version: None,
            pending_version: false,
        });
    }

    let path = root.join(INSTALL_LOCATION_FILE);
    let contents = fs::read(&path).with_context(|| {
        format!(
            "failed to read the installed executable location from {}; run any command once with the installed `a` executable to record its path",
            path.display()
        )
    })?;
    let stored: StoredInstallLocation =
        serde_json::from_slice(&contents).context("installed executable location is invalid")?;
    anyhow::ensure!(
        stored.executable.is_absolute() && !is_kept_executable(root, &stored.executable)?,
        "installed executable location is invalid"
    );
    let has_pending_version = stored.pending_version.is_some();
    let version = resolved_install_location_version(root, &stored)?;
    Ok(InstallLocation {
        executable: stored.executable,
        version: Some(version),
        pending_version: has_pending_version,
    })
}

fn resolved_install_location_version(
    root: &Path,
    stored: &StoredInstallLocation,
) -> Result<String> {
    let Some(pending_version) = &stored.pending_version else {
        return Ok(validate_version(&stored.version)?.to_owned());
    };
    let pending_version = validate_version(pending_version)?.to_owned();
    let candidate = versioned_binary_path(root, &pending_version)?;
    match fs::metadata(&stored.executable) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(validate_version(&stored.version)?.to_owned());
        }
        Err(error) => return Err(error.into()),
    }
    if files_equal(&stored.executable, &candidate)? {
        Ok(pending_version)
    } else {
        Ok(validate_version(&stored.version)?.to_owned())
    }
}

pub(in crate::shared::update) fn record_install_location(
    root: &Path,
    executable: &Path,
    version: &str,
) -> Result<()> {
    write_install_location(
        root,
        &StoredInstallLocation {
            executable: executable.to_owned(),
            version: validate_version(version)?.to_owned(),
            pending_version: None,
        },
    )
}

pub(in crate::shared::update) fn record_pending_install_location(
    root: &Path,
    executable: &Path,
    current_version: &str,
    pending_version: &str,
) -> Result<()> {
    write_install_location(
        root,
        &StoredInstallLocation {
            executable: executable.to_owned(),
            version: validate_version(current_version)?.to_owned(),
            pending_version: Some(validate_version(pending_version)?.to_owned()),
        },
    )
}

fn write_install_location(root: &Path, stored: &StoredInstallLocation) -> Result<()> {
    let path = root.join(INSTALL_LOCATION_FILE);
    fs::create_dir_all(root)?;
    if let Ok(contents) = fs::read(&path)
        && serde_json::from_slice::<StoredInstallLocation>(&contents).is_ok_and(|current| {
            current.executable == stored.executable
                && current.version == stored.version
                && current.pending_version == stored.pending_version
        })
    {
        return Ok(());
    }
    let contents = serde_json::to_vec(stored)
        .context("failed to serialize the installed executable location")?;
    let temp_path = root.join(format!(
        ".install-location-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        file.write_all(&contents)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, &path).with_context(|| {
            format!(
                "failed to replace installed executable location at {}",
                path.display()
            )
        })
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result.context("failed to record the installed executable location")
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use rstest::{fixture, rstest};

    use super::super::{UpdateLock, versioned_binary_path};
    use super::{
        INSTALL_LOCATION_FILE, install_location, record_active_install_location,
        record_install_location, record_pending_install_location,
    };

    struct InstallLocationFixture {
        _directory: tempfile::TempDir,
        root: PathBuf,
        installed: PathBuf,
        kept: PathBuf,
    }

    #[fixture]
    fn install_location_fixture() -> InstallLocationFixture {
        let directory = tempfile::tempdir().unwrap();
        let root = directory
            .path()
            .join("state")
            .join("versions")
            .join("target");
        let installed = directory.path().join("bin").join("a");
        let kept = root.join("1.2.2").join("a");
        fs::create_dir_all(installed.parent().unwrap()).unwrap();
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        fs::write(&installed, b"installed").unwrap();
        fs::write(&kept, b"kept").unwrap();
        InstallLocationFixture {
            _directory: directory,
            root,
            installed,
            kept,
        }
    }

    #[rstest]
    #[case::replacement_not_started(true, false, "1.2.3")]
    #[case::replacement_finished(true, true, "1.2.2")]
    #[case::installed_executable_missing(false, false, "1.2.3")]
    fn resolves_an_interrupted_activation_from_the_installed_binary(
        #[case] installed_executable_exists: bool,
        #[case] replacement_finished: bool,
        #[case] expected_version: &str,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let installed = directory.path().join("bin").join("a");
        let candidate = versioned_binary_path(&root, "1.2.2").unwrap();
        fs::create_dir_all(installed.parent().unwrap()).unwrap();
        fs::create_dir_all(candidate.parent().unwrap()).unwrap();
        fs::write(&candidate, b"new binary").unwrap();
        if installed_executable_exists {
            fs::write(&installed, b"old binary").unwrap();
        }
        if replacement_finished {
            fs::write(&installed, b"new binary").unwrap();
        }
        record_pending_install_location(&root, &installed, "1.2.3", "1.2.2").unwrap();

        let location = install_location(&root, &candidate).unwrap();

        assert_eq!(
            (location.executable, location.version),
            (installed, Some(expected_version.to_string())),
        );
    }

    #[rstest]
    #[case::replacement_not_started("1.2.3", b"old binary", "1.2.3")]
    #[case::replacement_completed_after_old_process_started("1.2.3", b"new binary", "1.2.2")]
    #[case::installed_version_differs_from_stale_metadata("1.2.3", b"other binary", "1.2.4")]
    fn resolves_pending_location_from_the_installed_contents(
        #[case] running_version: &str,
        #[case] installed_contents: &[u8],
        #[case] expected_version: &str,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let installed = directory.path().join("bin").join("a");
        let old_candidate = versioned_binary_path(&root, "1.2.3").unwrap();
        let pending_candidate = versioned_binary_path(&root, "1.2.2").unwrap();
        let other_candidate = versioned_binary_path(&root, "1.2.4").unwrap();
        fs::create_dir_all(installed.parent().unwrap()).unwrap();
        fs::create_dir_all(old_candidate.parent().unwrap()).unwrap();
        fs::create_dir_all(pending_candidate.parent().unwrap()).unwrap();
        fs::create_dir_all(other_candidate.parent().unwrap()).unwrap();
        fs::write(&old_candidate, b"old binary").unwrap();
        fs::write(&pending_candidate, b"new binary").unwrap();
        fs::write(&other_candidate, b"other binary").unwrap();
        fs::write(&installed, installed_contents).unwrap();
        record_pending_install_location(&root, &installed, "1.2.3", "1.2.2").unwrap();

        let result = record_active_install_location(&root, &installed, running_version);
        let metadata = serde_json::from_slice::<serde_json::Value>(
            &fs::read(root.join(INSTALL_LOCATION_FILE)).unwrap(),
        )
        .unwrap();

        assert_eq!(
            (result.is_ok(), metadata),
            (
                true,
                serde_json::json!({
                    "executable": installed.to_string_lossy(),
                    "version": expected_version,
                    "pending_version": null,
                }),
            ),
        );
    }

    #[test]
    fn explains_how_to_record_a_missing_install_location() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let kept = versioned_binary_path(&root, "1.2.2").unwrap();
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        fs::write(&kept, b"kept").unwrap();
        let metadata_path = root.join(INSTALL_LOCATION_FILE);

        let error = install_location(&root, &kept)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default()
            .replace(
                &metadata_path.to_string_lossy().to_string(),
                "<metadata-path>",
            );

        assert_eq!(
            error,
            "failed to read the installed executable location from <metadata-path>; run any command once with the installed `a` executable to record its path",
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_a_recorded_install_location_symlinked_into_the_kept_versions_directory() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let kept = versioned_binary_path(&root, "1.2.2").unwrap();
        let installed_alias = directory.path().join("bin").join("a");
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        fs::create_dir_all(installed_alias.parent().unwrap()).unwrap();
        fs::write(&kept, b"kept").unwrap();
        symlink(&kept, &installed_alias).unwrap();
        record_install_location(&root, &installed_alias, "1.2.3").unwrap();

        let error = install_location(&root, &kept)
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();

        assert_eq!(error, "installed executable location is invalid");
    }

    #[rstest]
    fn records_the_installed_executable_on_first_launch(
        install_location_fixture: InstallLocationFixture,
    ) {
        let result = record_active_install_location(
            &install_location_fixture.root,
            &install_location_fixture.installed,
            "1.2.3",
        );
        let location = install_location(
            &install_location_fixture.root,
            &install_location_fixture.kept,
        )
        .unwrap();

        assert_eq!(
            (result.is_ok(), location.executable, location.version),
            (
                true,
                install_location_fixture.installed,
                Some("1.2.3".to_string())
            ),
        );
    }

    #[cfg(unix)]
    #[rstest]
    fn refreshes_version_when_recorded_path_resolves_to_running_executable(
        install_location_fixture: InstallLocationFixture,
    ) {
        use std::os::unix::fs::symlink;

        let recorded_alias = install_location_fixture
            ._directory
            .path()
            .join("installed-alias");
        let current_version =
            versioned_binary_path(&install_location_fixture.root, "1.2.3").unwrap();
        fs::create_dir_all(current_version.parent().unwrap()).unwrap();
        fs::write(&current_version, b"installed").unwrap();
        symlink(&install_location_fixture.installed, &recorded_alias).unwrap();
        record_install_location(&install_location_fixture.root, &recorded_alias, "1.2.2").unwrap();

        let result = record_active_install_location(
            &install_location_fixture.root,
            &install_location_fixture.installed,
            "1.2.3",
        );
        let location = install_location(
            &install_location_fixture.root,
            &install_location_fixture.kept,
        )
        .unwrap();

        assert_eq!(
            (result.is_ok(), location.executable, location.version),
            (true, recorded_alias, Some("1.2.3".to_string())),
        );
    }

    #[rstest]
    fn does_not_refresh_recorded_version_while_an_update_lock_is_held(
        install_location_fixture: InstallLocationFixture,
    ) {
        record_install_location(
            &install_location_fixture.root,
            &install_location_fixture.installed,
            "1.2.2",
        )
        .unwrap();
        let _lock = UpdateLock::acquire(&install_location_fixture.root).unwrap();

        let result = record_active_install_location(
            &install_location_fixture.root,
            &install_location_fixture.installed,
            "1.2.3",
        );
        let location = install_location(
            &install_location_fixture.root,
            &install_location_fixture.kept,
        )
        .unwrap();

        assert_eq!(
            (result.is_ok(), location.executable, location.version),
            (
                true,
                install_location_fixture.installed,
                Some("1.2.2".to_string())
            ),
        );
    }

    #[cfg(unix)]
    #[rstest]
    fn does_not_record_a_kept_executable_when_state_path_uses_a_symlink(
        install_location_fixture: InstallLocationFixture,
    ) {
        use std::os::unix::fs::symlink;

        let state_alias = install_location_fixture
            ._directory
            .path()
            .join("state-alias");
        symlink(
            install_location_fixture.root.ancestors().nth(2).unwrap(),
            &state_alias,
        )
        .unwrap();
        let alias_root = state_alias.join("versions").join("target");
        let alias_kept = alias_root.join("1.2.2").join("a");

        let result = record_active_install_location(&alias_root, &alias_kept, "1.2.2");
        let metadata_exists = alias_root.join(INSTALL_LOCATION_FILE).exists();

        assert_eq!((result.is_ok(), metadata_exists), (true, false));
    }

    #[rstest]
    fn does_not_redirect_recorded_install_location_to_a_secondary_executable(
        install_location_fixture: InstallLocationFixture,
    ) {
        record_install_location(
            &install_location_fixture.root,
            &install_location_fixture.installed,
            "1.2.3",
        )
        .unwrap();
        let secondary = install_location_fixture
            ._directory
            .path()
            .join("secondary")
            .join("a");
        fs::create_dir_all(secondary.parent().unwrap()).unwrap();
        fs::write(&secondary, b"secondary").unwrap();

        let result =
            record_active_install_location(&install_location_fixture.root, &secondary, "1.2.2");
        let location = install_location(
            &install_location_fixture.root,
            &install_location_fixture.kept,
        )
        .unwrap();

        assert_eq!(
            (result.is_ok(), location.executable, location.version),
            (
                true,
                install_location_fixture.installed,
                Some("1.2.3".to_string())
            ),
        );
    }

    #[rstest]
    fn preserves_pending_location_while_an_update_lock_is_held(
        install_location_fixture: InstallLocationFixture,
    ) {
        record_pending_install_location(
            &install_location_fixture.root,
            &install_location_fixture.installed,
            "1.2.3",
            "1.2.2",
        )
        .unwrap();
        let _lock = UpdateLock::acquire(&install_location_fixture.root).unwrap();

        let result = record_active_install_location(
            &install_location_fixture.root,
            &install_location_fixture.installed,
            "1.2.4",
        );
        let location = serde_json::from_slice::<serde_json::Value>(
            &fs::read(install_location_fixture.root.join(INSTALL_LOCATION_FILE)).unwrap(),
        )
        .unwrap();

        assert_eq!(
            (result.is_ok(), location),
            (
                true,
                serde_json::json!({
                    "executable": install_location_fixture.installed.to_string_lossy(),
                    "version": "1.2.3",
                    "pending_version": "1.2.2",
                }),
            ),
        );
    }

    #[rstest]
    fn does_not_create_first_install_location_while_an_update_lock_is_held(
        install_location_fixture: InstallLocationFixture,
    ) {
        let _lock = UpdateLock::acquire(&install_location_fixture.root).unwrap();

        let result = record_active_install_location(
            &install_location_fixture.root,
            &install_location_fixture.installed,
            "1.2.3",
        );
        let metadata_exists = install_location_fixture
            .root
            .join(INSTALL_LOCATION_FILE)
            .exists();

        assert_eq!((result.is_ok(), metadata_exists), (true, false));
    }
}
