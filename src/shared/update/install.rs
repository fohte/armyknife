use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::cli::UpdateArgs;

mod backup;
mod candidate;
mod current;

use super::rejected::{
    clear_rejected_version, is_auto_version_rejected, record_auto_rejection, rejected_version,
    write_rejected_version,
};
use super::release;
use super::self_check;
use super::versions::{
    UpdateLock, copy_executable_atomically, install_location, installed_version,
    is_kept_executable, prune_versions,
    record_active_install_location as record_active_install_location_at, record_install_location,
    record_pending_install_location, validate_version, verified_installed_version,
    versioned_binary_path, versions_dir,
};
use backup::preserve_previous_version;
use candidate::discard_candidate;
use current::{
    CurrentVersionSource, current_install_for_update, record_update_result,
    target_for_current_request,
};

pub(super) fn record_active_install_location() {
    let result = (|| {
        let root = versions_dir()?;
        let executable = std::env::current_exe()?;
        record_active_install_location_at(&root, &executable, env!("CARGO_PKG_VERSION"))
    })();
    log_install_location_result(result);
}

fn log_install_location_result(result: Result<()>) {
    if let Err(error) = result {
        tracing::warn!(%error, "Failed to record the installed executable location");
    }
}

#[derive(Clone, Copy)]
struct InstallOptions {
    explicit_target: bool,
    force: bool,
    show_download_progress: bool,
    show_output: bool,
}

#[derive(Clone, Copy)]
struct ActivationOptions {
    explicit_target: bool,
    force: bool,
    candidate_downloaded: bool,
    current_version_source: CurrentVersionSource,
}

#[derive(Debug, PartialEq, Eq)]
enum RequestedTarget {
    Latest,
    Current,
    Version(String),
}

pub(super) enum KeptRollback {
    Stale,
    Restored { rejection_result: Result<()> },
}

#[derive(Debug, PartialEq, Eq)]
enum KeptRollbackAction {
    Switch,
    AlreadyRestored,
    Stale,
}

fn resolve_requested_target(current: &str, requested: Option<&str>) -> Result<RequestedTarget> {
    let Some(version) = requested else {
        return Ok(RequestedTarget::Latest);
    };
    let version = validate_version(version)?.to_owned();
    if version == current {
        return Ok(RequestedTarget::Current);
    }
    Ok(RequestedTarget::Version(version))
}

pub(super) fn do_update(args: &UpdateArgs) -> Result<()> {
    validate_force_usage(args.to.as_deref(), args.force)?;
    let root = versions_dir()?;
    let _lock = UpdateLock::acquire(&root)?;
    let running_executable = std::env::current_exe()?;
    let invoked_from_kept = is_kept_executable(&root, &running_executable)?;
    let update_install =
        current_install_for_update(&root, &running_executable, |executable, preferred| {
            verified_installed_version(&root, executable, preferred, installed_version)
        })?;
    let install_exe = &update_install.executable;
    let current_version = &update_install.version;
    let installed_executable_existed = install_exe.is_file();
    let requested_target = match update_install.source {
        CurrentVersionSource::Unknown | CurrentVersionSource::Pending => {
            let target = args
                .to
                .as_deref()
                .context("the installed version is unknown; specify a kept version with `--to`")?;
            let target = validate_version(target)?.to_owned();
            anyhow::ensure!(
                versioned_binary_path(&root, &target)?.is_file(),
                "the installed version is unknown; version {target} is not kept and cannot be restored safely"
            );
            RequestedTarget::Version(target)
        }
        CurrentVersionSource::Verified | CurrentVersionSource::Recorded => {
            resolve_requested_target(current_version, args.to.as_deref())?
        }
    };
    let target_version = match requested_target {
        RequestedTarget::Latest => {
            let latest = release::latest_release_version(current_version)?;
            if !self_update::version::bump_is_greater(current_version, &latest)? {
                println!("Already up to date (version {current_version}).");
                return Ok(());
            }
            latest
        }
        RequestedTarget::Current => {
            match target_for_current_request(current_version, installed_executable_existed) {
                Some(target) => target,
                None => {
                    println!("Already running version {current_version}.");
                    return Ok(());
                }
            }
        }
        RequestedTarget::Version(version) => version,
    };

    let switched = install_version_locked(
        &root,
        install_exe,
        current_version,
        &target_version,
        update_install.source,
        InstallOptions {
            explicit_target: args.to.is_some(),
            force: args.force,
            show_download_progress: true,
            show_output: true,
        },
    )?;
    if switched {
        if record_update_result(
            &root,
            &update_install,
            &target_version,
            invoked_from_kept,
            installed_executable_existed,
            super::rollback::track_update,
        )? {
            eprintln!(
                "Warning: the replaced executable version could not be identified; automatic updates may install it again."
            );
        }
        println!("Updated to version {target_version}!");
    } else {
        println!("Already running version {current_version}.");
    }
    Ok(())
}

