use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use indoc::formatdoc;

use super::super::{bg_tasks, window_status};
use super::auto::{AutoWorkerArgs, Stream, WorkerMessage, write_worker_message};
use super::{auto, output, worker};
use crate::commands::agent::bg::undelivered;
use crate::commands::agent::peer::notify;
use crate::shared::{command, sanitize::strip_angle_brackets};

enum Event {
    Chunk {
        stream: Stream,
        bytes: Vec<u8>,
    },
    Eof,
    ReadError {
        stream: Stream,
        message: String,
    },
    Exited {
        status: std::io::Result<ExitStatus>,
        elapsed: Duration,
    },
    Control(std::io::Result<u8>),
}

pub fn run(args: &AutoWorkerArgs) -> Result<()> {
    let started = Instant::now();
    let log = match output::open_output_file(&args.log_file) {
        Ok(log) => Some(log),
        Err(error) => {
            tracing::warn!(
                event = "agent.bg_auto.log_open_failed",
                session = %args.session,
                task = %args.task_id,
                error = %error,
            );
            None
        }
    };
    let log_available = log.is_some();
    let mut command = command::new("/bin/sh");
    command
        .arg("-c")
        .arg(&args.command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = command.spawn().context("failed to start shell command")?;
    let command_pid = child.id();
    let stdout = child
        .stdout
        .take()
        .context("shell stdout pipe was not created")?;
    let stderr = child
        .stderr
        .take()
        .context("shell stderr pipe was not created")?;
    let (sender, receiver) = mpsc::sync_channel(auto::MESSAGE_QUEUE_CAPACITY);
    let exit_state = Arc::new(Mutex::new(None));
    spawn_reader(stdout, Stream::Stdout, sender.clone());
    spawn_reader(stderr, Stream::Stderr, sender.clone());
    spawn_waiter(child, started, sender.clone(), exit_state.clone());
    spawn_control_reader(sender);

    supervise(
        args,
        command_pid,
        receiver,
        log,
        log_available,
        exit_state,
        &mut io::stdout().lock(),
    )
}

fn spawn_reader<R: Read + Send + 'static>(
    mut reader: R,
    stream: Stream,
    sender: SyncSender<Event>,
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
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => {
                    let _ = sender.send(Event::ReadError {
                        stream,
                        message: error.to_string(),
                    });
                    let _ = sender.send(Event::Eof);
                    break;
                }
            }
        }
    }));
}

fn spawn_waiter(
    mut child: Child,
    started: Instant,
    sender: SyncSender<Event>,
    exit_state: Arc<Mutex<Option<(i32, Duration)>>>,
) {
    drop(thread::spawn(move || {
        let status = child.wait();
        let elapsed = started.elapsed();
        let code = status
            .as_ref()
            .map(|status| exit_code(status.clone()))
            .unwrap_or(1);
        *exit_state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((code, elapsed));
        let _ = sender.send(Event::Exited { status, elapsed });
    }));
}

fn spawn_control_reader(sender: SyncSender<Event>) {
    drop(thread::spawn(move || {
        let mut stdin = io::stdin();
        loop {
            let mut byte = [0];
            match stdin.read_exact(&mut byte) {
                Ok(()) => {
                    if sender.send(Event::Control(Ok(byte[0]))).is_err() {
                        break;
                    }
                }
                Err(error) => {
                    let _ = sender.send(Event::Control(Err(error)));
                    break;
                }
            }
        }
    }));
}

