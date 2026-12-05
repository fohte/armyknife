use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::Args;
use uuid::Uuid;

use super::super::{bg_tasks, store, types::SessionStatus};
use super::output;
mod protocol;
use crate::infra::process;
use crate::shared::{command, env_var::EnvVars};
use protocol::read_worker_message;
pub(super) use protocol::{Stream, WorkerMessage, write_worker_message};

pub(super) const FOREGROUND_WINDOW: Duration = Duration::from_secs(8);
pub(super) const POST_EXIT_OUTPUT_GRACE: Duration = Duration::from_millis(50);
pub(super) const MESSAGE_QUEUE_CAPACITY: usize = 32;
const INCOMPLETE_OUTPUT_NOTICE: &[u8] =
    b"Command output may be incomplete because a child process kept stdout or stderr open after the shell exited.\n";

#[derive(Args, Clone, PartialEq, Eq)]
pub struct AutoArgs {
    /// Shell command to run.
    #[arg(required = true, allow_hyphen_values = true)]
    pub command: String,
}

#[derive(Args, Clone, PartialEq, Eq)]
pub struct AutoWorkerArgs {
    #[arg(long)]
    pub(super) session: String,
    #[arg(long)]
    pub(super) task_id: String,
    #[arg(long, value_name = "FILE")]
    pub(super) log_file: PathBuf,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) command: String,
}

pub(super) enum WorkerCommand {
    Handoff,
    Finish,
}

pub(super) struct TaskOutput {
    task_id: String,
    directory: PathBuf,
    log_path: PathBuf,
}

pub(super) struct WorkerConnection {
    control: Box<dyn Write + Send>,
    messages: Receiver<WorkerMessage>,
}

impl TaskOutput {
    fn create() -> Result<Self> {
        let task_id = Uuid::new_v4().to_string();
        let directory = output::output_dir(&task_id)?;
        let log_path = directory.join(format!("{task_id}.log"));
        if let Err(error) = output::create_output_file(&log_path) {
            let _ = fs::remove_dir_all(&directory);
            return Err(error)
                .with_context(|| format!("failed to create log file: {}", log_path.display()));
        }
        Ok(Self {
            task_id,
            directory,
            log_path,
        })
    }

    fn discard(self) {
        let _ = fs::remove_dir_all(self.directory);
    }
}

pub fn run(args: &AutoArgs) -> Result<i32> {
    let session_id = match active_session_id() {
        Ok(Some(session_id)) => session_id,
        Ok(None) => return run_foreground(&args.command),
        Err(error) => {
            tracing::warn!(event = "agent.bg_auto.session_lookup_failed", error = %format!("{error:#}"));
            return run_foreground(&args.command);
        }
    };
    if !stdin_is_pipe() {
        return run_foreground(&args.command);
    }
    run_with_pending_log_guard(
        &args.command,
        bg_tasks::pending_tasks(&session_id),
        &mut io::stdout(),
        || {
            let output = match TaskOutput::create() {
                Ok(output) => output,
                Err(error) => {
                    tracing::warn!(event = "agent.bg_auto.output_setup_failed", error = %error);
                    return run_foreground(&args.command);
                }
            };
            run_with_worker(
                &session_id,
                &args.command,
                output,
                launch_worker,
                run_foreground,
                (&mut io::stdout(), &mut io::stderr()),
            )
        },
    )
}

