use std::cmp::Ordering;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context, Result};

use super::lock::FileLock;
use crate::shared::dirs;

const BIN_NAME: &str = "a";
const PREVIOUS_VERSIONS_TO_KEEP: usize = 3;
const INSTALL_LOCATION_FILE: &str = ".install-location.json";

#[derive(serde::Deserialize, serde::Serialize)]
struct StoredInstallLocation {
    executable: PathBuf,
    version: String,
    #[serde(default)]
    pending_version: Option<String>,
}

pub(super) struct InstallLocation {
    pub(super) executable: PathBuf,
    pub(super) version: Option<String>,
}

pub(super) fn versions_dir() -> Result<PathBuf> {
    dirs::armyknife_state_dir()
        .map(|path| path.join("versions").join(self_update::get_target()))
        .context("could not determine the armyknife state directory")
}

pub(super) fn validate_version(version: &str) -> Result<&str> {
    let version = version.strip_prefix('v').unwrap_or(version);
    anyhow::ensure!(
        !version.is_empty()
            && version
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+')),
        "invalid version `{version}`"
    );
    self_update::version::bump_is_greater(version, version)
        .with_context(|| format!("invalid semantic version `{version}`"))?;
    Ok(version)
}

pub(super) fn versioned_binary_path(root: &Path, version: &str) -> Result<PathBuf> {
    Ok(root
        .join(validate_version(version)?)
        .join(format!("{BIN_NAME}{}", std::env::consts::EXE_SUFFIX)))
}

pub(super) fn installed_version(executable: &Path) -> Result<String> {
    let output = crate::shared::command::new(executable)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .with_context(|| {
            format!(
                "failed to read installed version from {}",
                executable.display()
            )
        })?;
    anyhow::ensure!(
        output.status.success(),
        "failed to read installed version from {}",
        executable.display()
    );
    let output = String::from_utf8_lossy(&output.stdout);
    let version = output
        .split_whitespace()
        .last()
        .context("installed binary returned an invalid version string")?;
    Ok(validate_version(version)?.to_owned())
}

pub(super) fn verified_installed_version(root: &Path, executable: &Path) -> Result<String> {
    if let Some(version) = matching_kept_version(root, executable)? {
        return Ok(version);
    }
    installed_version(executable).with_context(|| {
        format!(
            "could not verify the installed executable version from {}",
            executable.display()
        )
    })
}

fn matching_kept_version(root: &Path, executable: &Path) -> Result<Option<String>> {
    let executable_contents = fs::read(executable).with_context(|| {
        format!(
            "failed to read installed executable {}",
            executable.display()
        )
    })?;
    let mut matched_version = None;
    for version in stored_versions(root)? {
        let candidate = versioned_binary_path(root, &version)?;
        let Ok(candidate_contents) = fs::read(candidate) else {
            continue;
        };
        if candidate_contents == executable_contents {
            if matched_version.is_some() {
                return Ok(None);
            }
            matched_version = Some(version);
        }
    }
    Ok(matched_version)
}

pub(super) fn is_kept_executable(root: &Path, executable: &Path) -> Result<bool> {
    let canonical_root = match fs::canonicalize(root) {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to resolve {}", root.display()));
        }
    };
    let canonical_executable = canonicalize_allow_missing(executable)?;
    Ok(canonical_executable.starts_with(canonical_root))
}

fn canonicalize_allow_missing(path: &Path) -> Result<PathBuf> {
    let mut existing = path.to_owned();
    let mut missing = Vec::new();
    loop {
        match fs::canonicalize(&existing) {
            Ok(mut canonical) => {
                for component in missing.into_iter().rev() {
                    canonical.push(component);
                }
                return Ok(canonical);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let Some(file_name) = existing.file_name() else {
                    return Err(error)
                        .with_context(|| format!("failed to resolve {}", path.display()));
                };
                missing.push(file_name.to_owned());
                if !existing.pop() {
                    return Err(error)
                        .with_context(|| format!("failed to resolve {}", path.display()));
                }
            }
            Err(error) => {
                return Err(error).with_context(|| format!("failed to resolve {}", path.display()));
            }
        }
    }
}

