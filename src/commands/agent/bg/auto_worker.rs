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

const FOREGROUND_OUTPUT_DRAIN_WINDOW: Duration = Duration::from_millis(50);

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
        exited_at: Instant,
    },
    Control(std::io::Result<u8>),
}

trait WorkerEffects {
    fn register_task(&mut self, args: &AutoWorkerArgs, command_pid: u32) -> Result<()>;
    fn complete_task(&mut self, args: &AutoWorkerArgs, code: i32, log_incomplete: &[String]);
}

struct ProductionEffects;

impl WorkerEffects for ProductionEffects {
    fn register_task(&mut self, args: &AutoWorkerArgs, command_pid: u32) -> Result<()> {
        register_task(args, command_pid)
    }

    fn complete_task(&mut self, args: &AutoWorkerArgs, code: i32, log_incomplete: &[String]) {
        bg_tasks::clear_best_effort(&args.session, &args.task_id);
        window_status::sync_window_status_for_session(&args.session);
        notify_completion(args, code, log_incomplete);
    }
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
    let mut effects = ProductionEffects;

    supervise(
        args,
        command_pid,
        receiver,
        log,
        log_available,
        exit_state,
        &mut io::stdout().lock(),
        FOREGROUND_OUTPUT_DRAIN_WINDOW,
        &mut effects,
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
        let exited_at = Instant::now();
        let elapsed = started.elapsed();
        let code = status
            .as_ref()
            .map(|status| exit_code(*status))
            .unwrap_or(1);
        *exit_state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((code, elapsed));
        let _ = sender.send(Event::Exited {
            status,
            elapsed,
            exited_at,
        });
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
    output_drain_window: Duration,
    effects: &mut impl WorkerEffects,
) -> Result<()> {
    let mut status = None;
    let mut eof_count = 0;
    let mut handed_off = false;
    let mut finish_requested = false;
    let mut exited_at = None;
    let mut log_incomplete = Vec::new();
    if let Err(error) = write_worker_message(protocol, &WorkerMessage::Started) {
        tracing::info!(
            event = "agent.bg_auto.parent_disconnected",
            session = %args.session,
            task = %args.task_id,
            error = %error,
        );
    }

    loop {
        let event = if (finish_requested || handed_off)
            && let Some(exited_at) = exited_at
        {
            match receiver.recv_timeout(output_drain_window.saturating_sub(exited_at.elapsed())) {
                Ok(event) => event,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if let Some(code) = status {
                        if handed_off {
                            log_incomplete
                                .push("output pipes remained open after command exit".to_owned());
                            effects.complete_task(args, code, &log_incomplete);
                        } else {
                            let _ = write_worker_message(
                                protocol,
                                &WorkerMessage::ForegroundResult(code),
                            );
                        }
                        return Ok(());
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    anyhow::bail!("background command event stream closed");
                }
            }
        } else {
            receiver
                .recv()
                .context("background command event stream closed")?
        };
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
                if !handed_off {
                    let _ = write_worker_message(
                        protocol,
                        &WorkerMessage::ReadError { stream, message },
                    );
                }
            }
            Event::Exited {
                status: child_status,
                elapsed,
                exited_at: command_exited_at,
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
                exited_at = Some(command_exited_at);
                if !handed_off
                    && !finish_requested
                    && let Err(error) =
                        write_worker_message(protocol, &WorkerMessage::Exited { code, elapsed })
                {
                    tracing::info!(
                        event = "agent.bg_auto.parent_disconnected",
                        session = %args.session,
                        task = %args.task_id,
                        error = %error,
                    );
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
                        effects,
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
                    effects,
                    protocol,
                );
            }
            Event::Control(Err(_)) => {}
            Event::Control(Ok(_)) => {
                anyhow::bail!("unknown command from auto wrapper");
            }
        }

        if let Some(code) = status {
            let output_drained = eof_count >= 2;
            let drain_window_elapsed =
                exited_at.is_some_and(|exited_at| exited_at.elapsed() >= output_drain_window);
            if handed_off && (output_drained || drain_window_elapsed) {
                if !output_drained {
                    log_incomplete.push("output pipes remained open after command exit".to_owned());
                }
                effects.complete_task(args, code, &log_incomplete);
                return Ok(());
            }
            if !handed_off && finish_requested && (output_drained || drain_window_elapsed) {
                let _ = write_worker_message(protocol, &WorkerMessage::ForegroundResult(code));
                return Ok(());
            }
        }
    }
}

