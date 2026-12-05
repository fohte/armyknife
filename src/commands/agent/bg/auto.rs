use std::fs;
use std::io::{Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::Args;
use indoc::formatdoc;
use uuid::Uuid;

use super::super::{bg_tasks, store, types::SessionStatus, window_status};
use super::{output, worker};
use crate::commands::agent::bg::undelivered;
use crate::commands::agent::peer::notify;
use crate::shared::{command, env_var::EnvVars};

const FOREGROUND_WINDOW: Duration = Duration::from_secs(8);

#[derive(Args, Clone, PartialEq, Eq)]
pub struct AutoArgs {
    /// Shell command to run.
    #[arg(required = true, allow_hyphen_values = true)]
    pub command: String,
}

#[derive(Clone, Copy)]
enum Stream {
    Stdout,
    Stderr,
}

enum Event {
    Chunk {
        stream: Stream,
        bytes: Vec<u8>,
        elapsed: Duration,
    },
    Eof,
    Exited {
        status: std::io::Result<ExitStatus>,
        elapsed: Duration,
    },
}

struct TaskOutput {
    task_id: String,
    directory: PathBuf,
    log_path: PathBuf,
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
    let Some(session_id) = active_session_id() else {
        return run_foreground(&args.command);
    };
    if !stdin_is_pipe() {
        return run_foreground(&args.command);
    }
    let output = match TaskOutput::create() {
        Ok(output) => output,
        Err(_) => return run_foreground(&args.command),
    };
    let log = match output::open_output_file(&output.log_path) {
        Ok(log) => log,
        Err(_) => {
            output.discard();
            return run_foreground(&args.command);
        }
    };
    run_auto(&session_id, &args.command, output, log)
}

fn active_session_id() -> Option<String> {
    let session_id = EnvVars::load().own_session_id()?;
    store::load_session(&session_id)
        .ok()
        .flatten()
        .filter(|session| session.status != SessionStatus::Ended)
        .map(|_| session_id)
}

fn stdin_is_pipe() -> bool {
    // Codex uses a pipe for non-PTY exec commands; terminal commands need their
    // original foreground process group and interactive stdin behavior.
    // SAFETY: STDIN_FILENO is a valid libc file descriptor constant.
    unsafe { libc::isatty(libc::STDIN_FILENO) == 0 }
}

fn run_foreground(command: &str) -> Result<i32> {
    let status = command::new("/bin/sh")
        .arg("-c")
        .arg(command)
        .status()
        .context("failed to run shell command")?;
    Ok(exit_code(status))
}

fn run_auto(
    session_id: &str,
    command_text: &str,
    output: TaskOutput,
    log: fs::File,
) -> Result<i32> {
    let started = Instant::now();
    let mut command = command::new("/bin/sh");
    command
        .arg("-c")
        .arg(command_text)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(_) => {
            output.discard();
            return run_foreground(command_text);
        }
    };
    let command_pid = child.id();
    let stdout = child
        .stdout
        .take()
        .context("shell stdout pipe was not created")?;
    let stderr = child
        .stderr
        .take()
        .context("shell stderr pipe was not created")?;
    let (sender, receiver) = mpsc::channel();
    spawn_reader(stdout, Stream::Stdout, sender.clone(), started);
    spawn_reader(stderr, Stream::Stderr, sender.clone(), started);
    let exit_sender = sender.clone();
    drop(sender);
    drop(thread::spawn(move || {
        let status = child.wait();
        let _ = exit_sender.send(Event::Exited {
            status,
            elapsed: started.elapsed(),
        });
    }));

    collect(
        receiver,
        session_id,
        command_text,
        command_pid,
        started,
        output,
        log,
    )
}

