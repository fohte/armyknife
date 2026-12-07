use std::path::Path;

use indoc::formatdoc;

use super::output;
use crate::shared::sanitize::strip_angle_brackets;

pub(super) fn auto(
    task_id: &str,
    command: &str,
    exit_code: &str,
    log_file: &Path,
    log_warning: &str,
    command_may_be_running: bool,
) -> String {
    let task_id = strip_angle_brackets(task_id);
    let command = strip_angle_brackets(command);
    let log_path = strip_angle_brackets(&format!("{log_file:?}"));
    let command_status = if command_may_be_running {
        "\n- The command may still be running."
    } else {
        ""
    };
    let log_tail = output::completion_tail("Combined log", log_file);

    formatdoc! {"
        <background-task-complete>
        - Task ID: {task_id}
        - Command: {command}
        - Exit code: {exit_code}{command_status}
        - Combined log: {log_path}{log_warning}
        {log_tail}
        </background-task-complete>"
    }
}

pub(super) fn run(
    task_id: &str,
    command: &str,
    exit_code: &str,
    stdout_file: &Path,
    stderr_file: &Path,
    command_may_be_running: bool,
) -> String {
    let task_id = strip_angle_brackets(task_id);
    let command = strip_angle_brackets(command);
    let exit_code = strip_angle_brackets(exit_code);
    let stdout = strip_angle_brackets(&format!("{stdout_file:?}"));
    let stderr = strip_angle_brackets(&format!("{stderr_file:?}"));
    let command_status = if command_may_be_running {
        "\n- The command may still be running."
    } else {
        ""
    };
    let stdout_tail = output::completion_tail("stdout", stdout_file);
    let stderr_tail = output::completion_tail("stderr", stderr_file);

    formatdoc! {"
        <background-task-complete>
        - Task ID: {task_id}
        - Command argv: {command}
        - Exit code: {exit_code}{command_status}
        - stdout: {stdout}
        - stderr: {stderr}
        {stdout_tail}
        {stderr_tail}
        </background-task-complete>"
    }
}

#[cfg(test)]
mod tests {
    use indoc::formatdoc;

    use super::run;
    use crate::shared::sanitize::strip_angle_brackets;

    #[test]
    fn sanitizes_angle_brackets_in_the_run_exit_description() {
        let directory = tempfile::tempdir().expect("output directory should be available");
        let stdout_file = directory.path().join("stdout.log");
        let stderr_file = directory.path().join("stderr.log");
        let stdout = strip_angle_brackets(&format!("{stdout_file:?}"));
        let stderr = strip_angle_brackets(&format!("{stderr_file:?}"));

        assert_eq!(
            run(
                "synthetic-task",
                "[\"synthetic-command\"]",
                "unavailable (failed to run command: synthetic <error>)",
                &stdout_file,
                &stderr_file,
                false,
            ),
            formatdoc! {"
                <background-task-complete>
                - Task ID: synthetic-task
                - Command argv: [\"synthetic-command\"]
                - Exit code: unavailable (failed to run command: synthetic error)
                - stdout: {stdout}
                - stderr: {stderr}
                - stdout tail unavailable (full output: {stdout})
                - stderr tail unavailable (full output: {stderr})
                </background-task-complete>"
            },
        );
    }
}
