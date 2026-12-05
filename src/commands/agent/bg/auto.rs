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

use super::super::{store, types::SessionStatus};
use super::output;
use crate::infra::process;
use crate::shared::{command, env_var::EnvVars};

pub(super) const FOREGROUND_WINDOW: Duration = Duration::from_secs(8);
const POST_EXIT_OUTPUT_GRACE: Duration = Duration::from_millis(50);
pub(super) const MESSAGE_QUEUE_CAPACITY: usize = 32;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stream {
    Stdout,
    Stderr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WorkerMessage {
    Started,
    Chunk { stream: Stream, bytes: Vec<u8> },
    Exited { code: i32, elapsed: Duration },
    HandoffAccepted { command_pid: u32 },
    HandoffRejected(String),
    ForegroundResult(i32),
    ReadError { stream: Stream, message: String },
}

pub(super) enum WorkerCommand {
    Handoff,
    Finish,
}

struct TaskOutput {
    task_id: String,
    directory: PathBuf,
    log_path: PathBuf,
}

struct WorkerConnection {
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
        POST_EXIT_OUTPUT_GRACE,
        run_foreground,
        &mut io::stdout(),
        &mut io::stderr(),
    )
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

fn run_with_worker(
    session_id: &str,
    shell_command: &str,
    output: TaskOutput,
    launch: impl FnOnce(&str, &str, &TaskOutput) -> Result<WorkerConnection>,
    post_exit_output_grace: Duration,
    mut run_foreground: impl FnMut(&str) -> Result<i32>,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> Result<i32> {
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
    let mut finish_started_at = None;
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

        let timeout = if handoff_sent {
            None
        } else if finish_sent {
            finish_started_at
                .map(|started: Instant| post_exit_output_grace.saturating_sub(started.elapsed()))
        } else {
            started.map(|started: Instant| FOREGROUND_WINDOW.saturating_sub(started.elapsed()))
        };
        let message = match timeout {
            Some(timeout) => match worker.messages.recv_timeout(timeout) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => {
                    if finish_started_at.is_some()
                        && let Some(code) = exit_code
                    {
                        write_chunks(&chunks, stdout, stderr)?;
                        output.discard();
                        return Ok(code);
                    }
                    continue;
                }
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
            output.discard();
            anyhow::bail!("detached background worker stopped before reporting its result");
        };

        match message {
            WorkerMessage::Started => {
                started.get_or_insert_with(Instant::now);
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
                    finish_started_at = Some(Instant::now());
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
                handoff_sent = true;
            }
            WorkerMessage::ForegroundResult(code) => {
                write_chunks(&chunks, stdout, stderr)?;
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

pub(super) fn write_worker_message(
    writer: &mut impl Write,
    message: &WorkerMessage,
) -> io::Result<()> {
    match message {
        WorkerMessage::Started => writer.write_all(&[7])?,
        WorkerMessage::Chunk { stream, bytes } => {
            writer.write_all(&[1, stream_tag(*stream)])?;
            write_bytes(writer, bytes)?;
        }
        WorkerMessage::Exited { code, elapsed } => {
            writer.write_all(&[2])?;
            writer.write_all(&code.to_le_bytes())?;
            let elapsed_nanos = elapsed.as_nanos().min(u64::MAX as u128) as u64;
            writer.write_all(&elapsed_nanos.to_le_bytes())?;
        }
        WorkerMessage::HandoffAccepted { command_pid } => {
            writer.write_all(&[3])?;
            writer.write_all(&command_pid.to_le_bytes())?;
        }
        WorkerMessage::HandoffRejected(reason) => {
            writer.write_all(&[4])?;
            write_bytes(writer, reason.as_bytes())?;
        }
        WorkerMessage::ForegroundResult(code) => {
            writer.write_all(&[5])?;
            writer.write_all(&code.to_le_bytes())?;
        }
        WorkerMessage::ReadError { stream, message } => {
            writer.write_all(&[6, stream_tag(*stream)])?;
            write_bytes(writer, message.as_bytes())?;
        }
    }
    writer.flush()
}

fn read_worker_message(reader: &mut impl Read) -> io::Result<WorkerMessage> {
    let mut tag = [0];
    reader.read_exact(&mut tag)?;
    match tag[0] {
        7 => Ok(WorkerMessage::Started),
        1 => {
            let mut stream = [0];
            reader.read_exact(&mut stream)?;
            Ok(WorkerMessage::Chunk {
                stream: parse_stream(stream[0])?,
                bytes: read_bytes(reader)?,
            })
        }
        2 => {
            let mut code = [0; 4];
            let mut elapsed = [0; 8];
            reader.read_exact(&mut code)?;
            reader.read_exact(&mut elapsed)?;
            Ok(WorkerMessage::Exited {
                code: i32::from_le_bytes(code),
                elapsed: Duration::from_nanos(u64::from_le_bytes(elapsed)),
            })
        }
        3 => {
            let mut pid = [0; 4];
            reader.read_exact(&mut pid)?;
            Ok(WorkerMessage::HandoffAccepted {
                command_pid: u32::from_le_bytes(pid),
            })
        }
        4 => Ok(WorkerMessage::HandoffRejected(read_text(reader)?)),
        5 => {
            let mut code = [0; 4];
            reader.read_exact(&mut code)?;
            Ok(WorkerMessage::ForegroundResult(i32::from_le_bytes(code)))
        }
        6 => {
            let mut stream = [0];
            reader.read_exact(&mut stream)?;
            Ok(WorkerMessage::ReadError {
                stream: parse_stream(stream[0])?,
                message: read_text(reader)?,
            })
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unknown background worker message",
        )),
    }
}

fn write_bytes(writer: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    let length = u32::try_from(bytes.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "message is too large"))?;
    writer.write_all(&length.to_le_bytes())?;
    writer.write_all(bytes)
}

fn read_bytes(reader: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    reader.read_exact(&mut length)?;
    let mut bytes = vec![0; u32::from_le_bytes(length) as usize];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn read_text(reader: &mut impl Read) -> io::Result<String> {
    String::from_utf8(read_bytes(reader)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn stream_tag(stream: Stream) -> u8 {
    match stream {
        Stream::Stdout => 1,
        Stream::Stderr => 2,
    }
}

fn parse_stream(stream: u8) -> io::Result<Stream> {
    match stream {
        1 => Ok(Stream::Stdout),
        2 => Ok(Stream::Stderr),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unknown output stream",
        )),
    }
}

fn write_chunks(
    chunks: &[(Stream, Vec<u8>)],
    stdout: &mut impl Write,
    stderr: &mut impl Write,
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

fn write_output(writer: &mut impl Write, bytes: &[u8]) -> Result<()> {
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
                        WorkerMessage::ForegroundResult(13),
                    ],
                    control,
                ))
            },
            POST_EXIT_OUTPUT_GRACE,
            |_| Ok(99),
            &mut stdout,
            &mut stderr,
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
    fn auto_command_returns_after_the_output_grace_when_a_descendant_keeps_pipes_open() {
        let sent = SharedWriter::default();
        let control = sent.clone();
        let mut sender_guard = None;
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = run_with_worker(
            "fixture-session",
            "fixture command",
            task_output(),
            |_, _, _| {
                let (sender, receiver) = mpsc::sync_channel(2);
                sender
                    .send(WorkerMessage::Started)
                    .expect("worker start message is queued");
                sender
                    .send(WorkerMessage::Exited {
                        code: 31,
                        elapsed: Duration::from_secs(2),
                    })
                    .expect("worker exit message is queued");
                sender_guard = Some(sender);
                Ok(WorkerConnection {
                    control: Box::new(control),
                    messages: receiver,
                })
            },
            Duration::ZERO,
            |_| Ok(99),
            &mut stdout,
            &mut stderr,
        )
        .expect("wrapper returns when output pipes stay open");

        assert_eq!(
            (
                code,
                stdout,
                stderr,
                sent.0.lock().expect("writer mutex is available").clone(),
            ),
            (31, Vec::new(), Vec::new(), vec![2]),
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
            POST_EXIT_OUTPUT_GRACE,
            |_| Ok(99),
            &mut stdout,
            &mut stderr,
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
            POST_EXIT_OUTPUT_GRACE,
            |command| {
                fallback_commands.push(command.to_owned());
                Ok(29)
            },
            &mut stdout,
            &mut stderr,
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
    fn worker_messages_round_trip_through_the_protocol() {
        let messages = [
            WorkerMessage::Started,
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
            WorkerMessage::ForegroundResult(17),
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
