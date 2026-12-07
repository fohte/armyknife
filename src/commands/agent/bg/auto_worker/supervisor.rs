use std::fs::File;
use std::io::{self, Write};
use std::process::ExitStatus;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use super::super::auto::{AutoWorkerArgs, Stream, WorkerMessage, write_worker_message};

pub(super) enum Event {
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
        status: io::Result<ExitStatus>,
        elapsed: Duration,
        exited_at: Instant,
    },
    Control(io::Result<u8>),
}

pub(super) trait WorkerEffects {
    fn register_task(&mut self, args: &AutoWorkerArgs, command_pid: u32) -> Result<()>;
    fn complete_task(&mut self, args: &AutoWorkerArgs, code: i32, log_incomplete: &[String]);
    fn wait_for_receipt(&mut self, args: &AutoWorkerArgs, tool_use_id: &str) -> bool;
    fn finish_without_notification(&mut self);
}

pub(super) struct WorkerEvents {
    receiver: Receiver<Event>,
    exit_state: Arc<Mutex<Option<(i32, Duration)>>>,
}

impl WorkerEvents {
    pub(super) fn new(
        receiver: Receiver<Event>,
        exit_state: Arc<Mutex<Option<(i32, Duration)>>>,
    ) -> Self {
        Self {
            receiver,
            exit_state,
        }
    }
}

pub(super) fn run(
    args: &AutoWorkerArgs,
    command_pid: u32,
    events: WorkerEvents,
    mut log: Option<File>,
    protocol: &mut impl Write,
    output_drain_window: Duration,
    effects: &mut impl WorkerEffects,
) -> Result<()> {
    let WorkerEvents {
        receiver,
        exit_state,
    } = events;
    let mut status = None;
    let mut eof_count = 0;
    let mut handed_off = false;
    let mut finish_requested = false;
    let mut exited_at: Option<Instant> = None;
    let mut log_incomplete = Vec::new();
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
                                &WorkerMessage::ForegroundResult {
                                    code,
                                    output_incomplete: eof_count < 2,
                                },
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
                    .is_some_and(|(_, elapsed)| elapsed <= super::auto::FOREGROUND_WINDOW);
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
                        &mut handed_off,
                        &mut log_incomplete,
                        effects,
                        protocol,
                        log.is_some(),
                    );
                }
            }
            Event::Control(Ok(2)) if !handed_off => finish_requested = true,
            Event::Control(Err(_)) if !handed_off && !finish_requested => {
                if !accept_handoff(
                    args,
                    command_pid,
                    &mut handed_off,
                    &mut log_incomplete,
                    effects,
                    protocol,
                    log.is_some(),
                ) {
                    if let Some(tool_use_id) = args.tool_use_id.as_deref() {
                        super::super::receipt::clear(&args.session, tool_use_id);
                    }
                    handed_off = true;
                }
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
                let _ = write_worker_message(
                    protocol,
                    &WorkerMessage::ForegroundResult {
                        code,
                        output_incomplete: !output_drained,
                    },
                );
                if let Some(tool_use_id) = args.tool_use_id.as_deref() {
                    if effects.wait_for_receipt(args, tool_use_id) {
                        super::super::output::discard_output(&args.task_id, &args.log_file);
                        effects.finish_without_notification();
                    } else {
                        effects.complete_task(args, code, &log_incomplete);
                    }
                } else {
                    effects.finish_without_notification();
                }
                return Ok(());
            }
        }
    }
}

fn accept_handoff(
    args: &AutoWorkerArgs,
    command_pid: u32,
    handed_off: &mut bool,
    log_incomplete: &mut Vec<String>,
    effects: &mut impl WorkerEffects,
    protocol: &mut impl Write,
    log_available: bool,
) -> bool {
    if !log_available {
        log_incomplete.push("combined log unavailable".to_owned());
        let _ = write_worker_message(
            protocol,
            &WorkerMessage::HandoffRejected("combined log unavailable".to_owned()),
        );
        return false;
    }
    match effects.register_task(args, command_pid) {
        Ok(()) => {
            *handed_off = true;
            if let Some(tool_use_id) = args.tool_use_id.as_deref() {
                super::super::receipt::clear(&args.session, tool_use_id);
            }
            let _ = write_worker_message(protocol, &WorkerMessage::HandoffAccepted { command_pid });
            true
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
            false
        }
    }
}

