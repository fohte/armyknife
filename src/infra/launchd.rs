//! Thin wrapper around `launchctl` for managing launchd services.

use std::process::Stdio;

use anyhow::{Result, bail};

use crate::shared::command;

/// Returns true if the given service target (e.g., `gui/501/com.example.foo`)
/// is currently bootstrapped in the launchd domain.
pub fn is_bootstrapped(target: &str) -> bool {
    command::new("launchctl")
        .args(["print", target])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Runs `launchctl` with the given arguments, returning an error if the
/// command exits non-zero.
pub fn run(args: &[&str]) -> Result<()> {
    let output = command::new("launchctl").args(args).output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("launchctl {:?} failed: {}", args, stderr.trim());
    }
    Ok(())
}

/// Prints a launchd service target and returns its diagnostic output.
pub(crate) fn print(target: &str) -> Result<String> {
    let output = command::new("launchctl").args(["print", target]).output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("launchctl print {target:?} failed: {}", stderr.trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Reads the pid from the output of [`print`], which has none unless the
/// service is running.
pub(crate) fn parse_job_pid(output: &str) -> Option<u32> {
    output.lines().find_map(|line| {
        let (key, value) = line.trim().split_once('=')?;
        let pid = value.trim().parse::<u32>().ok()?;
        (key.trim() == "pid" && pid > 0).then_some(pid)
    })
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::rstest;

    use super::parse_job_pid;

    #[rstest]
    #[case::valid(indoc! {"
        state = running
        pid = 42
    "}, Some(42))]
    #[case::missing("state = waiting", None)]
    #[case::invalid("pid = not-a-pid", None)]
    fn parses_launchd_job_pid(#[case] output: &str, #[case] expected: Option<u32>) {
        assert_eq!(parse_job_pid(output), expected);
    }
}
