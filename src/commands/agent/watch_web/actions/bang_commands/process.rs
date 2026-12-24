use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result};

use super::super::CommandResult;
use crate::infra::process::wait_for_process_exit_event;
use crate::shared::command;
use crate::shared::output_tail::read_tail;

const OUTPUT_TAIL_BYTES: usize = 16 * 1024;

pub(in crate::commands::agent::watch_web::actions) fn execute_command(
    cwd: &std::path::Path,
    command_text: &str,
    timeout: Duration,
) -> Result<CommandResult> {
    let shell = std::env::var_os("SHELL").context("SHELL is not set")?;
    let mut process = command::new(shell);
    process.arg("-lc").arg(command_text).current_dir(cwd);
    run_to_completion(process, timeout)
}

fn run_to_completion(mut process: Command, timeout: Duration) -> Result<CommandResult> {
    // Removed when dropped, and readable only by the owner.
    // shortcut: the file grows with all the output until the command ends, or without limit if
    // watch-web stops first; cap it if commands that print gigabytes fill the disk.
    let output_file = tempfile::Builder::new()
        .prefix("armyknife-watch-web-command-")
        // A command that reopens its output (`> /dev/stderr`) gets a separate offset; appending
        // keeps later writes from overwriting that. On Linux such a `>` also empties the file.
        .append(true)
        .tempfile()
        .context("failed to create command output file")?;
    let duplicate_output = || {
        output_file
            .as_file()
            .try_clone()
            .context("failed to open command output file")
    };
    process
        .stdin(Stdio::null())
        .stdout(duplicate_output()?)
        .stderr(duplicate_output()?)
        .process_group(0);
    let mut child = process.spawn().context("failed to start login shell")?;

    let exited = wait_for_process_exit_event(child.id(), None, Some(timeout));
    // Before reaping, so that the process group ID cannot have been reused.
    terminate_process_group(&mut child);
    let status = child.wait().context("failed to stop login shell")?;
    let timed_out = !exited.context("failed to wait for login shell")?;

    let tail = read_tail(output_file.path(), OUTPUT_TAIL_BYTES)
        .context("failed to read command output")?;
    Ok(CommandResult {
        exit_code: if timed_out {
            124
        } else {
            status.code().unwrap_or(1)
        },
        output: if tail.truncated {
            format!("[earlier output omitted]\n{}", tail.text)
        } else {
            tail.text
        },
        timed_out,
    })
}

fn terminate_process_group(child: &mut Child) {
    let Ok(process_id) = libc::pid_t::try_from(child.id()) else {
        let _ = child.kill();
        return;
    };
    // The shell may have started child processes that are still running.
    // SAFETY: the command was started in the process group matching its PID.
    let _ = unsafe { libc::kill(-process_id, libc::SIGKILL) };
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::time::Duration;

    use indoc::indoc;
    use rstest::rstest;

    use super::{CommandResult, run_to_completion};
    use crate::infra::process::wait_for_process_exit;

    // These tests spawn a real `sh`: the behavior under test is what the OS does with the
    // process, its group, and its output file. No login shell, so that no profile adds output.
    fn run(script: &str, timeout: Duration) -> (i32, String, bool) {
        let mut process = Command::new("sh");
        process.args(["-c", script]);
        let CommandResult {
            exit_code,
            output,
            timed_out,
        } = run_to_completion(process, timeout).expect("command should run");
        (exit_code, output, timed_out)
    }

    #[rstest]
    #[case::interleaved_streams(
        "echo one; echo two >&2; echo three; echo four >&2; exit 3",
        Duration::from_secs(10),
        (3, indoc! {"
            one
            two
            three
            four
        "}, false),
    )]
    #[case::no_output("true", Duration::from_secs(10), (0, "", false))]
    #[case::timed_out("echo started; sleep 30", Duration::from_secs(2), (124, "started\n", true))]
    fn returns_exit_code_and_output_in_written_order(
        #[case] script: &str,
        #[case] timeout: Duration,
        #[case] expected: (i32, &str, bool),
    ) {
        let (exit_code, output, timed_out) = run(script, timeout);

        assert_eq!((exit_code, output.as_str(), timed_out), expected);
    }

    #[test]
    fn keeps_only_the_end_of_long_output() {
        let result = run("printf x; printf '%016384d' 0", Duration::from_secs(10));

        assert_eq!(
            result,
            (
                0,
                format!("[earlier output omitted]\n{}", "0".repeat(16 * 1024)),
                false,
            ),
        );
    }

    #[test]
    fn stops_processes_left_in_the_group_when_the_command_exits() {
        let (_, output, _) = run("sleep 30 & printf %s \"$!\"", Duration::from_secs(10));
        let background_pid = output.parse().expect("the shell should print the PID");

        assert!(wait_for_process_exit(
            background_pid,
            Duration::from_secs(5)
        ));
    }
}