pub(super) fn install_location_recorded(root: &Path) -> Result<bool> {
    match fs::symlink_metadata(root.join(INSTALL_LOCATION_FILE)) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).context("failed to inspect the installed executable location"),
    }
}

pub(super) fn record_active_install_location(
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

pub(super) fn install_location_needs_version_refresh(
    root: &Path,
    executable: &Path,
    version: &str,
) -> Result<bool> {
    let stored = read_install_location(root)?;
    install_location_needs_version_refresh_from(&stored, executable, version)
}

pub(super) fn refresh_install_location_version(
    root: &Path,
    executable: &Path,
    version: &str,
) -> Result<()> {
    let mut stored = read_install_location(root)?;
    if !install_location_needs_version_refresh_from(&stored, executable, version)? {
        return Ok(());
    }
    if canonicalize_allow_missing(&stored.executable)? != canonicalize_allow_missing(executable)? {
        return Ok(());
    }
    let resolved_pending_version = if stored.pending_version.is_some() {
        let Ok(resolved_version) = resolved_install_location_version(root, &stored) else {
            return Ok(());
        };
        Some(resolved_version)
    } else {
        None
    };
    let Ok(installed_version) = verified_installed_version(root, &stored.executable) else {
        return Ok(());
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

pub(super) fn install_location(root: &Path, running_executable: &Path) -> Result<InstallLocation> {
    if !is_kept_executable(root, running_executable)? {
        return Ok(InstallLocation {
            executable: running_executable.to_owned(),
            version: None,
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
    let version = resolved_install_location_version(root, &stored)?;
    Ok(InstallLocation {
        executable: stored.executable,
        version: Some(version),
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
    let candidate_contents = fs::read(candidate)?;
    let installed_contents = match fs::read(&stored.executable) {
        Ok(contents) => Some(contents),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    if installed_contents.as_deref() == Some(candidate_contents.as_slice()) {
        Ok(pending_version)
    } else {
        Ok(validate_version(&stored.version)?.to_owned())
    }
}

pub(super) fn record_install_location(root: &Path, executable: &Path, version: &str) -> Result<()> {
    write_install_location(
        root,
        &StoredInstallLocation {
            executable: executable.to_owned(),
            version: validate_version(version)?.to_owned(),
            pending_version: None,
        },
    )
}

pub(super) fn record_pending_install_location(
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

pub(super) struct UpdateLock {
    _lock: FileLock,
}

impl UpdateLock {
    pub(super) fn acquire(root: &Path) -> Result<Self> {
        Self::acquire_with(root, || {
            eprintln!("Another update is in progress; waiting for it to finish...");
        })
    }

    fn acquire_with(root: &Path, on_wait: impl FnOnce()) -> Result<Self> {
        Ok(Self {
            _lock: FileLock::acquire(&root.join(".lock"), on_wait)?,
        })
    }

    pub(super) fn try_acquire(root: &Path) -> Result<Option<Self>> {
        Ok(FileLock::try_acquire(&root.join(".lock"))?.map(|lock| Self { _lock: lock }))
    }
}

pub(super) fn copy_executable_atomically(source: &Path, destination: &Path) -> Result<()> {
    if source == destination {
        return Ok(());
    }
    let parent = destination
        .parent()
        .context("executable destination has no parent directory")?;
    fs::create_dir_all(parent)?;
    let temp_path = parent.join(format!(
        ".a-update-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let result = (|| {
        let mut source_file = File::open(source)?;
        let metadata = source_file.metadata()?;
        let mut temp_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        io::copy(&mut source_file, &mut temp_file)?;
        temp_file.set_permissions(metadata.permissions())?;
        temp_file.sync_all()?;
        drop(temp_file);
        fs::rename(&temp_path, destination)
            .with_context(|| format!("failed to replace executable at {}", destination.display()))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

fn compare_versions(left: &str, right: &str) -> Result<Ordering> {
    // Its second argument is the candidate, so reverse each pair when deriving the ordering.
    if self_update::version::bump_is_greater(right, left)? {
        return Ok(Ordering::Greater);
    }
    if self_update::version::bump_is_greater(left, right)? {
        return Ok(Ordering::Less);
    }
    Ok(Ordering::Equal)
}

fn sort_versions_descending(versions: &mut Vec<String>) -> Result<()> {
    let mut sorted: Vec<String> = Vec::with_capacity(versions.len());
    for version in versions.drain(..) {
        let mut insertion_index = sorted.len();
        for (index, existing) in sorted.iter().enumerate() {
            if compare_versions(&version, existing)? == Ordering::Greater {
                insertion_index = index;
                break;
            }
        }
        sorted.insert(insertion_index, version);
    }
    *versions = sorted;
    Ok(())
}

fn stored_versions(root: &Path) -> Result<Vec<String>> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read {}", root.display()));
        }
    };
    let mut versions = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Some(version) = entry.file_name().to_str().map(ToOwned::to_owned) else {
            continue;
        };
        if validate_version(&version).is_ok() && versioned_binary_path(root, &version)?.is_file() {
            versions.push(version);
        }
    }
    sort_versions_descending(&mut versions)?;
    Ok(versions)
}

fn retained_versions(
    root: &Path,
    active_version: &str,
    previous_version: &str,
) -> Result<Vec<String>> {
    let active_version = validate_version(active_version)?.to_owned();
    let previous_version = validate_version(previous_version)?.to_owned();
    let versions = stored_versions(root)?;
    let mut retained = vec![active_version.clone()];
    if previous_version != active_version && versions.contains(&previous_version) {
        retained.push(previous_version);
    }
    let other_previous = versions
        .into_iter()
        .filter(|version| !retained.contains(version))
        .take(PREVIOUS_VERSIONS_TO_KEEP.saturating_sub(retained.len().saturating_sub(1)))
        .collect::<Vec<_>>();
    retained.extend(other_previous);
    Ok(retained)
}

pub(super) fn prune_versions(
    root: &Path,
    active_version: &str,
    previous_version: &str,
) -> Result<()> {
    let retained = retained_versions(root, active_version, previous_version)?;
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read {}", root.display()));
        }
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir()
            && !entry
                .file_name()
                .to_str()
                .is_some_and(|version| retained.iter().any(|kept| kept == version))
        {
            fs::remove_dir_all(entry.path()).with_context(|| {
                format!("failed to remove old version {}", entry.path().display())
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use rstest::{fixture, rstest};

    use super::{
        INSTALL_LOCATION_FILE, UpdateLock, copy_executable_atomically, install_location,
        is_kept_executable, prune_versions, record_active_install_location,
        record_install_location, record_pending_install_location, retained_versions,
        validate_version, versioned_binary_path,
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
    #[case::plain_version("1.2.3", Some("1.2.3"))]
    #[case::prefixed_version("v1.2.3", Some("1.2.3"))]
    #[case::path_traversal("../sample", None)]
    fn validates_version_path_components(#[case] value: &str, #[case] expected: Option<&str>) {
        assert_eq!(validate_version(value).ok(), expected);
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
        let metadata_path = root.join(".install-location.json");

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
    fn detects_kept_executable_under_a_symlinked_state_directory() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().unwrap();
        let state = directory.path().join("state");
        let root = state.join("versions").join("target");
        let kept = versioned_binary_path(&root, "1.2.2").unwrap();
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        fs::write(&kept, b"kept").unwrap();
        let state_alias = directory.path().join("state-alias");
        symlink(&state, &state_alias).unwrap();
        let alias_root = state_alias.join("versions").join("target");
        let alias_kept = versioned_binary_path(&alias_root, "1.2.2").unwrap();

        assert!(is_kept_executable(&alias_root, &alias_kept).unwrap());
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
        let metadata_exists = alias_root.join(".install-location.json").exists();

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

    fn write_version(root: &Path, version: &str) {
        let binary = versioned_binary_path(root, version).unwrap();
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        fs::write(binary, version).unwrap();
    }

    #[test]
    fn retains_active_version_previous_version_and_two_newest_others() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        for version in ["0.1.10", "0.1.11", "0.1.12", "0.1.13", "0.1.14"] {
            write_version(root, version);
        }

        assert_eq!(
            retained_versions(root, "0.1.10", "0.1.11").unwrap(),
            vec![
                "0.1.10".to_string(),
                "0.1.11".to_string(),
                "0.1.14".to_string(),
                "0.1.13".to_string(),
            ],
        );
    }

    #[test]
    fn prunes_versions_outside_the_active_and_previous_set() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        for version in ["0.1.10", "0.1.11", "0.1.12", "0.1.13", "0.1.14"] {
            write_version(root, version);
        }
        fs::write(root.join(".lock"), "").unwrap();

        prune_versions(root, "0.1.10", "0.1.11").unwrap();
        let mut actual = fs::read_dir(root)
            .unwrap()
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect::<Vec<_>>();
        actual.sort();

        assert_eq!(
            actual,
            vec![
                ".lock".to_string(),
                "0.1.10".to_string(),
                "0.1.11".to_string(),
                "0.1.13".to_string(),
                "0.1.14".to_string(),
            ],
        );
    }

    #[cfg(unix)]
    #[test]
    fn nonblocking_lock_reports_when_an_update_is_in_progress() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let _lock = UpdateLock::acquire(&root).unwrap();

        assert!(UpdateLock::try_acquire(&root).is_ok_and(|lock| lock.is_none()));
    }

    #[cfg(unix)]
    #[test]
    fn blocking_lock_waits_until_the_current_update_releases_it() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let current_lock = UpdateLock::acquire(&root).unwrap();
        let waiter_root = root.clone();
        let (waiting_sender, waiting_receiver) = mpsc::channel();
        let (acquired_sender, acquired_receiver) = mpsc::channel();
        let waiter = thread::spawn(move || {
            let lock = UpdateLock::acquire_with(&waiter_root, || {
                waiting_sender.send(()).unwrap();
            })
            .unwrap();
            acquired_sender.send(()).unwrap();
            lock
        });

        let wait_was_reported = waiting_receiver
            .recv_timeout(Duration::from_secs(5))
            .is_ok();
        let acquired_before_release = acquired_receiver.try_recv().is_ok();
        drop(current_lock);
        let acquired_after_release = acquired_receiver
            .recv_timeout(Duration::from_secs(5))
            .is_ok();
        let waiter_joined = waiter.join().is_ok();

        assert_eq!(
            (
                wait_was_reported,
                acquired_before_release,
                acquired_after_release,
                waiter_joined,
            ),
            (true, false, true, true),
        );
    }

    #[cfg(unix)]
    #[test]
    fn atomically_replaces_executable_and_preserves_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("candidate");
        let destination = directory.path().join("a");
        fs::write(&source, b"new binary").unwrap();
        fs::write(&destination, b"old binary").unwrap();
        fs::set_permissions(&source, fs::Permissions::from_mode(0o755)).unwrap();

        copy_executable_atomically(&source, &destination).unwrap();

        let actual = (
            fs::read(&destination).unwrap(),
            fs::metadata(&destination).unwrap().permissions().mode() & 0o777,
        );
        assert_eq!(actual, (b"new binary".to_vec(), 0o755));
    }

    #[test]
    fn removes_temporary_copy_when_atomic_replacement_fails() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("candidate");
        let destination = directory.path().join("a");
        fs::write(&source, b"candidate").unwrap();
        fs::create_dir(&destination).unwrap();

        let failed = copy_executable_atomically(&source, &destination).is_err();
        let mut entries = fs::read_dir(directory.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect::<Vec<_>>();
        entries.sort();

        assert_eq!(
            (failed, entries),
            (true, vec!["a".to_string(), "candidate".to_string()]),
        );
    }
}