fn validate_force_usage(target: Option<&str>, force: bool) -> Result<()> {
    anyhow::ensure!(
        !force || target.is_some(),
        "`--force` requires an explicit `--to <version>` target"
    );
    Ok(())
}

pub(super) fn install_latest_silently() -> Result<Option<String>> {
    let root = versions_dir()?;
    let Some(_lock) = UpdateLock::try_acquire(&root)? else {
        return Ok(None);
    };
    super::auto::mark_update_check_time();
    let running_executable = std::env::current_exe()?;
    let Some(update_install) = current::current_install_for_auto_update(
        &root,
        &running_executable,
        |executable, preferred| {
            verified_installed_version(&root, executable, preferred, installed_version)
        },
    )?
    else {
        return Ok(None);
    };
    let install_exe = &update_install.executable;
    let current_version = &update_install.version;
    let target_version = release::latest_release_version(current_version)?;
    if !self_update::version::bump_is_greater(current_version, &target_version)? {
        clear_rejected_version(&root);
        return Ok(None);
    }
    if is_auto_version_rejected(rejected_version(&root).as_deref(), &target_version)? {
        return Ok(None);
    }

    let update_result = install_version_locked(
        &root,
        install_exe,
        current_version,
        &target_version,
        update_install.source,
        InstallOptions {
            explicit_target: false,
            force: false,
            show_download_progress: false,
            show_output: false,
        },
    );
    if let Err(error) = &update_result {
        record_auto_rejection(&root, &target_version, error);
    }
    match release::suppress_auto_update_error(update_result)? {
        Some(true) => {
            clear_rejected_version(&root);
            super::rollback::track_update(current_version, &target_version);
            Ok(Some(target_version))
        }
        Some(false) | None => Ok(None),
    }
}

/// Restores a kept release through the normal self-check and atomic activation path.
pub fn switch_to_kept(version: &str) -> Result<()> {
    let version = validate_version(version)?.to_owned();
    let root = versions_dir()?;
    let _lock = UpdateLock::acquire(&root)?;
    switch_to_kept_locked(&root, &version)?;
    println!("Switched to version {version}.");
    Ok(())
}

pub(super) fn switch_to_kept_and_reject(
    version: &str,
    rejected_version: &str,
) -> Result<KeptRollback> {
    let version = validate_version(version)?.to_owned();
    let rejected_version = validate_version(rejected_version)?.to_owned();
    let root = versions_dir()?;
    let _lock = UpdateLock::acquire(&root)?;
    let (_, current_version) = current_install(&root)?;
    match kept_rollback_action(&current_version, &version, &rejected_version) {
        KeptRollbackAction::Switch => switch_to_kept_locked(&root, &version)?,
        KeptRollbackAction::AlreadyRestored => {}
        KeptRollbackAction::Stale => return Ok(KeptRollback::Stale),
    }
    Ok(KeptRollback::Restored {
        rejection_result: write_rejected_version(&root, &rejected_version),
    })
}

fn kept_rollback_action(
    current_version: &str,
    restored_version: &str,
    rejected_version: &str,
) -> KeptRollbackAction {
    if current_version == rejected_version {
        KeptRollbackAction::Switch
    } else if current_version == restored_version {
        KeptRollbackAction::AlreadyRestored
    } else {
        KeptRollbackAction::Stale
    }
}

