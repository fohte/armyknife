//! Batches multiple tmux commands into a single `tmux` invocation.
//!
//! Forking a `tmux` client costs ~50ms for the client/server handshake
//! alone, so issuing one command per pane doesn't scale to real
//! tmux-resurrect pane counts (dozens to ~100).

use std::ffi::OsString;
use std::io::Write;
use std::path::Path;

use super::{Result, TmuxError, run_tmux, run_tmux_output, run_tmux_output_untrimmed};

/// Builds the tmux command to set or unset a pane-scoped user option.
pub(crate) fn pane_option_command(pane_id: &str, option: &str, value: Option<&str>) -> Vec<String> {
    match value {
        Some(value) => vec![
            "set-option".to_string(),
            "-p".to_string(),
            "-t".to_string(),
            pane_id.to_string(),
            option.to_string(),
            value.to_string(),
        ],
        None => vec![
            "set-option".to_string(),
            "-p".to_string(),
            "-u".to_string(),
            "-t".to_string(),
            pane_id.to_string(),
            option.to_string(),
        ],
    }
}

/// Runs multiple tmux commands in a single `tmux source-file` invocation.
///
/// Each command line is evaluated independently, so a stale target in one
/// command (e.g. a pane closed since it was resolved) doesn't block the
/// rest of the batch, unlike joining commands with `;` on one command line.
///
/// Each element of `commands` is one already-tokenized tmux command, e.g.
/// `["set-option", "-p", "-t", "%1", "@opt", "value"]`. Tokens are quoted
/// per tmux's config-file syntax so arbitrary content passes through
/// literally.
pub fn run_batch(commands: &[Vec<String>]) -> Result<()> {
    if commands.is_empty() {
        return Ok(());
    }

    let script = commands
        .iter()
        .map(|tokens| {
            tokens
                .iter()
                .map(|t| quote_tmux_config_token(t))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n");

    let mut file = tempfile::NamedTempFile::new()
        .map_err(|e| TmuxError::Internal(format!("failed to create batch file: {e}")))?;
    file.write_all(script.as_bytes())
        .map_err(|e| TmuxError::Internal(format!("failed to write batch file: {e}")))?;

    run_tmux(&["source-file", &file.path().to_string_lossy()])
}

/// Quotes a single token for tmux config-file syntax so whitespace and
/// special characters are preserved as one literal argument.
///
/// `$` must be escaped too, not just `\` and `"`: inside a double-quoted
/// tmux config string, `$name` expands to tmux's `name` environment
/// variable (verified empirically), which plain `Command` argv never does.
fn quote_tmux_config_token(token: &str) -> String {
    let escaped = token
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$");
    format!("\"{escaped}\"")
}

/// Information needed to restore a session record for a tmux pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneInfoWithPid {
    pub session_name: String,
    pub window_name: String,
    pub window_index: u32,
    pub pane_index: u32,
    pub pane_id: String,
    /// `None` for a pane without a process, such as a dead pane.
    pub pane_pid: Option<u32>,
    pub pane_current_path: String,
}

/// Lists every currently existing pane's position, identity, cwd, and process
/// id in one `list-panes -a` call, for restoring state without per-pane tmux
/// client forks.
pub fn list_all_panes() -> Result<Vec<PaneInfoWithPid>> {
    // Trimming would eat the empty trailing fields of a dead pane on the last line.
    let output = run_tmux_output_untrimmed(&[
        "list-panes",
        "-a",
        "-F",
        // A dead pane has no current path, so its start path stands in.
        "#{session_name}\t#{window_name}\t#{window_index}\t#{pane_index}\t#{pane_id}\t#{pane_pid}\t#{?pane_dead,#{pane_start_path},#{pane_current_path}}",
    ])?;

    Ok(output
        .lines()
        .filter_map(parse_pane_with_pid_line)
        .collect())
}

/// Creates a detached window and returns the pane created in it.
pub fn create_restore_window(
    session_name: &str,
    cwd: &Path,
    window_name: &str,
) -> Result<PaneInfoWithPid> {
    let output = run_tmux_output(&restore_window_args(session_name, cwd, window_name))?;
    parse_pane_with_pid_line(&output).ok_or_else(|| {
        TmuxError::Internal(format!(
            "tmux returned invalid pane information after creating restore window `{window_name}`"
        ))
    })
}

fn restore_window_args(session_name: &str, cwd: &Path, window_name: &str) -> Vec<OsString> {
    let session_target = format!("={session_name}:");
    let mut args: Vec<OsString> = [
        "new-window",
        "-d",
        "-P",
        "-F",
        "#{session_name}\t#{window_name}\t#{window_index}\t#{pane_index}\t#{pane_id}\t#{pane_pid}\t#{pane_current_path}",
        "-t",
        session_target.as_str(),
        "-c",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    args.push(cwd.as_os_str().to_owned());
    args.push(OsString::from("-n"));
    args.push(OsString::from(window_name));
    args
}

/// Parses a line from the `list_all_panes` format string.
fn parse_pane_with_pid_line(line: &str) -> Option<PaneInfoWithPid> {
    let mut parts = line.splitn(7, '\t');
    Some(PaneInfoWithPid {
        session_name: parts.next()?.to_string(),
        window_name: parts.next()?.to_string(),
        window_index: parts.next()?.parse().ok()?,
        pane_index: parts.next()?.parse().ok()?,
        pane_id: parts.next()?.to_string(),
        pane_pid: match parts.next()? {
            "" => None,
            pid => Some(pid.parse().ok()?),
        },
        pane_current_path: parts.next()?.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::Path;

    use rstest::rstest;

    use super::*;

    #[test]
    fn creates_a_detached_window_in_the_saved_session_and_directory() {
        assert_eq!(
            restore_window_args(
                "fixture-session",
                Path::new("/fixture/work tree"),
                "restore-fixture"
            ),
            vec![
                OsString::from("new-window"),
                OsString::from("-d"),
                OsString::from("-P"),
                OsString::from("-F"),
                OsString::from(
                    "#{session_name}\t#{window_name}\t#{window_index}\t#{pane_index}\t#{pane_id}\t#{pane_pid}\t#{pane_current_path}"
                ),
                OsString::from("-t"),
                OsString::from("=fixture-session:"),
                OsString::from("-c"),
                OsString::from("/fixture/work tree"),
                OsString::from("-n"),
                OsString::from("restore-fixture"),
            ],
        );
    }

    #[rstest]
    #[case::standard_line(
        "main\teditor\t0\t1\t%5\t12345\t/fixture/worktree",
        Some(PaneInfoWithPid {
            session_name: "main".to_string(),
            window_name: "editor".to_string(),
            window_index: 0,
            pane_index: 1,
            pane_id: "%5".to_string(),
            pane_pid: Some(12345),
            pane_current_path: "/fixture/worktree".to_string(),
        })
    )]
    #[case::session_with_slash(
        "fohte/repo\twindow\t1\t2\t%3\t99999\t/fixture/repo",
        Some(PaneInfoWithPid {
            session_name: "fohte/repo".to_string(),
            window_name: "window".to_string(),
            window_index: 1,
            pane_index: 2,
            pane_id: "%3".to_string(),
            pane_pid: Some(99999),
            pane_current_path: "/fixture/repo".to_string(),
        })
    )]
    #[case::path_with_tab(
        "main\teditor\t0\t1\t%5\t12345\t/fixture/work tree\tcopy",
        Some(PaneInfoWithPid {
            session_name: "main".to_string(),
            window_name: "editor".to_string(),
            window_index: 0,
            pane_index: 1,
            pane_id: "%5".to_string(),
            pane_pid: Some(12345),
            pane_current_path: "/fixture/work tree\tcopy".to_string(),
        })
    )]
    #[case::dead_pane(
        "main\teditor\t0\t1\t%5\t\t/fixture/worktree",
        Some(PaneInfoWithPid {
            session_name: "main".to_string(),
            window_name: "editor".to_string(),
            window_index: 0,
            pane_index: 1,
            pane_id: "%5".to_string(),
            pane_pid: None,
            pane_current_path: "/fixture/worktree".to_string(),
        })
    )]
    #[case::missing_current_path("main\twindow\t0\t1\t%5\t12345", None)]
    #[case::insufficient_parts("main\t0\t1", None)]
    #[case::empty_line("", None)]
    #[case::invalid_pid("main\twindow\t0\t1\t%5\tabc\t/fixture/worktree", None)]
    #[case::invalid_window_index("main\twindow\tabc\t1\t%5\t12345\t/fixture/worktree", None)]
    fn test_parse_pane_with_pid_line(
        #[case] line: &str,
        #[case] expected: Option<PaneInfoWithPid>,
    ) {
        assert_eq!(parse_pane_with_pid_line(line), expected);
    }

    #[rstest]
    #[case::plain("set-option", "\"set-option\"")]
    #[case::with_space("hello world", "\"hello world\"")]
    #[case::with_double_quote("say \"hi\"", "\"say \\\"hi\\\"\"")]
    #[case::with_backslash("a\\b", "\"a\\\\b\"")]
    #[case::with_dollar("$HOME", "\"\\$HOME\"")]
    #[case::with_semicolon("a; rm -rf /", "\"a; rm -rf /\"")]
    #[case::with_hash("value # not a comment", "\"value # not a comment\"")]
    #[case::empty("", "\"\"")]
    fn test_quote_tmux_config_token(#[case] input: &str, #[case] expected: &str) {
        assert_eq!(quote_tmux_config_token(input), expected);
    }
}
