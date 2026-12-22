//! launchd agent lifecycle for `a agent sweep`.
//!
//! On macOS, `a agent sweep install` writes a per-user LaunchAgent plist to
//! `~/Library/LaunchAgents/fohte.armyknife.cc-sweep.plist` that keeps
//! `a agent sweep daemon` running, then bootstraps it into the current GUI
//! domain. `uninstall` reverses both steps. `status` prints whether the service
//! is bootstrapped, and the pid of the daemon.
//!
//! Mirrors the install/uninstall pattern used by skhd and yabai so that it
//! behaves predictably for users already familiar with those tools.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

use crate::infra::launchd;

const SERVICE_LABEL: &str = "fohte.armyknife.cc-sweep";
/// Taken from the environment of `install`, as launchd gives a service little
/// more than a minimal `PATH`. A list, so that no secret ends up in the plist.
const INHERITED_ENV_VARS: &[&str] = &[
    "PATH",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMUX_TMPDIR",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "GH_CONFIG_DIR",
];

/// Install the LaunchAgent plist and bootstrap it.
pub fn install() -> Result<()> {
    ensure_macos()?;
    let plist_path = plist_path()?;

    if let Some(parent) = plist_path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }

    let executable = std::env::current_exe()
        .and_then(std::path::absolute)
        .context("resolving the path of the running executable")?;
    let plist = render_plist(&executable.to_string_lossy(), &log_path_string(), |name| {
        std::env::var(name).ok()
    });
    fs::write(&plist_path, plist).with_context(|| format!("writing {}", plist_path.display()))?;

    let uid = unsafe { libc::getuid() };
    let domain = format!("gui/{uid}");
    let target = format!("{domain}/{SERVICE_LABEL}");

    // If the service is already bootstrapped, bootout first so we pick up any
    // changes to the plist. Without `--wait`, `bootout` can return while the
    // service is still there, which makes `bootstrap` fail.
    if launchd::is_bootstrapped(&target) {
        launchd::run(&["bootout", "--wait", &target]).ok();
    }

    launchd::run(&["bootstrap", &domain, plist_path.to_string_lossy().as_ref()])
        .context("bootstrapping launchd service")?;

    eprintln!("[armyknife] installed {}", plist_path.display());
    eprintln!("[armyknife] bootstrapped {target}");
    Ok(())
}

/// Remove the LaunchAgent plist and bootout the service.
pub fn uninstall() -> Result<()> {
    ensure_macos()?;
    let plist_path = plist_path()?;
    let uid = unsafe { libc::getuid() };
    let domain = format!("gui/{uid}");
    let target = format!("{domain}/{SERVICE_LABEL}");

    if launchd::is_bootstrapped(&target) {
        launchd::run(&["bootout", &target]).ok();
    }

    if plist_path.exists() {
        fs::remove_file(&plist_path)
            .with_context(|| format!("removing {}", plist_path.display()))?;
        eprintln!("[armyknife] removed {}", plist_path.display());
    } else {
        eprintln!("[armyknife] no plist at {}", plist_path.display());
    }

    Ok(())
}

/// Print the current status of the service.
pub fn status() -> Result<()> {
    ensure_macos()?;
    let plist_path = plist_path()?;
    let uid = unsafe { libc::getuid() };
    let target = format!("gui/{uid}/{SERVICE_LABEL}");

    println!("label:        {SERVICE_LABEL}");
    println!("plist:        {}", plist_path.display());
    println!(
        "plist exists: {}",
        if plist_path.exists() { "yes" } else { "no" }
    );
    // Printing fails for a service that is not bootstrapped.
    let service = launchd::print(&target).ok();
    println!(
        "bootstrapped: {}",
        if service.is_some() { "yes" } else { "no" }
    );
    let pid = service.as_deref().and_then(launchd::parse_job_pid);
    println!(
        "pid:          {}",
        pid.map_or_else(|| "-".to_string(), |pid| pid.to_string())
    );
    Ok(())
}

