use std::io::Write;

use anyhow::Result;
use uuid::Uuid;

use crate::commands::agent::bg_tasks::PendingTask;

pub(super) fn run_with_pending_log_guard(
    shell_command: &str,
    mut pending_task: impl FnMut(&str) -> Result<Option<PendingTask>>,
    stdout: &mut dyn Write,
    run_command: impl FnOnce() -> Result<i32>,
) -> Result<i32> {
    for task_id in pending_log_task_ids(shell_command) {
        match pending_task(&task_id) {
            Ok(Some(task)) => {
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
                    break;
                } else {
                    return Ok(0);
                }
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(
                    event = "agent.bg_auto.pending_tasks_lookup_failed",
                    error = %format!("{error:#}"),
                );
                break;
            }
        }
    }
    run_command()
}

fn pending_log_task_ids(shell_command: &str) -> Vec<String> {
    let mut task_ids: Vec<String> = Vec::new();
    for (prefix_index, _) in shell_command.match_indices(super::output::OUTPUT_DIR_PREFIX) {
        let id_start = prefix_index + super::output::OUTPUT_DIR_PREFIX.len();
        let Some(candidate) = shell_command.get(id_start..) else {
            continue;
        };
        let Some(task_id) = candidate.get(..36) else {
            continue;
        };
        let is_path_boundary = candidate.get(36..).is_some_and(|rest| {
            rest.chars().next().is_some_and(|character| {
                character == '/'
                    || character == '\''
                    || character == '"'
                    || character.is_whitespace()
            })
        });
        if Uuid::parse_str(task_id).is_err() || !is_path_boundary {
            continue;
        }
        let is_log_file = [".log", ".stdout", ".stderr"]
            .iter()
            .any(|extension| shell_command.contains(&format!("{task_id}{extension}")));
        if is_log_file && !task_ids.iter().any(|known| known.as_str() == task_id) {
            task_ids.push(task_id.to_owned());
        }
    }
    task_ids
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use indoc::indoc;
    use rstest::{fixture, rstest};

    use super::*;

    const FIXTURE_TASK_ID: &str = "00000000-0000-4000-8000-000000000001";

    #[fixture]
    fn pending_task() -> PendingTask {
        PendingTask {
            id: FIXTURE_TASK_ID.to_owned(),
            description: "Fixture task".to_owned(),
            command: None,
            started_at: chrono::Utc::now(),
            elapsed_seconds: 0,
            stdout_path: format!(
                "/fixture/armyknife-agent-bg-{FIXTURE_TASK_ID}/{FIXTURE_TASK_ID}.stdout"
            )
            .into(),
        }
    }

    #[rstest]
    #[case::auto_log(
        "/fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000001/00000000-0000-4000-8000-000000000001.log",
        "cat '/fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000001/00000000-0000-4000-8000-000000000001.log'"
    )]
    #[case::run_stdout(
        "/fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000001/00000000-0000-4000-8000-000000000001.stdout",
        "cat '/fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000001/00000000-0000-4000-8000-000000000001.stdout'"
    )]
    #[case::run_stderr(
        "/fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000001/00000000-0000-4000-8000-000000000001.stdout",
        "cat '/fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000001/00000000-0000-4000-8000-000000000001.stderr'"
    )]
    #[case::tmpdir_variable(
        "/fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000001/00000000-0000-4000-8000-000000000001.log",
        "cat '$TMPDIR/armyknife-agent-bg-00000000-0000-4000-8000-000000000001/00000000-0000-4000-8000-000000000001.log'"
    )]
    #[case::resolved_tmpdir_symlink(
        "/fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000001/00000000-0000-4000-8000-000000000001.log",
        "cat '/private/var/folders/fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000001/00000000-0000-4000-8000-000000000001.log'"
    )]
    #[case::relative_log_after_cd(
        "/fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000001/00000000-0000-4000-8000-000000000001.log",
        "cd '/fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000001' && tail '00000000-0000-4000-8000-000000000001.log'"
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
        let looked_up_id = RefCell::new(None);
        let exit_code = run_with_pending_log_guard(
            shell_command,
            |task_id| {
                lookup_called.set(true);
                looked_up_id.replace(Some(task_id.to_owned()));
                Ok(Some(pending_task.clone()))
            },
            &mut stdout,
            || {
                command_called.set(true);
                Ok(17)
            },
        )
        .expect("pending log references are skipped successfully");

        assert_eq!(
            (
                exit_code,
                stdout,
                command_called.get(),
                lookup_called.get(),
                looked_up_id.into_inner(),
            ),
            (
                0,
                indoc! {"
                    Skipped command: background task 00000000-0000-4000-8000-000000000001 is still running. End this turn and wait for `<background-task-complete>`; read its log after the completion notification.
                "}
                .as_bytes()
                .to_vec(),
                false,
                true,
                Some(FIXTURE_TASK_ID.to_owned()),
            ),
        );
    }

    #[rstest]
    #[case::unrelated_log(
        "cat /fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000002/00000000-0000-4000-8000-000000000002.log",
        false,
        false,
        true
    )]
    #[case::registry_lookup_failed(
        "cat /fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000002/00000000-0000-4000-8000-000000000002.log",
        true,
        false,
        true
    )]
    #[case::registry_lock_busy(
        "cat /fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000002/00000000-0000-4000-8000-000000000002.log",
        false,
        true,
        true
    )]
    #[case::task_directory_mention_without_log_path(
        "rg -F 'armyknife-agent-bg-00000000-0000-4000-8000-000000000001' src/",
        false,
        false,
        false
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
        let looked_up_id = RefCell::new(None);
        let exit_code = run_with_pending_log_guard(
            shell_command,
            |task_id| {
                lookup_called.set(true);
                looked_up_id.replace(Some(task_id.to_owned()));
                if lookup_failed {
                    Err(anyhow::anyhow!("fixture registry error"))
                } else if lock_busy {
                    Ok(None)
                } else if task_id == pending_task.id {
                    Ok(Some(pending_task.clone()))
                } else {
                    Ok(None)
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
            (
                exit_code,
                stdout,
                command_called.get(),
                lookup_called.get(),
                looked_up_id.into_inner(),
            ),
            (
                29,
                Vec::new(),
                true,
                should_lookup,
                should_lookup.then(|| "00000000-0000-4000-8000-000000000002".to_owned()),
            ),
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
            "cat /fixture/armyknife-agent-bg-00000000-0000-4000-8000-000000000001/00000000-0000-4000-8000-000000000001.log",
            |_| Ok(Some(pending_task.clone())),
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