fn run_with_pending_log_guard(
    shell_command: &str,
    pending_tasks: Result<Vec<bg_tasks::PendingTask>>,
    stdout: &mut dyn Write,
    run_command: impl FnOnce() -> Result<i32>,
) -> Result<i32> {
    match pending_tasks {
        Ok(tasks) => {
            if let Some(task) = pending_log_task(shell_command, &tasks) {
                let notice = format!(
                    "Skipped command: background task {} is still running. End this turn and wait for `<background-task-complete>`; read its log after the completion notification.\n",
                    task.id
                );
                write_output(stdout, notice.as_bytes())?;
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
    run_command()
}

fn pending_log_task<'a>(
    shell_command: &str,
    pending_tasks: &'a [bg_tasks::PendingTask],
) -> Option<&'a bg_tasks::PendingTask> {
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

fn active_session_id() -> Result<Option<String>> {
    let Some(session_id) = EnvVars::load().own_session_id() else {
        return Ok(None);
    };
    let session = store::load_session(&session_id)
        .with_context(|| format!("failed to load session {session_id}"))?;
    Ok(session
        .filter(|session| session.status != SessionStatus::Ended)
        .map(|_| session_id))
}

fn stdin_is_pipe() -> bool {
    // Codex uses a pipe for non-PTY exec commands; terminal commands need their
    // original foreground process group and interactive stdin behavior.
    // SAFETY: STDIN_FILENO is a valid libc file descriptor constant.
    unsafe { libc::isatty(libc::STDIN_FILENO) == 0 }
}

fn run_foreground(shell_command: &str) -> Result<i32> {
    let status = command::new("/bin/sh")
        .arg("-c")
        .arg(shell_command)
        .status()
        .context("failed to run shell command")?;
    Ok(exit_code(status))
}

fn launch_worker(
    session_id: &str,
    shell_command: &str,
    output: &TaskOutput,
) -> Result<WorkerConnection> {
    let executable = std::env::current_exe().context("failed to resolve armyknife executable")?;
    let args = [
        OsString::from("agent"),
        OsString::from("bg"),
        OsString::from("auto-worker"),
        OsString::from("--session"),
        OsString::from(session_id),
        OsString::from("--task-id"),
        OsString::from(output.task_id.as_str()),
        OsString::from("--log-file"),
        output.log_path.as_os_str().to_os_string(),
        OsString::from("--command"),
        OsString::from(shell_command),
    ];
    let mut child = process::spawn_detached_with_piped_stdio(executable, args)
        .context("failed to start detached shell command worker")?;
    let control = child
        .stdin
        .take()
        .context("background worker stdin pipe was not created")?;
    let stdout = child
        .stdout
        .take()
        .context("background worker stdout pipe was not created")?;
    drop(child);

    let (sender, messages) = mpsc::sync_channel(MESSAGE_QUEUE_CAPACITY);
    spawn_protocol_reader(stdout, sender);
    Ok(WorkerConnection {
        control: Box::new(control),
        messages,
    })
}

pub(super) fn run_with_worker(
    session_id: &str,
    shell_command: &str,
    output: TaskOutput,
    launch: impl FnOnce(&str, &str, &TaskOutput) -> Result<WorkerConnection>,
    mut run_foreground: impl FnMut(&str) -> Result<i32>,
    outputs: (&mut dyn Write, &mut dyn Write),
) -> Result<i32> {
    let (stdout, stderr) = outputs;
    let mut worker = match launch(session_id, shell_command, &output) {
        Ok(worker) => worker,
        Err(error) => {
            tracing::warn!(event = "agent.bg_auto.worker_start_failed", error = %format!("{error:#}"));
            output.discard();
            return run_foreground(shell_command);
        }
    };
    let mut chunks = Vec::new();
    let mut handoff_sent = false;
    let mut finish_sent = false;
    let mut exit_elapsed = None;
    let mut exit_code = None;
    let mut started = None;
    loop {
        if !handoff_sent
            && !finish_sent
            && started.is_some_and(|started: Instant| started.elapsed() >= FOREGROUND_WINDOW)
        {
            if let Some(elapsed) = exit_elapsed
                && elapsed <= FOREGROUND_WINDOW
            {
                send_worker_command(&mut worker.control, WorkerCommand::Finish)?;
                finish_sent = true;
            } else {
                send_worker_command(&mut worker.control, WorkerCommand::Handoff)?;
                handoff_sent = true;
            }
        }

        let timeout = if handoff_sent || finish_sent {
            None
        } else {
            started.map(|started: Instant| FOREGROUND_WINDOW.saturating_sub(started.elapsed()))
        };
        let message = match timeout {
            Some(timeout) => match worker.messages.recv_timeout(timeout) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => None,
            },
            None => worker.messages.recv().ok(),
        };
        let Some(message) = message else {
            if started.is_none() {
                tracing::warn!(
                    event = "agent.bg_auto.worker_stopped_before_started",
                    session = %session_id,
                );
                drop(worker.control);
                output.discard();
                return run_foreground(shell_command);
            }
            if finish_sent && let Some(code) = exit_code {
                write_chunks(&chunks, stdout, stderr)?;
                write_output(stderr, INCOMPLETE_OUTPUT_NOTICE)?;
                output.discard();
                return Ok(code);
            }
            output.discard();
            anyhow::bail!("detached background worker stopped before reporting its result");
        };

        match message {
            WorkerMessage::Started => {
                started.get_or_insert_with(Instant::now);
            }
            WorkerMessage::StartFailed(reason) => {
                tracing::warn!(
                    event = "agent.bg_auto.command_start_failed",
                    session = %session_id,
                    reason = %reason,
                );
                drop(worker.control);
                output.discard();
                return run_foreground(shell_command);
            }
            WorkerMessage::Chunk { stream, bytes } => {
                started.get_or_insert_with(Instant::now);
                chunks.push((stream, bytes));
            }
            WorkerMessage::Exited { code, elapsed } => {
                started.get_or_insert_with(Instant::now);
                exit_elapsed = Some(elapsed);
                exit_code = Some(code);
                if elapsed <= FOREGROUND_WINDOW && !finish_sent && !handoff_sent {
                    send_worker_command(&mut worker.control, WorkerCommand::Finish)?;
                    finish_sent = true;
                } else if elapsed > FOREGROUND_WINDOW && !handoff_sent {
                    send_worker_command(&mut worker.control, WorkerCommand::Handoff)?;
                    handoff_sent = true;
                }
                tracing::trace!(event = "agent.bg_auto.command_exited", code);
            }
            WorkerMessage::HandoffAccepted { command_pid } => {
                log_handoff_output("command output", write_chunks(&chunks, stdout, stderr));
                let notice = handoff_notice(command_pid, &output.log_path);
                log_handoff_output("handoff notice", write_output(stderr, notice.as_bytes()));
                drop(worker.control);
                return Ok(0);
            }
            WorkerMessage::HandoffRejected(reason) => {
                started.get_or_insert_with(Instant::now);
                tracing::warn!(
                    event = "agent.bg_auto.handoff_rejected",
                    session = %session_id,
                    reason = %reason,
                );
                send_worker_command(&mut worker.control, WorkerCommand::Finish)?;
                finish_sent = true;
            }
            WorkerMessage::ForegroundResult {
                code,
                output_incomplete,
            } => {
                write_chunks(&chunks, stdout, stderr)?;
                if output_incomplete {
                    write_output(stderr, INCOMPLETE_OUTPUT_NOTICE)?;
                }
                output.discard();
                return Ok(code);
            }
            WorkerMessage::ReadError { stream, message } => {
                started.get_or_insert_with(Instant::now);
                let label = stream_name(stream);
                let notice = format!("Failed to read command {label}: {message}\n");
                write_output(stderr, notice.as_bytes())?;
            }
        }
    }
}

fn spawn_protocol_reader(
    mut reader: impl Read + Send + 'static,
    sender: SyncSender<WorkerMessage>,
) {
    drop(thread::spawn(move || {
        while let Ok(message) = read_worker_message(&mut reader) {
            if sender.send(message).is_err() {
                break;
            }
        }
    }));
}

fn send_worker_command(writer: &mut impl Write, command: WorkerCommand) -> Result<()> {
    let tag = match command {
        WorkerCommand::Handoff => 1,
        WorkerCommand::Finish => 2,
    };
    writer
        .write_all(&[tag])
        .context("failed to signal background worker")?;
    writer
        .flush()
        .context("failed to flush background worker signal")
}

fn write_chunks(
    chunks: &[(Stream, Vec<u8>)],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<()> {
    for (stream, bytes) in chunks {
        match stream {
            Stream::Stdout => stdout.write_all(bytes)?,
            Stream::Stderr => stderr.write_all(bytes)?,
        }
    }
    stdout.flush()?;
    stderr.flush()?;
    Ok(())
}

fn write_output(writer: &mut dyn Write, bytes: &[u8]) -> Result<()> {
    writer.write_all(bytes)?;
    writer.flush()?;
    Ok(())
}

fn log_handoff_output(label: &str, result: Result<()>) {
    if let Err(error) = result {
        tracing::warn!(
            event = "agent.bg_auto.handoff_output_failed",
            stream = label,
            error = %format!("{error:#}"),
        );
    }
}

fn stream_name(stream: Stream) -> &'static str {
    match stream {
        Stream::Stdout => "stdout",
        Stream::Stderr => "stderr",
    }
}

fn handoff_notice(command_pid: u32, log_path: &Path) -> String {
    format!(
        "Command is still running (PID {command_pid}). If nothing else needs attention, end this turn and wait for `<background-task-complete>`; do not poll or reread the log. If it is a server or another command meant to keep running, continue your work. Stop it with `kill -TERM -{command_pid}`. Log: {}\n",
        log_path.display()
    )
}

fn exit_code(status: ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::{Arc, Mutex};

    use rstest::rstest;

    #[derive(Clone, Default)]
    struct SharedWriter(Arc<Mutex<Vec<u8>>>);

    impl Write for SharedWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .expect("writer mutex is available")
                .extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct FinishSignalWriter {
        output: SharedWriter,
        finish_signal: SyncSender<()>,
    }

    impl Write for FinishSignalWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes == [2] {
                self.finish_signal
                    .send(())
                    .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
            }
            self.output.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.output.flush()
        }
    }

    fn worker_connection(messages: Vec<WorkerMessage>, sent: SharedWriter) -> WorkerConnection {
        let (sender, receiver) = mpsc::sync_channel(messages.len().max(1));
        for message in messages {
            sender.send(message).expect("worker message is queued");
        }
        WorkerConnection {
            control: Box::new(sent),
            messages: receiver,
        }
    }

    fn task_output() -> TaskOutput {
        let task_id = Uuid::new_v4().to_string();
        TaskOutput {
            directory: std::env::temp_dir().join(format!("armyknife-agent-bg-{task_id}")),
            task_id,
            log_path: PathBuf::from("/fixture/combined.log"),
        }
    }

    fn pending_task(stdout_path: &str) -> bg_tasks::PendingTask {
        bg_tasks::PendingTask {
            id: "fixture-task".to_owned(),
            description: "Fixture task".to_owned(),
            command: None,
            started_at: chrono::Utc::now(),
            elapsed_seconds: 0,
            stdout_path: PathBuf::from(stdout_path),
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
    fn skips_commands_that_read_logs_of_pending_tasks(
        #[case] stdout_path: &str,
        #[case] shell_command: &str,
    ) {
        let task = pending_task(stdout_path);
        let mut stdout = Vec::new();
        let command_called = std::cell::Cell::new(false);
        let exit_code =
            run_with_pending_log_guard(shell_command, Ok(vec![task]), &mut stdout, || {
                command_called.set(true);
                Ok(17)
            })
            .expect("pending log reads are skipped successfully");

        assert_eq!(
            (
                exit_code,
                stdout,
                command_called.get(),
            ),
            (
                0,
                b"Skipped command: background task fixture-task is still running. End this turn and wait for `<background-task-complete>`; read its log after the completion notification.\n".to_vec(),
                false,
            ),
        );
    }

    #[rstest]
    #[case::unrelated_log(false)]
    #[case::registry_lookup_failed(true)]
    fn runs_commands_when_no_pending_log_match_is_known(#[case] lookup_failed: bool) {
        let task = pending_task("/fixture/armyknife-agent-bg-fixture/fixture.log");
        let pending_tasks = if lookup_failed {
            Err(anyhow::anyhow!("fixture registry error"))
        } else {
            Ok(vec![task])
        };
        let mut stdout = Vec::new();
        let command_called = std::cell::Cell::new(false);
        let exit_code = run_with_pending_log_guard(
            "cat /fixture/other-task.log",
            pending_tasks,
            &mut stdout,
            || {
                command_called.set(true);
                Ok(29)
            },
        )
        .expect("unmatched commands run successfully");

        assert_eq!(
            (exit_code, stdout, command_called.get()),
            (29, Vec::new(), true)
        );
    }

    #[test]
    fn auto_command_returns_the_worker_output_and_exit_code_when_it_finishes_quickly() {
        let sent = SharedWriter::default();
        let control = sent.clone();
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = run_with_worker(
            "fixture-session",
            "fixture command",
            task_output(),
            move |_, _, _| {
                Ok(worker_connection(
                    vec![
                        WorkerMessage::Started,
                        WorkerMessage::Chunk {
                            stream: Stream::Stdout,
                            bytes: b"fixture result".to_vec(),
                        },
                        WorkerMessage::Chunk {
                            stream: Stream::Stderr,
                            bytes: b"fixture warning".to_vec(),
                        },
                        WorkerMessage::Exited {
                            code: 13,
                            elapsed: Duration::from_secs(2),
                        },
                        WorkerMessage::ForegroundResult {
                            code: 13,
                            output_incomplete: false,
                        },
                    ],
                    control,
                ))
            },
            |_| Ok(99),
            (&mut stdout, &mut stderr),
        )
        .expect("quick command completes");

        assert_eq!(
            (
                code,
                stdout,
                stderr,
                sent.0.lock().expect("writer mutex is available").clone()
            ),
            (
                13,
                b"fixture result".to_vec(),
                b"fixture warning".to_vec(),
                vec![2]
            ),
        );
    }

    #[test]
    fn auto_command_uses_the_worker_result_when_a_descendant_keeps_pipes_open() {
        let sent = SharedWriter::default();
        let control = sent.clone();
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = run_with_worker(
            "fixture-session",
            "fixture command",
            task_output(),
            |_, _, _| {
                let (sender, receiver) = mpsc::sync_channel(3);
                sender
                    .send(WorkerMessage::Started)
                    .expect("worker start message is queued");
                sender
                    .send(WorkerMessage::Exited {
                        code: 31,
                        elapsed: Duration::from_secs(2),
                    })
                    .expect("worker exit message is queued");
                sender
                    .send(WorkerMessage::ForegroundResult {
                        code: 31,
                        output_incomplete: true,
                    })
                    .expect("worker result is queued");
                Ok(WorkerConnection {
                    control: Box::new(control),
                    messages: receiver,
                })
            },
            |_| Ok(99),
            (&mut stdout, &mut stderr),
        )
        .expect("wrapper returns when the worker finishes draining output");

        assert_eq!(
            (
                code,
                stdout,
                stderr,
                sent.0.lock().expect("writer mutex is available").clone(),
            ),
            (
                31,
                Vec::new(),
                b"Command output may be incomplete because a child process kept stdout or stderr open after the shell exited.\n".to_vec(),
                vec![2],
            ),
        );
    }

    #[test]
    fn auto_command_waits_for_the_worker_result_after_finish() {
        let sent = SharedWriter::default();
        let (finish_signal, finish_started) = mpsc::sync_channel(1);
        let (message_sender, messages) = mpsc::sync_channel(4);
        message_sender
            .send(WorkerMessage::Started)
            .expect("worker start message is queued");
        message_sender
            .send(WorkerMessage::Exited {
                code: 41,
                elapsed: Duration::from_secs(2),
            })
            .expect("worker exit message is queued");
        let delayed_sender = message_sender.clone();
        let delayed_output = thread::spawn(move || {
            finish_started
                .recv()
                .expect("wrapper sends the finish command");
            thread::sleep(Duration::from_millis(75));
            let _ = delayed_sender.send(WorkerMessage::Chunk {
                stream: Stream::Stdout,
                bytes: b"late output".to_vec(),
            });
            let _ = delayed_sender.send(WorkerMessage::ForegroundResult {
                code: 41,
                output_incomplete: false,
            });
        });
        let control = FinishSignalWriter {
            output: sent.clone(),
            finish_signal,
        };
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = run_with_worker(
            "fixture-session",
            "fixture command",
            task_output(),
            move |_, _, _| {
                Ok(WorkerConnection {
                    control: Box::new(control),
                    messages,
                })
            },
            |_| Ok(99),
            (&mut stdout, &mut stderr),
        )
        .expect("wrapper waits for the worker result after finish");
        delayed_output
            .join()
            .expect("delayed worker output finishes");

        assert_eq!(
            (
                code,
                stdout,
                stderr,
                sent.0.lock().expect("writer mutex is available").clone(),
            ),
            (41, b"late output".to_vec(), Vec::new(), vec![2]),
        );
    }

    #[test]
    fn auto_command_returns_after_handoff_and_sends_the_wait_instructions() {
        let sent = SharedWriter::default();
        let control = sent.clone();
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = run_with_worker(
            "fixture-session",
            "fixture command",
            task_output(),
            move |_, _, _| {
                Ok(worker_connection(
                    vec![
                        WorkerMessage::Started,
                        WorkerMessage::Chunk {
                            stream: Stream::Stdout,
                            bytes: b"partial output".to_vec(),
                        },
                        WorkerMessage::Exited {
                            code: 0,
                            elapsed: Duration::from_secs(9),
                        },
                        WorkerMessage::HandoffAccepted { command_pid: 42 },
                    ],
                    control,
                ))
            },
            |_| Ok(99),
            (&mut stdout, &mut stderr),
        )
        .expect("handoff returns to the caller");

        assert_eq!(
            (
                code,
                stdout,
                stderr,
                sent.0.lock().expect("writer mutex is available").clone(),
            ),
            (
                0,
                b"partial output".to_vec(),
                b"Command is still running (PID 42). If nothing else needs attention, end this turn and wait for `<background-task-complete>`; do not poll or reread the log. If it is a server or another command meant to keep running, continue your work. Stop it with `kill -TERM -42`. Log: /fixture/combined.log\n".to_vec(),
                vec![1],
            ),
        );
    }

    #[test]
    fn auto_command_runs_foreground_when_worker_exits_before_starting() {
        let sent = SharedWriter::default();
        let control = sent.clone();
        let mut fallback_commands = Vec::new();
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = run_with_worker(
            "fixture-session",
            "fixture command",
            task_output(),
            move |_, _, _| {
                let (_sender, receiver) = mpsc::sync_channel(1);
                Ok(WorkerConnection {
                    control: Box::new(control),
                    messages: receiver,
                })
            },
            |command| {
                fallback_commands.push(command.to_owned());
                Ok(29)
            },
            (&mut stdout, &mut stderr),
        )
        .expect("command runs in the foreground after worker startup failure");

        assert_eq!(
            (
                code,
                stdout,
                stderr,
                fallback_commands,
                sent.0.lock().expect("writer mutex is available").clone(),
            ),
            (
                29,
                Vec::new(),
                Vec::new(),
                vec!["fixture command".to_owned()],
                Vec::new(),
            ),
        );
    }

    #[test]
    fn auto_command_runs_foreground_when_the_worker_cannot_start_the_shell() {
        let sent = SharedWriter::default();
        let control = sent.clone();
        let mut fallback_commands = Vec::new();
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = run_with_worker(
            "fixture-session",
            "fixture command",
            task_output(),
            move |_, _, _| {
                Ok(worker_connection(
                    vec![
                        WorkerMessage::Started,
                        WorkerMessage::StartFailed("fixture spawn failure".to_owned()),
                    ],
                    control,
                ))
            },
            |command| {
                fallback_commands.push(command.to_owned());
                Ok(37)
            },
            (&mut stdout, &mut stderr),
        )
        .expect("command falls back when the worker cannot start the shell");

        assert_eq!(
            (
                code,
                stdout,
                stderr,
                fallback_commands,
                sent.0.lock().expect("writer mutex is available").clone(),
            ),
            (
                37,
                Vec::new(),
                Vec::new(),
                vec!["fixture command".to_owned()],
                Vec::new(),
            ),
        );
    }

    #[test]
    fn worker_messages_round_trip_through_the_protocol() {
        let messages = [
            WorkerMessage::Started,
            WorkerMessage::StartFailed("fixture start failure".to_owned()),
            WorkerMessage::Chunk {
                stream: Stream::Stdout,
                bytes: b"fixture output".to_vec(),
            },
            WorkerMessage::Exited {
                code: 17,
                elapsed: Duration::from_millis(8001),
            },
            WorkerMessage::HandoffAccepted { command_pid: 42 },
            WorkerMessage::HandoffRejected("fixture failure".to_owned()),
            WorkerMessage::ForegroundResult {
                code: 17,
                output_incomplete: true,
            },
            WorkerMessage::ReadError {
                stream: Stream::Stderr,
                message: "fixture read error".to_owned(),
            },
        ];
        let encoded = messages
            .iter()
            .map(|message| {
                let mut bytes = Vec::new();
                write_worker_message(&mut bytes, message).expect("protocol encoding succeeds");
                bytes
            })
            .collect::<Vec<_>>();
        let bytes = encoded.concat();
        let mut reader = Cursor::new(bytes);
        let expected = messages.to_vec();
        let actual = (0..messages.len())
            .map(|_| read_worker_message(&mut reader).expect("protocol decoding succeeds"))
            .collect::<Vec<_>>();

        assert_eq!(actual, expected);
    }
}
