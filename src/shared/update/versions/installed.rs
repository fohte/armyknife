use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::shared::update::self_check::{
    ChildWaitOutcome, PROCESS_TERMINATION_WAIT, wait_for_child_with,
};

use super::{stored_versions, validate_version, versioned_binary_path};

const VERSION_PROBE_TIMEOUT: Duration = Duration::from_secs(10);

pub(in crate::shared::update) fn installed_version(executable: &Path) -> Result<String> {
    let stdout_file = tempfile::tempfile().context("failed to create version probe output file")?;
    let mut stdout_reader = stdout_file.try_clone()?;
    let mut child = crate::shared::command::new(executable)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout_file))
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| {
            format!(
                "failed to read installed version from {}",
                executable.display()
            )
        })?;
    let started_at = Instant::now();
    let outcome = wait_for_version_probe_with(
        &mut child,
        || started_at.elapsed(),
        |child: &mut Child| child.try_wait(),
        |child: &mut Child| child.kill(),
        std::thread::sleep,
    )
    .with_context(|| {
        format!(
            "failed to wait for installed version from {}",
            executable.display()
        )
    })?;
    let status = match outcome {
        ChildWaitOutcome::Exited(status) => status,
        ChildWaitOutcome::TimedOut { .. } => {
            anyhow::bail!(
                "version probe timed out after {} seconds for {}",
                VERSION_PROBE_TIMEOUT.as_secs(),
                executable.display()
            );
        }
    };
    anyhow::ensure!(
        status.success(),
        "failed to read installed version from {}",
        executable.display()
    );
    stdout_reader.seek(SeekFrom::Start(0))?;
    let mut output = Vec::new();
    stdout_reader.read_to_end(&mut output)?;
    let output = String::from_utf8_lossy(&output);
    let version = output
        .split_whitespace()
        .last()
        .context("installed binary returned an invalid version string")?;
    Ok(validate_version(version)?.to_owned())
}

fn wait_for_version_probe_with<P, T, N, W, K, S>(
    process: &mut P,
    elapsed: N,
    try_wait: W,
    terminate: K,
    sleep: S,
) -> io::Result<ChildWaitOutcome<T>>
where
    N: FnMut() -> Duration,
    W: FnMut(&mut P) -> io::Result<Option<T>>,
    K: FnMut(&mut P) -> io::Result<()>,
    S: FnMut(Duration),
{
    wait_for_child_with(
        process,
        VERSION_PROBE_TIMEOUT,
        PROCESS_TERMINATION_WAIT,
        elapsed,
        try_wait,
        terminate,
        sleep,
    )
}

pub(in crate::shared::update) fn verified_installed_version(
    root: &Path,
    executable: &Path,
    preferred_version: Option<&str>,
    probe: impl FnOnce(&Path) -> Result<String>,
) -> Result<Option<String>> {
    if let Some(version) = matching_kept_version(root, executable, preferred_version)? {
        return Ok(Some(version));
    }
    Ok(probe(executable)
        .ok()
        .and_then(|version| validate_version(&version).ok().map(str::to_owned)))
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

pub(in crate::shared::update) fn files_equal(left: &Path, right: &Path) -> Result<bool> {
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
    use std::cell::Cell;
    use std::fs;
    use std::time::Duration;

    use rstest::rstest;

    use super::{ChildWaitOutcome, verified_installed_version, wait_for_version_probe_with};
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

        assert_eq!(
            (result.ok(), probed),
            (Some(Some("1.2.4".to_string())), true),
        );
    }

    #[test]
    fn leaves_the_installed_version_unknown_when_the_probe_fails() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("versions");
        let executable = directory.path().join("bin").join("a");
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::write(&executable, b"unrecognized binary").unwrap();

        let mut probed = false;
        let result = verified_installed_version(&root, &executable, None, |_| {
            probed = true;
            Err(anyhow::anyhow!("version probe failed"))
        });

        assert_eq!((result.unwrap(), probed), (None, true));
    }

    #[test]
    fn version_probe_timeout_terminates_and_bounds_the_child_wait() {
        struct FakeChild {
            killed: bool,
        }

        let mut child = FakeChild { killed: false };
        let elapsed = Cell::new(Duration::ZERO);
        let result = wait_for_version_probe_with(
            &mut child,
            || elapsed.get(),
            |_: &mut FakeChild| Ok(None::<bool>),
            |child: &mut FakeChild| {
                child.killed = true;
                Ok(())
            },
            |duration| elapsed.set(elapsed.get() + duration),
        );

        assert_eq!(
            (result.unwrap(), child.killed, elapsed.get(),),
            (
                ChildWaitOutcome::TimedOut {
                    termination: Ok(()),
                    exit_status: None,
                },
                true,
                Duration::from_secs(11),
            ),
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
            (result.unwrap(), probed),
            (expected_version.map(str::to_string), false)
        );
    }
}
