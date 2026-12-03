use std::fs::File;
use std::io::{Read, Stdio};
use std::path::Path;

use anyhow::{Context, Result};

use super::{stored_versions, validate_version, versioned_binary_path};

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

pub(super) fn verified_installed_version(
    root: &Path,
    executable: &Path,
    preferred_version: Option<&str>,
    probe: impl FnOnce(&Path) -> Result<String>,
) -> Result<String> {
    if let Some(version) = matching_kept_version(root, executable, preferred_version)? {
        return Ok(version);
    }
    probe(executable).with_context(|| {
        format!(
            "could not verify the installed executable version from {}",
            executable.display()
        )
    })
}

fn matching_kept_version(
    root: &Path,
    executable: &Path,
    preferred_version: Option<&str>,
) -> Result<Option<String>> {
    if let Some(version) = preferred_version {
        let candidate = versioned_binary_path(root, version)?;
        if candidate.is_file() && files_equal(executable, &candidate)? {
            return Ok(Some(validate_version(version)?.to_owned()));
        }
    }

    let mut matched_version = None;
    for version in stored_versions(root)? {
        if preferred_version == Some(version.as_str()) {
            continue;
        }
        let candidate = versioned_binary_path(root, &version)?;
        if files_equal(executable, &candidate)? {
            if matched_version.is_some() {
                return Ok(None);
            }
            matched_version = Some(version);
        }
    }
    Ok(matched_version)
}

pub(super) fn files_equal(left: &Path, right: &Path) -> Result<bool> {
    let mut left_file = File::open(left)
        .with_context(|| format!("failed to read executable {}", left.display()))?;
    let mut right_file = File::open(right)
        .with_context(|| format!("failed to read executable {}", right.display()))?;
    let mut left_buffer = [0; 8192];
    let mut right_buffer = [0; 8192];
    loop {
        let left_len = left_file.read(&mut left_buffer)?;
        let right_len = right_file.read(&mut right_buffer)?;
        if left_len != right_len || left_buffer[..left_len] != right_buffer[..right_len] {
            return Ok(false);
        }
        if left_len == 0 {
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use rstest::rstest;

    use super::verified_installed_version;
    use crate::shared::update::versions::versioned_binary_path;

    #[test]
    fn probes_an_unmatched_executable_through_the_injected_boundary() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let executable = directory.path().join("bin").join("a");
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::write(&executable, b"unrecognized binary").unwrap();
        let mut probed = false;

        let result = verified_installed_version(&root, &executable, None, |_| {
            probed = true;
            Ok("1.2.4".to_string())
        });

        assert_eq!((result.ok(), probed), (Some("1.2.4".to_string()), true));
    }

    #[test]
    fn refuses_to_guess_when_the_installed_version_probe_fails() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let executable = directory.path().join("bin").join("a");
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::write(&executable, b"unrecognized binary").unwrap();

        let error = verified_installed_version(&root, &executable, None, |_| {
            Err(anyhow::anyhow!("version probe failed"))
        })
        .err()
        .map(|error| {
            error.to_string().replace(
                &executable.to_string_lossy().to_string(),
                "<installed-path>",
            )
        })
        .unwrap_or_default();

        assert_eq!(
            error,
            "could not verify the installed executable version from <installed-path>".to_string(),
        );
    }

    #[rstest]
    #[case::preferred_version("1.2.3", Some("1.2.3"))]
    #[case::other_kept_version("1.2.3", Some("1.2.4"))]
    fn matches_kept_executable_contents_before_probing(
        #[case] preferred_version: &str,
        #[case] expected_version: Option<&str>,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let executable = directory.path().join("bin").join("a");
        let preferred = versioned_binary_path(&root, preferred_version).unwrap();
        let other = versioned_binary_path(&root, "1.2.4").unwrap();
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::create_dir_all(preferred.parent().unwrap()).unwrap();
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        fs::write(&preferred, b"preferred").unwrap();
        fs::write(&other, b"other version").unwrap();
        fs::write(
            &executable,
            if expected_version == Some("1.2.3") {
                b"preferred".as_slice()
            } else {
                b"other version".as_slice()
            },
        )
        .unwrap();
        let mut probed = false;

        let result =
            verified_installed_version(&root, &executable, Some(preferred_version), |_| {
                probed = true;
                Ok("9.9.9".to_string())
            });

        assert_eq!(
            (result.ok(), probed),
            (expected_version.map(str::to_string), false),
        );
    }
}
