//! Stopping a session's background tasks when the session is closed with them.

use std::path::Path;
use std::thread;

use anyhow::{Result, bail};

use super::super::process_stop::{Stop, recorded_process};
use super::super::{bg_tasks, store};
use super::worker_record;

/// Stops every task registered for the session, along with its completion notification.
pub(crate) fn stop_session_tasks(session_id: &str) -> Result<()> {
    let result = stop_in(
        &bg_tasks::tasks_dir()?,
        &worker_record::root_dir()?,
        session_id,
        Stop::default(),
    );
    store::touch_session(session_id)?;
    result
}

fn stop_in(tasks_root: &Path, records_root: &Path, session_id: &str, stop: Stop) -> Result<()> {
    let tasks = bg_tasks::recorded_tasks_in(tasks_root, session_id)?;
    // A killed worker that left its record would later be reported as a lost completion.
    for task in &tasks {
        worker_record::remove_in(records_root, session_id, &task.id)?;
    }
    // One thread per task, so that the grace periods run at the same time.
    let stopped = thread::scope(|scope| {
        let handles = tasks
            .iter()
            .map(|task| {
                scope.spawn(move || {
                    let processes = task
                        .pids
                        .iter()
                        .filter_map(|&pid| recorded_process(pid, task.recorded_at))
                        .collect::<Vec<_>>();
                    stop.stop_detached(&processes)
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap_or(false))
            .collect::<Vec<_>>()
    });

    let mut left = Vec::new();
    for (task, stopped) in tasks.iter().zip(stopped) {
        if stopped {
            bg_tasks::clear_in(tasks_root, session_id, &task.id)?;
            continue;
        }
        let command = task
            .command
            .as_ref()
            .and_then(|arguments| shlex::try_join(arguments.iter().map(String::as_str)).ok())
            .unwrap_or_else(|| "Background command".to_owned());
        left.push(format!("\n  Background task `{}`: {command}", task.id));
    }
    if !left.is_empty() {
        bail!(
            "Could not stop these background tasks of agent session `{session_id}`, so it was not closed; close it again to retry:{}",
            left.concat()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{self, BufRead, BufReader};
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, SystemTime};

    use indoc::indoc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::super::worker_record::WorkerRecordData;
    use super::*;
    use crate::commands::agent::bg_storage;
    use crate::infra::process::wait_for_process_exit;

    const SESSION: &str = "session-1";
    const TASK: &str = "00000000-0000-4000-8000-000000000001";

    struct Registry {
        tasks_root: PathBuf,
        records_root: PathBuf,
        marker: PathBuf,
        record: PathBuf,
        _directory: TempDir,
    }

    impl Registry {
        /// Writes the task's marker and the worker record that goes with it.
        fn register(&self, marker: &str) {
            fs::write(&self.marker, marker).expect("marker should be written");
            worker_record::create_in(
                &self.records_root,
                SESSION,
                &WorkerRecordData::Run {
                    task_id: TASK.to_owned(),
                    command: "sleep 30".to_owned(),
                    stdout_file: PathBuf::from("stdout"),
                    stderr_file: PathBuf::from("stderr"),
                },
            )
            .expect("worker record should be created");
        }

        fn stop(&self, stop: Stop) -> Result<(), String> {
            stop_in(&self.tasks_root, &self.records_root, SESSION, stop)
                .map_err(|error| error.to_string())
        }
    }

    #[fixture]
    fn registry() -> Registry {
        let directory = tempfile::tempdir().expect("temporary directory should be created");
        let tasks_root = directory.path().join("tasks");
        let records_root = directory.path().join("records");
        let session_tasks = bg_storage::session_dir(&tasks_root, SESSION);
        fs::create_dir_all(&session_tasks).expect("task directory should be created");
        Registry {
            marker: session_tasks.join(format!("{TASK}.pending")),
            record: bg_storage::session_dir(&records_root, SESSION).join(format!("{TASK}.json")),
            tasks_root,
            records_root,
            _directory: directory,
        }
    }

    // These tests spawn a real `sh`: the behavior under test is what the OS does with the
    // processes and their groups.
    /// Starts `script` and returns once it prints a line, with that line.
    fn spawn(script: &str, own_group: bool) -> (Child, String) {
        let mut command = Command::new("sh");
        command.args(["-c", script]).stdout(Stdio::piped());
        if own_group {
            command.process_group(0);
        }
        let mut child = command.spawn().expect("sh should start");
        let mut line = String::new();
        BufReader::new(child.stdout.as_mut().expect("piped stdout"))
            .read_line(&mut line)
            .expect("sh should print a line");
        (child, line.trim().to_owned())
    }

    #[rstest]
    #[case::stops_on_sigterm(
        r#"sleep 30 & echo "$!"; wait"#,
        Duration::from_secs(30),
        libc::SIGTERM
    )]
    #[case::ignores_sigterm(
        r#"trap '' TERM; sleep 30 & echo "$!"; wait"#,
        Duration::from_millis(500),
        libc::SIGKILL
    )]
    fn stops_the_worker_the_command_and_their_descendants(
        registry: Registry,
        #[case] script: &str,
        #[case] grace: Duration,
        #[case] signal: i32,
    ) {
        let (mut worker, worker_child) = spawn(script, true);
        let (mut command, command_child) = spawn(script, true);
        registry.register(&format!(
            r#"{{"worker_pid":{},"command_pid":{}}}"#,
            worker.id(),
            command.id()
        ));

        let result = registry.stop(Stop {
            grace,
            ..Stop::default()
        });

        assert_eq!(
            (
                result,
                [&mut worker, &mut command]
                    .map(|child| child.wait().expect("sh should exit").signal()),
                [worker_child, command_child].map(|pid| wait_for_process_exit(
                    pid.parse().expect("a PID"),
                    Duration::from_secs(5)
                )),
                registry.marker.exists(),
                registry.record.exists(),
            ),
            (Ok(()), [Some(signal); 2], [true; 2], false, false),
        );
    }

    #[rstest]
    fn leaves_a_process_that_reused_a_recorded_pid(registry: Registry) {
        let (mut unrelated, _) = spawn("echo; exec sleep 30", true);
        registry.register(&format!(r#"{{"command_pid":{}}}"#, unrelated.id()));
        // The marker is older than the process.
        fs::File::options()
            .write(true)
            .open(&registry.marker)
            .and_then(|file| file.set_modified(SystemTime::now() - Duration::from_secs(3600)))
            .expect("modification time should be set");

        let result = registry.stop(Stop::default());
        let running = unrelated.try_wait().expect("status of sleep").is_none();
        unrelated.kill().expect("cleanup");
        unrelated.wait().expect("cleanup");

        assert_eq!(
            (result, running, registry.marker.exists()),
            (Ok(()), true, false),
        );
    }

    #[rstest]
    fn keeps_a_task_whose_process_cannot_be_stopped(registry: Registry) {
        // Not a group leader, so that only the signals sent to single processes reach it.
        let (mut command, _) = spawn("echo; exec sleep 30", false);
        registry.register(&format!(
            r#"{{"command_pid":{},"command":["sleep","30"]}}"#,
            command.id()
        ));

        let result = registry.stop(Stop {
            grace: Duration::from_millis(100),
            send_signal: |_, _, _| Err(io::Error::from_raw_os_error(libc::EPERM)),
        });
        let running = command.try_wait().expect("status of sleep").is_none();
        command.kill().expect("cleanup");
        command.wait().expect("cleanup");

        let error = indoc! {"
            Could not stop these background tasks of agent session `session-1`, so it was not closed; close it again to retry:
              Background task `00000000-0000-4000-8000-000000000001`: sleep 30"};
        assert_eq!(
            (result, running, registry.marker.exists()),
            (Err(error.to_owned()), true, true),
        );
    }
}