fn ensure_macos() -> Result<()> {
    if cfg!(target_os = "macos") {
        Ok(())
    } else {
        bail!("`a agent sweep install/uninstall/status` is only supported on macOS")
    }
}

fn plist_path() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").context("HOME env var not set")?;
    Ok(PathBuf::from(home)
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{SERVICE_LABEL}.plist")))
}

/// Escapes XML special characters so that arbitrary paths can be safely
/// interpolated into the plist XML template.
fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn render_plist(
    executable: &str,
    log_path: &str,
    env_var: impl Fn(&str) -> Option<String>,
) -> String {
    let executable = escape_xml(executable);
    let log_path = escape_xml(log_path);
    let environment: String = INHERITED_ENV_VARS
        .iter()
        .filter_map(|name| {
            let value = escape_xml(&env_var(name)?);
            Some(format!(
                "        <key>{name}</key>\n        <string>{value}</string>\n"
            ))
        })
        .collect();
    // launchd lets a service open 256 files, and the daemon holds one for each
    // process and pull request it waits on.
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{SERVICE_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{executable}</string>
        <string>agent</string>
        <string>sweep</string>
        <string>daemon</string>
    </array>
    <key>EnvironmentVariables</key>
    <dict>
{environment}    </dict>
    <key>SoftResourceLimits</key>
    <dict>
        <key>NumberOfFiles</key>
        <integer>4096</integer>
    </dict>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>StandardErrorPath</key>
    <string>{log_path}</string>
    <key>ProcessType</key>
    <string>Background</string>
</dict>
</plist>
"#
    )
}

fn log_path_string() -> String {
    // Best-effort: if the cache dir resolver fails (no HOME), fall back to
    // /tmp so launchd still has a writable path.
    match crate::shared::cache::base_dir() {
        Some(d) => d
            .join("cc")
            .join("logs")
            .join("sweep.log")
            .to_string_lossy()
            .into_owned(),
        None => "/tmp/armyknife-cc-sweep.log".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use indoc::formatdoc;

    use super::*;

    #[test]
    fn render_plist_keeps_the_daemon_running_with_only_the_listed_environment() {
        let environment = HashMap::from([
            ("PATH", "/opt/example/bin:/usr/bin"),
            ("CODEX_HOME", "/home/a&b/.codex"),
            ("GH_CONFIG_DIR", "/home/example/gh"),
            ("GH_TOKEN", "example-token"),
        ]);

        let plist = render_plist("/opt/a<b/a", "/tmp/sweep.log", |name| {
            environment.get(name).map(|value| value.to_string())
        });

        let expected = formatdoc! {r#"
            <?xml version="1.0" encoding="UTF-8"?>
            <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
            <plist version="1.0">
            <dict>
                <key>Label</key>
                <string>{label}</string>
                <key>ProgramArguments</key>
                <array>
                    <string>/opt/a&lt;b/a</string>
                    <string>agent</string>
                    <string>sweep</string>
                    <string>daemon</string>
                </array>
                <key>EnvironmentVariables</key>
                <dict>
                    <key>PATH</key>
                    <string>/opt/example/bin:/usr/bin</string>
                    <key>CODEX_HOME</key>
                    <string>/home/a&amp;b/.codex</string>
                    <key>GH_CONFIG_DIR</key>
                    <string>/home/example/gh</string>
                </dict>
                <key>SoftResourceLimits</key>
                <dict>
                    <key>NumberOfFiles</key>
                    <integer>4096</integer>
                </dict>
                <key>RunAtLoad</key>
                <true/>
                <key>KeepAlive</key>
                <true/>
                <key>StandardErrorPath</key>
                <string>/tmp/sweep.log</string>
                <key>ProcessType</key>
                <string>Background</string>
            </dict>
            </plist>
            "#,
            label = SERVICE_LABEL,
        };
        assert_eq!(plist, expected);
    }

    #[test]
    fn escape_xml_replaces_all_special_chars() {
        assert_eq!(
            escape_xml("a&b<c>d\"e'f"),
            "a&amp;b&lt;c&gt;d&quot;e&apos;f"
        );
    }
}