fn stream_name(stream: Stream) -> &'static str {
    match stream {
        Stream::Stdout => "stdout",
        Stream::Stderr => "stderr",
    }
}

pub(super) fn exit_code(status: ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;

    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;
    use std::path::PathBuf;
    use std::sync::mpsc::Sender;

    use rstest::{fixture, rstest};

    use super::super::super::auto::POST_EXIT_OUTPUT_GRACE;
    use super::*;

    #[derive(Debug, Default, PartialEq, Eq)]
    struct RecordingEffects {
        registered_tasks: Vec<(String, u32)>,
        completed_tasks: Vec<(String, i32, Vec<String>)>,
        receipt_waits: Vec<(String, String)>,
        finish_without_notifications: usize,
        receipt_received: bool,
        registration_fails: bool,
    }

    impl WorkerEffects for RecordingEffects {
        fn register_task(&mut self, args: &AutoWorkerArgs, command_pid: u32) -> Result<()> {
            self.registered_tasks
                .push((args.session.clone(), command_pid));
            if self.registration_fails {
                anyhow::bail!("fixture registration failure");
            }
            Ok(())
        }

        fn complete_task(&mut self, args: &AutoWorkerArgs, code: i32, log_incomplete: &[String]) {
            self.completed_tasks
                .push((args.session.clone(), code, log_incomplete.to_vec()));
        }

        fn wait_for_receipt(&mut self, args: &AutoWorkerArgs, tool_use_id: &str) -> bool {
            self.receipt_waits
                .push((args.session.clone(), tool_use_id.to_owned()));
            self.receipt_received
        }

        fn finish_without_notification(&mut self) {
            self.finish_without_notifications += 1;
        }
    }

    #[fixture]
    fn worker_args() -> AutoWorkerArgs {
        AutoWorkerArgs {
            session: "fixture-session".to_owned(),
            task_id: "fixture-task".to_owned(),
            log_file: PathBuf::from("/fixture/combined.log"),
            tool_use_id: None,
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
        output_drain_window: Duration,
        effects: &mut RecordingEffects,
    ) -> Vec<u8> {
        let (receiver, _sender) = event_queue(events);
        let mut protocol = encoded_messages(&[WorkerMessage::Started]);
        run(
            args,
            42,
            WorkerEvents::new(receiver, Arc::new(Mutex::new(completed_early))),
            log,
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
            POST_EXIT_OUTPUT_GRACE,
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
                    WorkerMessage::ForegroundResult {
                        code: 0,
                        output_incomplete: false,
                    },
                ]),
                RecordingEffects {
                    finish_without_notifications: 1,
                    ..RecordingEffects::default()
                },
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
            POST_EXIT_OUTPUT_GRACE,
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
                    ..RecordingEffects::default()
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
            POST_EXIT_OUTPUT_GRACE,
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
                    WorkerMessage::ForegroundResult {
                        code: 13,
                        output_incomplete: false,
                    },
                ]),
                RecordingEffects {
                    finish_without_notifications: 1,
                    ..RecordingEffects::default()
                },
            ),
        );
    }

    #[rstest]
    fn returns_short_command_output_without_notification_after_receipt(
        mut worker_args: AutoWorkerArgs,
        mut recording_effects: RecordingEffects,
    ) {
        let output_directory = tempfile::tempdir().expect("output directory is available");
        worker_args.log_file = output_directory.path().join("combined.log");
        worker_args.tool_use_id = Some("tool-call".to_owned());
        recording_effects.receipt_received = true;
        let protocol = run_supervise(
            &worker_args,
            [
                Event::Control(Ok(2)),
                exit_event(0, Duration::from_secs(2)),
                Event::Eof,
                Event::Eof,
            ],
            None,
            None,
            POST_EXIT_OUTPUT_GRACE,
            &mut recording_effects,
        );

        assert_eq!(
            (protocol, recording_effects),
            (
                encoded_messages(&[
                    WorkerMessage::Started,
                    WorkerMessage::ForegroundResult {
                        code: 0,
                        output_incomplete: false,
                    },
                ]),
                RecordingEffects {
                    receipt_waits: vec![("fixture-session".to_owned(), "tool-call".to_owned())],
                    receipt_received: true,
                    finish_without_notifications: 1,
                    ..RecordingEffects::default()
                },
            ),
        );
    }

    #[rstest]
    fn notifies_when_a_short_command_has_no_receipt(
        mut worker_args: AutoWorkerArgs,
        mut recording_effects: RecordingEffects,
    ) {
        worker_args.tool_use_id = Some("tool-call".to_owned());
        let protocol = run_supervise(
            &worker_args,
            [
                Event::Control(Ok(2)),
                exit_event(9, Duration::from_secs(4)),
                Event::Eof,
                Event::Eof,
            ],
            None,
            None,
            POST_EXIT_OUTPUT_GRACE,
            &mut recording_effects,
        );

        assert_eq!(
            (protocol, recording_effects),
            (
                encoded_messages(&[
                    WorkerMessage::Started,
                    WorkerMessage::ForegroundResult {
                        code: 9,
                        output_incomplete: false,
                    },
                ]),
                RecordingEffects {
                    receipt_waits: vec![("fixture-session".to_owned(), "tool-call".to_owned())],
                    completed_tasks: vec![("fixture-session".to_owned(), 9, Vec::new())],
                    ..RecordingEffects::default()
                },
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
            Duration::ZERO,
            &mut recording_effects,
        );

        assert_eq!(
            (protocol, recording_effects),
            (
                encoded_messages(&[
                    WorkerMessage::Started,
                    WorkerMessage::ForegroundResult {
                        code: 0,
                        output_incomplete: true,
                    },
                ]),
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
                    ..RecordingEffects::default()
                },
            ),
        );
    }

    #[rstest]
    fn notifies_after_handoff_registration_fails_and_the_wrapper_disconnects(
        worker_args: AutoWorkerArgs,
        log_file: File,
        mut recording_effects: RecordingEffects,
    ) {
        recording_effects.registration_fails = true;
        let protocol = run_supervise(
            &worker_args,
            [
                Event::Control(Ok(1)),
                Event::Control(Err(io::Error::from(io::ErrorKind::BrokenPipe))),
                exit_event(7, Duration::from_secs(9)),
                Event::Eof,
                Event::Eof,
            ],
            None,
            Some(log_file),
            POST_EXIT_OUTPUT_GRACE,
            &mut recording_effects,
        );

        assert_eq!(
            (protocol, recording_effects),
            (
                encoded_messages(&[
                    WorkerMessage::Started,
                    WorkerMessage::HandoffRejected("fixture registration failure".to_owned()),
                    WorkerMessage::HandoffRejected("fixture registration failure".to_owned()),
                ]),
                RecordingEffects {
                    registered_tasks: vec![
                        ("fixture-session".to_owned(), 42),
                        ("fixture-session".to_owned(), 42),
                    ],
                    completed_tasks: vec![(
                        "fixture-session".to_owned(),
                        7,
                        vec![
                            "background registration failed".to_owned(),
                            "background registration failed".to_owned(),
                        ]
                    )],
                    registration_fails: true,
                    ..RecordingEffects::default()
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
                    WorkerMessage::ForegroundResult {
                        code: 17,
                        output_incomplete: true,
                    },
                ]),
                RecordingEffects::default(),
            ),
        );
    }
}
