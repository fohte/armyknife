use std::io::Write;

use anyhow::Result;

use crate::commands::agent::bg_tasks::{self, PendingTask};

pub(super) fn run_with_pending_log_guard(
    shell_command: &str,
    pending_tasks: impl FnOnce() -> Result<Vec<PendingTask>>,
    stdout: &mut dyn Write,
    run_command: impl FnOnce() -> Result<i32>,
) -> Result<i32> {
    if shell_command.contains(super::output::OUTPUT_DIR_PREFIX) {
        match pending_tasks() {
            Ok(tasks) => {
                if let Some(task) = pending_log_task(shell_command, &tasks) {
                    let notice = format!(
                        "Skipped command: background task {} is still running. End this turn and wait for `<background-task-complete>`; read its log after the completion notification.\n",
                        task.id
                    );
                    stdout.write_all(notice.as_bytes())?;
                    stdout.flush()?;
                    return Ok(0);
                }
            }
            Err(error) => {
                tracing::warn!(
                    event = "agent.bg_auto.pending_tasks_lookup_failed",
                    error = %format!("{error:#}"),
                );
            }
        }
    }
    run_command()
}

fn pending_log_task<'a>(
    shell_command: &str,
    pending_tasks: &'a [PendingTask],
) -> Option<&'a PendingTask> {
    pending_tasks.iter().find(|task| {
        let stdout_path = task.stdout_path.to_string_lossy();
        if shell_command.contains(stdout_path.as_ref()) {
            return true;
        }
        if task
            .stdout_path
            .extension()
            .is_some_and(|extension| extension == "stdout")
        {
            let stderr_path = task.stdout_path.with_extension("stderr");
            return shell_command.contains(stderr_path.to_string_lossy().as_ref());
        }
        false
    })
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::{fixture, rstest};

    use super::*;

    #[fixture]
    fn pending_task() -> PendingTask {
        PendingTask {
            id: "fixture-task".to_owned(),
            description: "Fixture task".to_owned(),
            command: None,
            started_at: chrono::Utc::now(),
            elapsed_seconds: 0,
            stdout_path: "/fixture/armyknife-agent-bg-fixture/fixture.stdout".into(),
        }
    }

    #[rstest]
    #[case::auto_log(
        "/fixture/armyknife-agent-bg-fixture/fixture.log",
        "cat '/fixture/armyknife-agent-bg-fixture/fixture.log'"
    )]
    #[case::run_stdout(
        "/fixture/armyknife-agent-bg-fixture/fixture.stdout",
        "cat '/fixture/armyknife-agent-bg-fixture/fixture.stdout'"
    )]
    #[case::run_stderr(
        "/fixture/armyknife-agent-bg-fixture/fixture.stdout",
        "cat '/fixture/armyknife-agent-bg-fixture/fixture.stderr'"
    )]
    fn skips_commands_that_reference_pending_task_logs(
        #[case] stdout_path: &str,
        #[case] shell_command: &str,
        mut pending_task: PendingTask,
    ) {
        pending_task.stdout_path = stdout_path.into();
        let mut stdout = Vec::new();
        let command_called = std::cell::Cell::new(false);
        let lookup_called = std::cell::Cell::new(false);
        let exit_code = run_with_pending_log_guard(
            shell_command,
            || {
                lookup_called.set(true);
                Ok(vec![pending_task])
            },
            &mut stdout,
            || {
                command_called.set(true);
                Ok(17)
            },
        )
        .expect("pending log references are skipped successfully");

        assert_eq!(
            (exit_code, stdout, command_called.get(), lookup_called.get()),
            (
                0,
                indoc! {"
                    Skipped command: background task fixture-task is still running. End this turn and wait for `<background-task-complete>`; read its log after the completion notification.
                "}
                .as_bytes()
                .to_vec(),
                false,
                true,
            ),
        );
    }

    #[rstest]
    #[case::unrelated_log("cat /fixture/armyknife-agent-bg-fixture/other.log", false, true)]
    #[case::registry_lookup_failed("cat /fixture/armyknife-agent-bg-fixture/other.log", true, true)]
    #[case::no_task_log_path("printf done", false, false)]
    fn runs_commands_when_no_pending_log_match_is_known(
        #[case] shell_command: &str,
        #[case] lookup_failed: bool,
        #[case] should_lookup: bool,
        pending_task: PendingTask,
    ) {
        let mut stdout = Vec::new();
        let command_called = std::cell::Cell::new(false);
        let lookup_called = std::cell::Cell::new(false);
        let exit_code = run_with_pending_log_guard(
            shell_command,
            || {
                lookup_called.set(true);
                if lookup_failed {
                    Err(anyhow::anyhow!("fixture registry error"))
                } else {
                    Ok(vec![pending_task])
                }
            },
            &mut stdout,
            || {
                command_called.set(true);
                Ok(29)
            },
        )
        .expect("unmatched commands run successfully");

        assert_eq!(
            (exit_code, stdout, command_called.get(), lookup_called.get()),
            (29, Vec::new(), true, should_lookup),
        );
    }
}
