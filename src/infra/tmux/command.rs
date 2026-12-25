use std::ffi::OsStr;
use std::time::Duration;

use crate::infra::external_tool::ExternalTool;
use crate::infra::process;

use super::pty::{self, PtyUsage};
use super::{Result, TmuxError};

/// Upper bound on how long a single `tmux` invocation may run.
///
/// `armyknife` itself can be invoked as a tmux `run-shell` job (e.g. from a
/// tmux-resurrect hook). If such a job then shells out back into `tmux`, the
/// new client can deadlock waiting for a server that is itself blocked
/// processing that same job queue. Bounding the wait turns that deadlock into
/// a fast, reported error instead of a hang with no upper bound.
const TMUX_COMMAND_TIMEOUT: Duration = Duration::from_secs(5);

/// How tmux ends its report when `forkpty` finds no free pty on macOS.
const NO_FREE_PTY_STDERR: &str = "fork failed: Device not configured";

/// Run a tmux command and return stdout on success.
pub(crate) fn run_tmux_output<S: AsRef<OsStr>>(args: &[S]) -> Result<String> {
    run_tmux_output_untrimmed(args).map(|output| output.trim().to_string())
}

/// Run a tmux command and return stdout on success without trimming it.
pub(crate) fn run_tmux_output_untrimmed<S: AsRef<OsStr>>(args: &[S]) -> Result<String> {
    let mut command = ExternalTool::Tmux.command();
    command.args(args);
    let display_args = args
        .iter()
        .map(|arg| arg.as_ref().to_string_lossy().into_owned())
        .collect::<Vec<_>>();

    let output = process::run_with_timeout(command, TMUX_COMMAND_TIMEOUT)
        .map_err(|e| TmuxError::command_failed(&display_args, e.to_string(), None))?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(exit_error(&display_args, stderr, pty::current_usage))
    }
}

fn exit_error(
    args: &[String],
    stderr: String,
    pty_usage: impl FnOnce() -> Option<PtyUsage>,
) -> TmuxError {
    // `source-file` reports one line per failed command.
    if stderr
        .lines()
        .any(|line| line.ends_with(NO_FREE_PTY_STDERR))
    {
        return TmuxError::PtyLimitReached(pty_usage());
    }
    TmuxError::command_failed(args, "command exited with non-zero status", Some(stderr))
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::rstest;

    use super::*;

    const USAGE: PtyUsage = PtyUsage {
        used: 511,
        max: 511,
    };

    #[rstest]
    #[case::new_window(
        "create window failed: fork failed: Device not configured",
        Some(USAGE),
        "the system pty limit has been reached (511 of 511 ptys in use)"
    )]
    #[case::batched_command(
        indoc! {"
            /fixture/batch:1: respawn pane failed: fork failed: Device not configured
            /fixture/batch:2: no such pane"},
        Some(USAGE),
        "the system pty limit has been reached (511 of 511 ptys in use)"
    )]
    #[case::unknown_usage(
        "create pane failed: fork failed: Device not configured",
        None,
        "the system pty limit has been reached"
    )]
    #[case::other_cause(
        "create window failed: index in use",
        Some(USAGE),
        indoc! {"
            tmux new-window failed: command exited with non-zero status
            -- stderr --
            create window failed: index in use"}
    )]
    fn exit_error_names_a_pty_shortage(
        #[case] stderr: &str,
        #[case] usage: Option<PtyUsage>,
        #[case] expected: &str,
    ) {
        let error = exit_error(&["new-window".to_string()], stderr.to_string(), || usage);

        assert_eq!(error.to_string(), expected);
    }
}