fn accept_handoff(
    args: &AutoWorkerArgs,
    command_pid: u32,
    log_available: bool,
    handed_off: &mut bool,
    log_incomplete: &mut Vec<String>,
    effects: &mut impl WorkerEffects,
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
    match effects.register_task(args, command_pid) {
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc::Sender;

    use rstest::{fixture, rstest};

    use super::*;

    #[derive(Debug, Default, PartialEq, Eq)]
    struct RecordingEffects {
        registered_tasks: Vec<(String, u32)>,
        completed_tasks: Vec<(String, i32, Vec<String>)>,
    }

    impl WorkerEffects for RecordingEffects {
        fn register_task(&mut self, args: &AutoWorkerArgs, command_pid: u32) -> Result<()> {
            self.registered_tasks
                .push((args.session.clone(), command_pid));
            Ok(())
        }

        fn complete_task(&mut self, args: &AutoWorkerArgs, code: i32, log_incomplete: &[String]) {
            self.completed_tasks
                .push((args.session.clone(), code, log_incomplete.to_vec()));
        }
    }

    #[fixture]
    fn worker_args() -> AutoWorkerArgs {
        AutoWorkerArgs {
            session: "fixture-session".to_owned(),
            task_id: "fixture-task".to_owned(),
            log_file: PathBuf::from("/fixture/combined.log"),
            command: "fixture command".to_owned(),
        }
    }

    #[fixture]
    fn recording_effects() -> RecordingEffects {
        RecordingEffects::default()
    }

    #[fixture]
    fn log_file() -> File {
        tempfile::tempfile().expect("temporary log file is available")
    }

    fn event_queue(events: impl IntoIterator<Item = Event>) -> (Receiver<Event>, Sender<Event>) {
        let (sender, receiver) = mpsc::channel();
        for event in events {
            sender.send(event).expect("event receiver is available");
        }
        (receiver, sender)
    }

    fn run_supervise(
        args: &AutoWorkerArgs,
        events: impl IntoIterator<Item = Event>,
        completed_early: Option<(i32, Duration)>,
        log: Option<File>,
        log_available: bool,
        output_drain_window: Duration,
        effects: &mut RecordingEffects,
    ) -> Vec<u8> {
        let (receiver, _sender) = event_queue(events);
        let mut protocol = Vec::new();
        supervise(
            args,
            42,
            receiver,
            log,
            log_available,
            Arc::new(Mutex::new(completed_early)),
            &mut protocol,
            output_drain_window,
            effects,
        )
        .expect("worker supervision succeeds");
        protocol
    }

    fn exit_event(code: i32, elapsed: Duration) -> Event {
        Event::Exited {
            status: Ok(ExitStatus::from_raw(code << 8)),
            elapsed,
            exited_at: Instant::now(),
        }
    }

    fn encoded_messages(messages: &[WorkerMessage]) -> Vec<u8> {
        let mut protocol = Vec::new();
        for message in messages {
            write_worker_message(&mut protocol, message).expect("worker message encodes");
        }
        protocol
    }

    #[rstest]
    fn rejects_handoff_when_the_command_finished_early(
        worker_args: AutoWorkerArgs,
        mut recording_effects: RecordingEffects,
    ) {
        let protocol = run_supervise(
            &worker_args,
            [
                Event::Control(Ok(1)),
                Event::Control(Ok(2)),
                exit_event(0, Duration::from_secs(1)),
                Event::Eof,
                Event::Eof,
            ],
            Some((0, Duration::from_secs(1))),
            None,
            false,
            FOREGROUND_OUTPUT_DRAIN_WINDOW,
            &mut recording_effects,
        );

        assert_eq!(
            (protocol, recording_effects),
            (
                encoded_messages(&[
                    WorkerMessage::Started,
                    WorkerMessage::HandoffRejected(
                        "command finished before the handoff deadline".to_owned(),
                    ),
                    WorkerMessage::ForegroundResult(0),
                ]),
                RecordingEffects::default(),
            ),
        );
    }

    #[rstest]
    fn hands_off_when_the_parent_disconnects(
        worker_args: AutoWorkerArgs,
        log_file: File,
        mut recording_effects: RecordingEffects,
    ) {
        let protocol = run_supervise(
            &worker_args,
            [
                Event::Control(Err(io::Error::from(io::ErrorKind::BrokenPipe))),
                exit_event(0, Duration::from_secs(9)),
                Event::Eof,
                Event::Eof,
            ],
            None,
            Some(log_file),
            true,
            FOREGROUND_OUTPUT_DRAIN_WINDOW,
            &mut recording_effects,
        );

        assert_eq!(
            (protocol, recording_effects),
            (
                encoded_messages(&[
                    WorkerMessage::Started,
                    WorkerMessage::HandoffAccepted { command_pid: 42 },
                ]),
                RecordingEffects {
                    registered_tasks: vec![("fixture-session".to_owned(), 42)],
                    completed_tasks: vec![("fixture-session".to_owned(), 0, Vec::new())],
                },
            ),
        );
    }

    #[rstest]
    fn returns_the_foreground_result_after_finish(
        worker_args: AutoWorkerArgs,
        mut recording_effects: RecordingEffects,
    ) {
        let protocol = run_supervise(
            &worker_args,
            [
                Event::Control(Ok(2)),
                exit_event(13, Duration::from_secs(2)),
                Event::Chunk {
                    stream: Stream::Stdout,
                    bytes: b"trailing bytes".to_vec(),
                },
                Event::Eof,
                Event::Eof,
            ],
            None,
            None,
            false,
            FOREGROUND_OUTPUT_DRAIN_WINDOW,
            &mut recording_effects,
        );

        assert_eq!(
            (protocol, recording_effects),
            (
                encoded_messages(&[
                    WorkerMessage::Started,
                    WorkerMessage::Chunk {
                        stream: Stream::Stdout,
                        bytes: b"trailing bytes".to_vec(),
                    },
                    WorkerMessage::ForegroundResult(13),
                ]),
                RecordingEffects::default(),
            ),
        );
    }

    #[rstest]
    fn disconnect_after_finish_does_not_register_a_background_task(
        worker_args: AutoWorkerArgs,
        mut recording_effects: RecordingEffects,
    ) {
        let protocol = run_supervise(
            &worker_args,
            [
                Event::Control(Ok(2)),
                Event::Control(Err(io::Error::from(io::ErrorKind::BrokenPipe))),
                exit_event(0, Duration::from_secs(2)),
            ],
            None,
            None,
            false,
            Duration::ZERO,
            &mut recording_effects,
        );

        assert_eq!(
            (protocol, recording_effects),
            (
                encoded_messages(&[WorkerMessage::Started, WorkerMessage::ForegroundResult(0),]),
                RecordingEffects::default(),
            ),
        );
    }

    #[rstest]
    fn completes_a_handed_off_task_after_the_output_drain_window(
        worker_args: AutoWorkerArgs,
        log_file: File,
        mut recording_effects: RecordingEffects,
    ) {
        let protocol = run_supervise(
            &worker_args,
            [
                Event::Control(Err(io::Error::from(io::ErrorKind::BrokenPipe))),
                exit_event(23, Duration::from_secs(9)),
            ],
            None,
            Some(log_file),
            true,
            Duration::ZERO,
            &mut recording_effects,
        );

        assert_eq!(
            (protocol, recording_effects),
            (
                encoded_messages(&[
                    WorkerMessage::Started,
                    WorkerMessage::HandoffAccepted { command_pid: 42 },
                ]),
                RecordingEffects {
                    registered_tasks: vec![("fixture-session".to_owned(), 42)],
                    completed_tasks: vec![(
                        "fixture-session".to_owned(),
                        23,
                        vec!["output pipes remained open after command exit".to_owned()],
                    )],
                },
            ),
        );
    }

    #[rstest]
    fn returns_after_the_output_drain_window_without_pipe_eof(
        worker_args: AutoWorkerArgs,
        mut recording_effects: RecordingEffects,
    ) {
        let protocol = run_supervise(
            &worker_args,
            [
                exit_event(17, Duration::from_secs(2)),
                Event::Chunk {
                    stream: Stream::Stdout,
                    bytes: b"last bytes".to_vec(),
                },
                Event::Control(Ok(2)),
            ],
            None,
            None,
            false,
            Duration::ZERO,
            &mut recording_effects,
        );

        assert_eq!(
            (protocol, recording_effects),
            (
                encoded_messages(&[
                    WorkerMessage::Started,
                    WorkerMessage::Exited {
                        code: 17,
                        elapsed: Duration::from_secs(2),
                    },
                    WorkerMessage::Chunk {
                        stream: Stream::Stdout,
                        bytes: b"last bytes".to_vec(),
                    },
                    WorkerMessage::ForegroundResult(17),
                ]),
                RecordingEffects::default(),
            ),
        );
    }
}