fn switch_to_kept_locked(root: &Path, version: &str) -> Result<()> {
    let running_executable = std::env::current_exe()?;
    switch_to_kept_from(root, &running_executable, version, |candidate| {
        self_check::check_candidate(candidate, true, false)
    })
}

fn switch_to_kept_from<C>(
    root: &Path,
    running_executable: &Path,
    version: &str,
    check: C,
) -> Result<()>
where
    C: FnOnce(&Path) -> Result<()>,
{
    let (install_exe, current_version) = current_install_from(root, running_executable)?;
    let source = current::version_source_for_executable(root, running_executable)?;
    if version == current_version {
        return Ok(());
    }
    let candidate = versioned_binary_path(root, version)?;
    anyhow::ensure!(
        candidate.is_file(),
        "version {version} is not kept; use `a update --to {version}` to download it"
    );
    activate_candidate_with_source(
        &candidate,
        &install_exe,
        root,
        &current_version,
        version,
        ActivationOptions {
            explicit_target: true,
            force: false,
            candidate_downloaded: false,
            current_version_source: source,
        },
        check,
    )?;
    Ok(())
}

fn current_install(root: &Path) -> Result<(PathBuf, String)> {
    let running_executable = std::env::current_exe()?;
    current_install_from(root, &running_executable)
}

fn current_install_from(root: &Path, running_executable: &Path) -> Result<(PathBuf, String)> {
    let location = install_location(root, running_executable)?;
    let version = match location.version {
        Some(version) => version,
        None => installed_version(&location.executable)?,
    };
    Ok((location.executable, version))
}

fn install_version_locked(
    root: &Path,
    install_exe: &Path,
    current_version: &str,
    target_version: &str,
    current_version_source: CurrentVersionSource,
    options: InstallOptions,
) -> Result<bool> {
    let candidate = versioned_binary_path(root, target_version)?;
    anyhow::ensure!(
        candidate.is_file()
            || !matches!(
                current_version_source,
                CurrentVersionSource::Unknown | CurrentVersionSource::Pending
            ),
        "the installed version is unknown; only a kept version can be restored safely"
    );
    if candidate.is_file() {
        activate_candidate(
            &candidate,
            install_exe,
            root,
            current_version,
            target_version,
            ActivationOptions {
                explicit_target: options.explicit_target,
                force: options.force,
                candidate_downloaded: false,
                current_version_source,
            },
        )?;
        return Ok(true);
    }
    fs::create_dir_all(
        candidate
            .parent()
            .context("candidate has no parent directory")?,
    )?;

    let status = match release::download_release(
        current_version,
        target_version,
        &candidate,
        options.show_download_progress,
        options.show_output,
    ) {
        Ok(status) => status,
        Err(error) => {
            if let Err(cleanup_error) = discard_candidate(&candidate) {
                return Err(error.context(format!(
                    "failed to discard incomplete release candidate: {cleanup_error}"
                )));
            }
            return Err(error);
        }
    };
    if !status.updated() {
        return Ok(false);
    }

    activate_candidate(
        &candidate,
        install_exe,
        root,
        current_version,
        target_version,
        ActivationOptions {
            explicit_target: options.explicit_target,
            force: options.force,
            candidate_downloaded: true,
            current_version_source,
        },
    )?;
    Ok(true)
}

fn activate_candidate(
    candidate: &Path,
    install_exe: &Path,
    root: &Path,
    current_version: &str,
    target_version: &str,
    options: ActivationOptions,
) -> Result<()> {
    activate_candidate_with_source(
        candidate,
        install_exe,
        root,
        current_version,
        target_version,
        options,
        |path| self_check::check_candidate(path, options.explicit_target, options.force),
    )
}

