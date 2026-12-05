use std::io::Write;

use anyhow::Result;

use crate::commands::agent::bg_tasks::PendingTask;

pub(super) fn run_with_pending_log_guard(
    shell_command: &str,
    pending_tasks: impl FnOnce() -> Result<Option<Vec<PendingTask>>>,
    stdout: &mut dyn Write,
    run_command: impl FnOnce() -> Result<i32>,
) -> Result<i32> {
    if shell_command.contains(super::output::OUTPUT_DIR_PREFIX) {
        match pending_tasks() {
            Ok(Some(tasks)) => {
                if let Some(task) = pending_log_task(shell_command, &tasks) {
                    let notice = format!(
                        "Skipped command: background task {} is still running. End this turn and wait for `<background-task-complete>`; read its log after the completion notification.\n",
                        task.id
                    );
                    if let Err(error) = stdout
                        .write_all(notice.as_bytes())
                        .and_then(|()| stdout.flush())
                    {
                        tracing::warn!(
                            event = "agent.bg_auto.pending_log_notice_failed",
                            error = %error,
                        );
                    } else {
                        return Ok(0);
                    }
                }
            }
            Ok(None) => {}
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
        let output_dir_name = format!("{}{}", super::output::OUTPUT_DIR_PREFIX, task.id);
        shell_command.contains(&output_dir_name)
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
            stdout_path: "/fixture/armyknife-agent-bg-fixture-task/fixture-task.stdout".into(),
        }
    }

    #[rstest]
    #[case::auto_log(
        "/fixture/armyknife-agent-bg-fixture-task/fixture-task.log",
        "cat '/fixture/armyknife-agent-bg-fixture-task/fixture-task.log'"
    )]
    #[case::run_stdout(
        "/fixture/armyknife-agent-bg-fixture-task/fixture-task.stdout",
        "cat '/fixture/armyknife-agent-bg-fixture-task/fixture-task.stdout'"
    )]
    #[case::run_stderr(
        "/fixture/armyknife-agent-bg-fixture-task/fixture-task.stdout",
        "cat '/fixture/armyknife-agent-bg-fixture-task/fixture-task.stderr'"
    )]
    #[case::tmpdir_variable(
        "/fixture/armyknife-agent-bg-fixture-task/fixture-task.log",
        "cat '$TMPDIR/armyknife-agent-bg-fixture-task/fixture-task.log'"
    )]
    #[case::resolved_tmpdir_symlink(
        "/fixture/armyknife-agent-bg-fixture-task/fixture-task.log",
        "cat '/private/var/folders/fixture/armyknife-agent-bg-fixture-task/fixture-task.log'"
    )]
    #[case::relative_log_after_cd(
        "/fixture/armyknife-agent-bg-fixture-task/fixture-task.log",
        "cd '/fixture/armyknife-agent-bg-fixture-task' && tail 'fixture-task.log'"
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
                Ok(Some(vec![pending_task]))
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
    #[case::unrelated_log(
        "cat /fixture/armyknife-agent-bg-fixture/other.log",
        false,
        false,
        true
    )]
    #[case::registry_lookup_failed(
        "cat /fixture/armyknife-agent-bg-fixture/other.log",
        true,
        false,
        true
    )]
    #[case::registry_lock_busy(
        "cat /fixture/armyknife-agent-bg-fixture/other.log",
        false,
        true,
        true
    )]
    #[case::no_task_log_path("printf done", false, false, false)]
    fn runs_commands_when_no_pending_log_match_is_known(
        #[case] shell_command: &str,
        #[case] lookup_failed: bool,
        #[case] lock_busy: bool,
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
                } else if lock_busy {
                    Ok(None)
                } else {
                    Ok(Some(vec![pending_task]))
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

    struct FailingWriter;

    impl Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "fixture output error",
            ))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[rstest]
    fn runs_the_command_when_the_notice_cannot_be_written(pending_task: PendingTask) {
        let mut stdout = FailingWriter;
        let command_called = std::cell::Cell::new(false);
        let exit_code = run_with_pending_log_guard(
            "cat /fixture/armyknife-agent-bg-fixture-task/fixture-task.log",
            || Ok(Some(vec![pending_task])),
            &mut stdout,
            || {
                command_called.set(true);
                Ok(37)
            },
        )
        .expect("a notice write failure should not block command execution");

        assert_eq!((exit_code, command_called.get()), (37, true));
    }
}