fn spawn_reader<R: Read + Send + 'static>(
    mut reader: R,
    stream: Stream,
    sender: Sender<Event>,
    started: Instant,
) {
    drop(thread::spawn(move || {
        let mut buffer = [0_u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => {
                    let _ = sender.send(Event::Eof);
                    break;
                }
                Ok(length) => {
                    if sender
                        .send(Event::Chunk {
                            stream,
                            bytes: buffer[..length].to_vec(),
                            elapsed: started.elapsed(),
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => {
                    let _ = sender.send(Event::Eof);
                    break;
                }
            }
        }
    }));
}

fn collect(
    receiver: Receiver<Event>,
    session_id: &str,
    command_text: &str,
    command_pid: u32,
    started: Instant,
    output: TaskOutput,
    mut log: fs::File,
) -> Result<i32> {
    let mut chunks = Vec::new();
    let mut status = None;
    let mut status_elapsed = None;
    let mut eof_count = 0;
    let mut background = false;
    let mut handoff_attempted = false;

    loop {
        let timeout = FOREGROUND_WINDOW.saturating_sub(started.elapsed());
        let event = if background || handoff_attempted {
            receiver.recv().ok()
        } else if let Some(elapsed) = status_elapsed.filter(|elapsed| *elapsed <= FOREGROUND_WINDOW)
        {
            if eof_count >= 2 {
                break;
            }
            let eof_timeout = (started + elapsed + Duration::from_millis(50))
                .saturating_duration_since(Instant::now());
            match receiver.recv_timeout(eof_timeout) {
                Ok(event) => Some(event),
                Err(_) => break,
            }
        } else {
            match receiver.recv_timeout(timeout) {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Disconnected) => None,
                Err(RecvTimeoutError::Timeout) => {
                    for event in receiver.try_iter() {
                        process_event(
                            event,
                            &mut log,
                            &mut chunks,
                            &mut status,
                            &mut status_elapsed,
                            &mut eof_count,
                            !background,
                        )?;
                    }
                    if status_elapsed.is_some_and(|elapsed| elapsed <= FOREGROUND_WINDOW) {
                        continue;
                    }
                    handoff_attempted = true;
                    if let Err(error) = detach_self() {
                        tracing::warn!(
                            event = "agent.bg_auto.detach_failed",
                            error = %error,
                        );
                    } else {
                        match register_task(session_id, command_text, command_pid, &output) {
                            Ok(()) => {
                                background = true;
                                let (stdout, stderr) = foreground_output(&chunks, true);
                                log_handoff_output(
                                    "stdout",
                                    write_output(&mut std::io::stdout(), &stdout),
                                );
                                log_handoff_output(
                                    "stderr",
                                    write_output(&mut std::io::stderr(), &stderr),
                                );
                                let notice = handoff_notice(command_pid, &output.log_path);
                                log_handoff_output(
                                    "notice",
                                    write_output(&mut std::io::stderr(), notice.as_bytes()),
                                );
                            }
                            Err(error) => tracing::warn!(
                                event = "agent.bg_auto.register_failed",
                                session = %session_id,
                                error = %format!("{error:#}"),
                            ),
                        }
                    }
                    continue;
                }
            }
        };
        let Some(event) = event else {
            break;
        };
        process_event(
            event,
            &mut log,
            &mut chunks,
            &mut status,
            &mut status_elapsed,
            &mut eof_count,
            !background,
        )?;
        if status.is_some() && eof_count >= 2 {
            break;
        }
    }

    if background {
        let code = status.map(exit_code).unwrap_or(1);
        bg_tasks::clear_best_effort(session_id, &output.task_id);
        window_status::sync_window_status_for_session(session_id);
        notify_completion(session_id, command_text, &output, code);
        Ok(0)
    } else {
        let (stdout, stderr) = foreground_output(&chunks, false);
        write_output(&mut std::io::stdout(), &stdout)?;
        write_output(&mut std::io::stderr(), &stderr)?;
        let status = status.context("shell command exited without a status")?;
        output.discard();
        Ok(exit_code(status))
    }
}

fn process_event(
    event: Event,
    log: &mut fs::File,
    chunks: &mut Vec<(Stream, Vec<u8>, Duration)>,
    status: &mut Option<ExitStatus>,
    status_elapsed: &mut Option<Duration>,
    eof_count: &mut usize,
    retain_output: bool,
) -> Result<()> {
    match event {
        Event::Chunk {
            stream,
            bytes,
            elapsed,
        } => {
            if let Err(error) = log.write_all(&bytes) {
                tracing::warn!(event = "agent.bg_auto.log_write_failed", error = %error);
            }
            if retain_output {
                chunks.push((stream, bytes, elapsed));
            }
        }
        Event::Eof => *eof_count += 1,
        Event::Exited {
            status: child_status,
            elapsed,
        } => {
            *status_elapsed = Some(elapsed);
            *status = Some(child_status.context("failed to wait for shell command")?);
        }
    }
    Ok(())
}

fn foreground_output(
    chunks: &[(Stream, Vec<u8>, Duration)],
    before_handoff: bool,
) -> (Vec<u8>, Vec<u8>) {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    for (stream, bytes, elapsed) in chunks {
        if before_handoff && *elapsed > FOREGROUND_WINDOW {
            continue;
        }
        match stream {
            Stream::Stdout => stdout.extend_from_slice(bytes),
            Stream::Stderr => stderr.extend_from_slice(bytes),
        }
    }
    (stdout, stderr)
}

fn register_task(
    session_id: &str,
    command_text: &str,
    command_pid: u32,
    output: &TaskOutput,
) -> Result<()> {
    let command = bg_tasks::redact_command_arguments(&[
        "/bin/sh".to_string(),
        "-c".to_string(),
        command_text.to_string(),
    ]);
    bg_tasks::register(
        session_id,
        &output.task_id,
        "Shell command",
        &command,
        &output.log_path,
    )?;
    if let Err(error) = bg_tasks::set_worker_pid(session_id, &output.task_id, std::process::id()) {
        bg_tasks::clear_best_effort(session_id, &output.task_id);
        return Err(error);
    }
    if let Err(error) = bg_tasks::set_command_pid(session_id, &output.task_id, command_pid) {
        bg_tasks::clear_best_effort(session_id, &output.task_id);
        return Err(error);
    }
    window_status::sync_window_status_for_session(session_id);
    Ok(())
}

fn detach_self() -> std::io::Result<()> {
    // SAFETY: setsid only changes this process's session membership.
    let result = unsafe { libc::setsid() };
    if result == -1 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn handoff_notice(command_pid: u32, log_path: &std::path::Path) -> String {
    format!(
        "Command is still running (PID {command_pid}). If nothing else needs attention, end this turn and wait for `<background-task-complete>`; do not poll or reread the log. If it is a server or another command meant to keep running, continue your work. Stop it with `kill -TERM -{command_pid}`. Log: {}\n",
        log_path.display()
    )
}

fn notify_completion(session_id: &str, command_text: &str, output: &TaskOutput, code: i32) {
    let message = formatdoc! {"
        <background-task-complete>
        - Task ID: {task_id}
        - Command: {command_text:?}
        - Exit code: {code}
        - Combined log: {log_path:?}
        </background-task-complete>",
        task_id = output.task_id,
        log_path = output.log_path,
    };
    match worker::send_or_save_completion(
        session_id,
        &output.task_id,
        &message,
        || notify::notify(session_id, &message, None, None),
        undelivered::save,
        Instant::now,
        thread::sleep,
    ) {
        Ok(_) => tracing::info!(
            event = "agent.bg_auto.completed",
            session = %session_id,
            task = %output.task_id,
            exit_code = code,
        ),
        Err(error) => tracing::warn!(
            event = "agent.bg_auto.notification_failed",
            session = %session_id,
            task = %output.task_id,
            error = %format!("{error:#}"),
        ),
    }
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

fn exit_code(status: ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::foreground_returns_output_through_completion(
        false,
        (b"firstlater".to_vec(), b"warning".to_vec()),
    )]
    #[case::background_returns_output_before_handoff(
        true,
        (b"first".to_vec(), b"warning".to_vec()),
    )]
    fn foreground_output_preserves_each_stream(
        #[case] before_handoff: bool,
        #[case] expected: (Vec<u8>, Vec<u8>),
    ) {
        let chunks = vec![
            (Stream::Stdout, b"first".to_vec(), Duration::from_secs(1)),
            (Stream::Stderr, b"warning".to_vec(), Duration::from_secs(2)),
            (Stream::Stdout, b"later".to_vec(), Duration::from_secs(9)),
        ];

        assert_eq!(foreground_output(&chunks, before_handoff), expected);
    }

    #[test]
    fn handoff_notice_tells_the_agent_to_wait_or_stop_the_command() {
        assert_eq!(
            handoff_notice(42, std::path::Path::new("/fixture/background.log")),
            "Command is still running (PID 42). If nothing else needs attention, end this turn and wait for `<background-task-complete>`; do not poll or reread the log. If it is a server or another command meant to keep running, continue your work. Stop it with `kill -TERM -42`. Log: /fixture/background.log\n",
        );
    }
}