fn activate_candidate_with_source<C>(
    candidate: &Path,
    install_exe: &Path,
    root: &Path,
    current_version: &str,
    target_version: &str,
    options: ActivationOptions,
    check: C,
) -> Result<()>
where
    C: FnOnce(&Path) -> Result<()>,
{
    if let Err(error) = check(candidate) {
        if options.candidate_downloaded {
            return match discard_candidate(candidate) {
                Ok(()) => Err(error),
                Err(cleanup_error) => Err(error.context(format!(
                    "failed to discard rejected candidate: {cleanup_error}"
                ))),
            };
        }
        return Err(error);
    }
    let previous = versioned_binary_path(root, current_version)?;
    if install_exe.is_file()
        && (options.current_version_source == CurrentVersionSource::Unknown
            || (previous != install_exe && previous != candidate))
    {
        preserve_previous_version(
            install_exe,
            root,
            current_version,
            options.current_version_source,
        )?;
    }
    record_pending_install_location(root, install_exe, current_version, target_version)?;
    if let Err(error) = copy_executable_atomically(candidate, install_exe) {
        if let Err(record_error) = record_install_location(root, install_exe, current_version) {
            return Err(error.context(format!(
                "failed to restore the installed executable version metadata: {record_error}"
            )));
        }
        return Err(error);
    }
    record_install_location(root, install_exe, target_version)?;
    if let Err(error) = prune_versions(root, target_version, current_version) {
        eprintln!("Failed to prune old versions: {error}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use rstest::rstest;

    use super::{
        ActivationOptions, CurrentVersionSource, KeptRollbackAction, RequestedTarget,
        activate_candidate_with_source, current_install_for_update, kept_rollback_action,
        log_install_location_result, record_update_result, resolve_requested_target,
        switch_to_kept_from, target_for_current_request, validate_force_usage,
    };

    #[test]
    fn logs_install_location_recording_failures_through_tracing() {
        let error = anyhow::anyhow!("synthetic storage failure");
        let (_, events) = crate::shared::testing::capture_json_events(tracing::Level::WARN, || {
            log_install_location_result(Err(error));
        });

        assert_eq!(
            events,
            vec![serde_json::json!({
                "message": "Failed to record the installed executable location",
                "error": "synthetic storage failure",
            })],
        );
    }

    #[rstest]
    #[case::still_on_rejected_version("2.0.0", "1.9.0", "2.0.0", KeptRollbackAction::Switch)]
    #[case::restored_before_worker_restarted(
        "1.9.0",
        "1.9.0",
        "2.0.0",
        KeptRollbackAction::AlreadyRestored
    )]
    #[case::superseded_by_another_version("2.1.0", "1.9.0", "2.0.0", KeptRollbackAction::Stale)]
    fn classifies_kept_rollback_state(
        #[case] current_version: &str,
        #[case] restored_version: &str,
        #[case] rejected_version: &str,
        #[case] expected: KeptRollbackAction,
    ) {
        assert_eq!(
            kept_rollback_action(current_version, restored_version, rejected_version),
            expected,
        );
    }

    #[rstest]
    #[case::same_version(Some("1.2.3"), RequestedTarget::Current)]
    #[case::prefixed_same_version(Some("v1.2.3"), RequestedTarget::Current)]
    #[case::explicit_version(Some("1.2.4"), RequestedTarget::Version("1.2.4".to_string()))]
    #[case::latest(None, RequestedTarget::Latest)]
    fn resolves_update_target(#[case] requested: Option<&str>, #[case] expected: RequestedTarget) {
        assert_eq!(
            resolve_requested_target("1.2.3", requested).unwrap(),
            expected
        );
    }

    #[rstest]
    #[case::installed_executable("1.2.3", true, None)]
    #[case::missing_executable("1.2.3", false, Some("1.2.3"))]
    fn restores_a_current_version_only_when_its_executable_is_missing(
        #[case] current_version: &str,
        #[case] installed_executable_exists: bool,
        #[case] expected_target: Option<&str>,
    ) {
        assert_eq!(
            target_for_current_request(current_version, installed_executable_exists),
            expected_target.map(str::to_string),
        );
    }

    #[test]
    fn rejects_an_invalid_explicit_target() {
        assert_eq!(
            resolve_requested_target("1.2.3", Some("../sample")).map_err(|error| error.to_string()),
            Err("invalid version `../sample`".to_string()),
        );
    }

    #[rstest]
    #[case::force_requires_target(None, true, false)]
    #[case::explicit_force(Some("1.2.4"), true, true)]
    #[case::ordinary_latest(None, false, true)]
    fn validates_force_target(
        #[case] target: Option<&str>,
        #[case] force: bool,
        #[case] expected: bool,
    ) {
        assert_eq!(validate_force_usage(target, force).is_ok(), expected);
    }

    #[rstest]
    #[case::kept_candidate(false, true)]
    #[case::new_download(true, false)]
    fn handles_rejected_candidates_by_origin(
        #[case] candidate_downloaded: bool,
        #[case] candidate_should_remain: bool,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let current = directory.path().join("bin").join("a");
        let candidate = root.join("1.2.2").join("a");
        let rejected_version = root.join(".rejected-version");
        fs::create_dir_all(current.parent().unwrap()).unwrap();
        fs::create_dir_all(candidate.parent().unwrap()).unwrap();
        fs::write(&current, b"current").unwrap();
        fs::write(&candidate, b"candidate").unwrap();
        fs::write(&rejected_version, "1.2.4").unwrap();

        let result = activate_candidate_with_source(
            &candidate,
            &current,
            &root,
            "1.2.3",
            "1.2.2",
            ActivationOptions {
                explicit_target: true,
                force: false,
                candidate_downloaded,
                current_version_source: CurrentVersionSource::Verified,
            },
            |_| Err(anyhow::anyhow!("session database: failed")),
        );

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                fs::read(&current).unwrap(),
                candidate.exists(),
                fs::read_to_string(rejected_version).unwrap(),
            ),
            (
                Err("session database: failed".to_string()),
                b"current".to_vec(),
                candidate_should_remain,
                "1.2.4".to_string(),
            ),
        );
    }

    #[test]
    fn restores_a_kept_candidate_to_the_recorded_install_location() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let installed = directory.path().join("bin").join("a");
        let candidate = root.join("1.2.2").join("a");
        fs::create_dir_all(installed.parent().unwrap()).unwrap();
        fs::create_dir_all(candidate.parent().unwrap()).unwrap();
        fs::write(&installed, b"broken").unwrap();
        fs::write(&candidate, b"kept candidate").unwrap();
        super::super::versions::record_install_location(&root, &installed, "1.2.3").unwrap();

        let result = switch_to_kept_from(&root, &candidate, "1.2.2", |_| Ok(()));
        let location = super::super::versions::install_location(&root, &candidate).unwrap();

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                fs::read(&installed).unwrap(),
                fs::read(root.join("1.2.3").join("a")).unwrap(),
                location.executable,
                location.version,
            ),
            (
                Ok(()),
                b"kept candidate".to_vec(),
                b"broken".to_vec(),
                installed,
                Some("1.2.2".to_string()),
            ),
        );
    }

    #[rstest]
    #[case::matching_previous_copy(
        b"broken installed binary",
        None,
        b"restored candidate",
        Some("1.2.2")
    )]
    #[case::stale_previous_copy(
        b"original kept binary",
        Some(
            "recorded version 1.2.3 may be stale; refusing to overwrite kept binary at <kept-path> because its contents differ from the installed executable"
        ),
        b"broken installed binary",
        Some("1.2.3")
    )]
    fn protects_a_kept_binary_when_its_recorded_version_is_stale(
        #[case] previous_contents: &[u8],
        #[case] expected_error: Option<&str>,
        #[case] expected_installed_contents: &[u8],
        #[case] expected_version: Option<&str>,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let installed = directory.path().join("bin").join("a");
        let previous = root.join("1.2.3").join("a");
        let candidate = root.join("1.2.2").join("a");
        fs::create_dir_all(installed.parent().unwrap()).unwrap();
        fs::create_dir_all(previous.parent().unwrap()).unwrap();
        fs::create_dir_all(candidate.parent().unwrap()).unwrap();
        fs::write(&installed, b"broken installed binary").unwrap();
        fs::write(&previous, previous_contents).unwrap();
        fs::write(&candidate, b"restored candidate").unwrap();
        super::super::versions::record_install_location(&root, &installed, "1.2.3").unwrap();

        let result = switch_to_kept_from(&root, &candidate, "1.2.2", |_| Ok(()));
        let location = super::super::versions::install_location(&root, &candidate).unwrap();
        let error = result
            .err()
            .map(|error| {
                error
                    .to_string()
                    .replace(&previous.to_string_lossy().to_string(), "<kept-path>")
            })
            .unwrap_or_default();

        assert_eq!(
            (
                error,
                fs::read(&installed).unwrap(),
                fs::read(&previous).unwrap(),
                location.version,
                root.join(".rejected-version").exists(),
            ),
            (
                expected_error.map(str::to_string).unwrap_or_default(),
                expected_installed_contents.to_vec(),
                previous_contents.to_vec(),
                expected_version.map(str::to_string),
                false,
            ),
        );
    }

    #[test]
    fn restores_when_the_installed_version_is_unknown_and_preserves_the_replaced_binary() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let installed = directory.path().join("bin").join("a");
        let previous = root.join("1.2.3").join("a");
        let candidate = root.join("1.2.2").join("a");
        let replaced = super::super::versions::replaced_binary_path(&root);
        fs::create_dir_all(installed.parent().unwrap()).unwrap();
        fs::create_dir_all(previous.parent().unwrap()).unwrap();
        fs::create_dir_all(candidate.parent().unwrap()).unwrap();
        fs::write(&installed, b"unknown broken executable").unwrap();
        fs::write(&previous, b"known previous executable").unwrap();
        fs::write(&candidate, b"restored candidate").unwrap();
        super::super::versions::record_install_location(&root, &installed, "1.2.3").unwrap();

        let update_install =
            current_install_for_update(&root, &candidate, |executable, preferred| {
                super::super::versions::verified_installed_version(
                    &root,
                    executable,
                    preferred,
                    |_| Err(anyhow::anyhow!("version probe timed out")),
                )
            })
            .unwrap();
        let mut checked = false;
        let result = activate_candidate_with_source(
            &candidate,
            &installed,
            &root,
            &update_install.version,
            "1.2.2",
            ActivationOptions {
                explicit_target: true,
                force: false,
                candidate_downloaded: false,
                current_version_source: update_install.source,
            },
            |_| {
                checked = true;
                Ok(())
            },
        );
        let mut tracked = false;
        let warn_about_unknown_version =
            record_update_result(&root, &update_install, "1.2.2", true, true, |_, _| {
                tracked = true
            })
            .unwrap();

        assert_eq!(
            (
                update_install.source,
                result.map_err(|error| error.to_string()),
                checked,
                fs::read(&installed).unwrap(),
                fs::read(&replaced).unwrap(),
                fs::read(&previous).unwrap(),
                fs::read_to_string(root.join(".rejected-version")).ok(),
                warn_about_unknown_version,
                tracked,
            ),
            (
                CurrentVersionSource::Unknown,
                Ok(()),
                true,
                b"restored candidate".to_vec(),
                b"unknown broken executable".to_vec(),
                b"known previous executable".to_vec(),
                None,
                true,
                false,
            ),
        );
    }

    #[test]
    fn preserves_an_existing_kept_copy_when_a_verified_same_version_differs() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let installed = directory.path().join("bin").join("a");
        let previous = root.join("1.2.3").join("a");
        let candidate = root.join("1.2.4").join("a");
        fs::create_dir_all(installed.parent().unwrap()).unwrap();
        fs::create_dir_all(previous.parent().unwrap()).unwrap();
        fs::create_dir_all(candidate.parent().unwrap()).unwrap();
        fs::write(&installed, b"cargo-installed executable").unwrap();
        fs::write(&previous, b"release executable").unwrap();
        fs::write(&candidate, b"target executable").unwrap();

        let result = activate_candidate_with_source(
            &candidate,
            &installed,
            &root,
            "1.2.3",
            "1.2.4",
            ActivationOptions {
                explicit_target: true,
                force: false,
                candidate_downloaded: false,
                current_version_source: CurrentVersionSource::Verified,
            },
            |_| Ok(()),
        );

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                fs::read(&installed).unwrap(),
                fs::read(&previous).unwrap(),
            ),
            (
                Ok(()),
                b"target executable".to_vec(),
                b"release executable".to_vec(),
            ),
        );
    }

    #[test]
    fn verifies_the_installed_version_before_recording_a_kept_restore() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let installed = directory.path().join("bin").join("a");
        let kept = root.join("1.2.2").join("a");
        let actual = root.join("1.2.3").join("a");
        fs::create_dir_all(installed.parent().unwrap()).unwrap();
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        fs::create_dir_all(actual.parent().unwrap()).unwrap();
        fs::write(&kept, b"saved launcher").unwrap();
        fs::write(&actual, b"installed binary contents").unwrap();
        fs::write(&installed, b"installed binary contents").unwrap();
        super::super::versions::record_install_location(&root, &installed, "1.2.2").unwrap();

        let update_install = current_install_for_update(&root, &kept, |executable, preferred| {
            super::super::versions::verified_installed_version(
                &root,
                executable,
                preferred,
                super::super::versions::installed_version,
            )
        })
        .unwrap();
        let mut tracked = false;
        let warn_about_unknown_version =
            record_update_result(&root, &update_install, "1.2.1", true, true, |_, _| {
                tracked = true
            })
            .unwrap();

        assert_eq!(
            (
                update_install.executable,
                update_install.version,
                update_install.source,
                warn_about_unknown_version,
                fs::read_to_string(root.join(".rejected-version")).ok(),
                tracked,
            ),
            (
                installed,
                "1.2.3".to_string(),
                CurrentVersionSource::Verified,
                false,
                Some("1.2.3".to_string()),
                false,
            ),
        );
    }

    #[rstest]
    #[case::recorded_location(false, Some("1.2.3"))]
    #[case::interrupted_activation(true, None)]
    fn restores_a_missing_installed_executable_from_a_kept_candidate(
        #[case] activation_was_interrupted: bool,
        #[case] expected_rejected_version: Option<&str>,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let installed = directory.path().join("bin").join("a");
        let candidate = root.join("1.2.2").join("a");
        fs::create_dir_all(candidate.parent().unwrap()).unwrap();
        fs::write(&candidate, b"kept candidate").unwrap();
        if activation_was_interrupted {
            super::super::versions::record_pending_install_location(
                &root, &installed, "1.2.3", "1.2.2",
            )
            .unwrap();
        } else {
            super::super::versions::record_install_location(&root, &installed, "1.2.3").unwrap();
        }

        let mut probed = false;
        let update_install = current_install_for_update(&root, &candidate, |_, _| {
            probed = true;
            Ok(None)
        })
        .unwrap();
        let result = switch_to_kept_from(&root, &candidate, "1.2.2", |_| Ok(()));
        let mut tracked = false;
        let warning = record_update_result(&root, &update_install, "1.2.2", true, false, |_, _| {
            tracked = true
        })
        .unwrap();
        let location = super::super::versions::install_location(&root, &candidate).unwrap();

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                update_install.source,
                probed,
                fs::read(&installed).unwrap(),
                root.join("1.2.3").join("a").exists(),
                location.executable,
                location.version,
                fs::read_to_string(root.join(".rejected-version")).ok(),
                warning,
                tracked,
            ),
            (
                Ok(()),
                if activation_was_interrupted {
                    CurrentVersionSource::Pending
                } else {
                    CurrentVersionSource::Recorded
                },
                false,
                b"kept candidate".to_vec(),
                false,
                installed,
                Some("1.2.2".to_string()),
                expected_rejected_version.map(str::to_string),
                false,
                false,
            ),
        );
    }

    #[test]
    fn restores_previous_version_metadata_when_candidate_replacement_fails() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let installed = directory.path().join("bin").join("a");
        let candidate = root.join("1.2.2").join("a");
        fs::create_dir_all(installed.parent().unwrap()).unwrap();
        fs::create_dir_all(candidate.parent().unwrap()).unwrap();
        fs::write(&installed, b"current").unwrap();
        fs::write(&candidate, b"candidate").unwrap();
        super::super::versions::record_install_location(&root, &installed, "1.2.3").unwrap();

        let result = switch_to_kept_from(&root, &candidate, "1.2.2", |path| {
            fs::remove_file(path)?;
            Ok(())
        });
        let location = super::super::versions::install_location(&root, &candidate).unwrap();

        assert_eq!(
            (
                result.is_err(),
                fs::read(&installed).unwrap(),
                location.version,
                candidate.exists(),
            ),
            (true, b"current".to_vec(), Some("1.2.3".to_string()), false,),
        );
    }
}