fn supervise(
    args: &AutoWorkerArgs,
    command_pid: u32,
    receiver: Receiver<Event>,
    mut log: Option<File>,
    log_available: bool,
    exit_state: Arc<Mutex<Option<(i32, Duration)>>>,
    protocol: &mut impl Write,
) -> Result<()> {
    let mut status = None;
    let mut eof_count = 0;
    let mut handed_off = false;
    let mut finish_requested = false;
    let mut log_incomplete = Vec::new();
    if let Err(error) = write_worker_message(protocol, &WorkerMessage::Started) {
        tracing::info!(
            event = "agent.bg_auto.parent_disconnected",
            session = %args.session,
            task = %args.task_id,
            error = %error,
        );
        accept_handoff(
            args,
            command_pid,
            log_available,
            &mut handed_off,
            &mut log_incomplete,
            protocol,
        );
    }

    loop {
        let event = receiver
            .recv()
            .context("background command event stream closed")?;
        match event {
            Event::Chunk { stream, bytes } => {
                if let Some(log) = log.as_mut()
                    && let Err(error) = log.write_all(&bytes)
                {
                    log_incomplete.push("log write failed".to_owned());
                    tracing::warn!(
                        event = "agent.bg_auto.log_write_failed",
                        session = %args.session,
                        task = %args.task_id,
                        error = %error,
                    );
                }
                if !handed_off
                    && let Err(error) =
                        write_worker_message(protocol, &WorkerMessage::Chunk { stream, bytes })
                {
                    tracing::info!(
                        event = "agent.bg_auto.parent_disconnected",
                        session = %args.session,
                        task = %args.task_id,
                        error = %error,
                    );
                    finish_requested = false;
                    accept_handoff(
                        args,
                        command_pid,
                        log_available,
                        &mut handed_off,
                        &mut log_incomplete,
                        protocol,
                    );
                }
            }
            Event::Eof => eof_count += 1,
            Event::ReadError { stream, message } => {
                let label = stream_name(stream);
                log_incomplete.push(format!("{label} read failed"));
                tracing::warn!(
                    event = "agent.bg_auto.pipe_read_failed",
                    session = %args.session,
                    task = %args.task_id,
                    stream = label,
                    error = %message,
                );
                if !handed_off && !finish_requested {
                    let _ = write_worker_message(
                        protocol,
                        &WorkerMessage::ReadError { stream, message },
                    );
                }
            }
            Event::Exited {
                status: child_status,
                elapsed,
            } => {
                let code = match child_status {
                    Ok(status) => exit_code(status),
                    Err(error) => {
                        tracing::warn!(
                            event = "agent.bg_auto.wait_failed",
                            session = %args.session,
                            task = %args.task_id,
                            error = %error,
                        );
                        log_incomplete.push("exit status unavailable".to_owned());
                        1
                    }
                };
                status = Some(code);
                if !handed_off && !finish_requested {
                    if let Err(error) =
                        write_worker_message(protocol, &WorkerMessage::Exited { code, elapsed })
                    {
                        tracing::info!(
                            event = "agent.bg_auto.parent_disconnected",
                            session = %args.session,
                            task = %args.task_id,
                            error = %error,
                        );
                        accept_handoff(
                            args,
                            command_pid,
                            log_available,
                            &mut handed_off,
                            &mut log_incomplete,
                            protocol,
                        );
                    }
                }
            }
            Event::Control(Ok(1)) if !handed_off && !finish_requested => {
                let completed_early = exit_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .is_some_and(|(_, elapsed)| elapsed <= auto::FOREGROUND_WINDOW);
                if completed_early {
                    let _ = write_worker_message(
                        protocol,
                        &WorkerMessage::HandoffRejected(
                            "command finished before the handoff deadline".to_owned(),
                        ),
                    );
                } else {
                    accept_handoff(
                        args,
                        command_pid,
                        log_available,
                        &mut handed_off,
                        &mut log_incomplete,
                        protocol,
                    );
                }
            }
            Event::Control(Ok(2)) if !handed_off => finish_requested = true,
            Event::Control(Err(_)) if !handed_off && !finish_requested => {
                accept_handoff(
                    args,
                    command_pid,
                    log_available,
                    &mut handed_off,
                    &mut log_incomplete,
                    protocol,
                );
            }
            Event::Control(Err(_)) if !handed_off => {
                finish_requested = false;
                accept_handoff(
                    args,
                    command_pid,
                    log_available,
                    &mut handed_off,
                    &mut log_incomplete,
                    protocol,
                );
            }
            Event::Control(Err(_)) => {}
            Event::Control(Ok(_)) => {
                anyhow::bail!("unknown command from auto wrapper");
            }
        }

        if let Some(code) = status
            && eof_count >= 2
        {
            if handed_off {
                bg_tasks::clear_best_effort(&args.session, &args.task_id);
                window_status::sync_window_status_for_session(&args.session);
                notify_completion(args, code, &log_incomplete);
            } else if finish_requested {
                let _ = write_worker_message(protocol, &WorkerMessage::ForegroundResult(code));
            } else {
                continue;
            }
            return Ok(());
        }
    }
}

fn accept_handoff(
    args: &AutoWorkerArgs,
    command_pid: u32,
    log_available: bool,
    handed_off: &mut bool,
    log_incomplete: &mut Vec<String>,
    protocol: &mut impl Write,
) {
    if !log_available {
        log_incomplete.push("combined log unavailable".to_owned());
        let _ = write_worker_message(
            protocol,
            &WorkerMessage::HandoffRejected("combined log unavailable".to_owned()),
        );
        return;
    }
    match register_task(args, command_pid) {
        Ok(()) => {
            *handed_off = true;
            let _ = write_worker_message(protocol, &WorkerMessage::HandoffAccepted { command_pid });
        }
        Err(error) => {
            log_incomplete.push("background registration failed".to_owned());
            tracing::warn!(
                event = "agent.bg_auto.register_failed",
                session = %args.session,
                task = %args.task_id,
                error = %format!("{error:#}"),
            );
            let _ = write_worker_message(
                protocol,
                &WorkerMessage::HandoffRejected(format!("{error:#}")),
            );
        }
    }
}

fn register_task(args: &AutoWorkerArgs, command_pid: u32) -> Result<()> {
    let command = bg_tasks::redact_command_arguments(&[
        "/bin/sh".to_owned(),
        "-c".to_owned(),
        args.command.clone(),
    ]);
    bg_tasks::register(
        &args.session,
        &args.task_id,
        "Shell command",
        &command,
        &args.log_file,
    )?;
    if let Err(error) = bg_tasks::set_worker_pid(&args.session, &args.task_id, std::process::id()) {
        bg_tasks::clear_best_effort(&args.session, &args.task_id);
        return Err(error);
    }
    if let Err(error) = bg_tasks::set_command_pid(&args.session, &args.task_id, command_pid) {
        bg_tasks::clear_best_effort(&args.session, &args.task_id);
        return Err(error);
    }
    window_status::sync_window_status_for_session(&args.session);
    Ok(())
}

fn notify_completion(args: &AutoWorkerArgs, code: i32, log_incomplete: &[String]) {
    let task_id = strip_angle_brackets(&args.task_id);
    let command = strip_angle_brackets(&format!("{:?}", args.command));
    let log_path = strip_angle_brackets(&format!("{:?}", args.log_file));
    let log_note = if log_incomplete.is_empty() {
        String::new()
    } else {
        format!("\n- Log warning: {}", log_incomplete.join(", "))
    };
    let message = formatdoc! {"
        <background-task-complete>
        - Task ID: {task_id}
        - Command: {command}
        - Exit code: {code}
        - Combined log: {log_path}{log_note}
        </background-task-complete>"
    };
    match worker::send_or_save_completion(
        &args.session,
        &args.task_id,
        &message,
        || notify::notify(&args.session, &message, None, None),
        undelivered::save,
        Instant::now,
        thread::sleep,
    ) {
        Ok(_) => tracing::info!(
            event = "agent.bg_auto.completed",
            session = %args.session,
            task = %args.task_id,
            exit_code = code,
        ),
        Err(error) => tracing::warn!(
            event = "agent.bg_auto.notification_failed",
            session = %args.session,
            task = %args.task_id,
            error = %format!("{error:#}"),
        ),
    }
}

fn stream_name(stream: Stream) -> &'static str {
    match stream {
        Stream::Stdout => "stdout",
        Stream::Stderr => "stderr",
    }
}

fn exit_code(status: ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}
