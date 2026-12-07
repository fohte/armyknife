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
                            finish_foreground(
                                args,
                                code,
                                eof_count < 2,
                                &log_incomplete,
                                protocol,
                                effects,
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
                finish_foreground(
                    args,
                    code,
                    !output_drained,
                    &log_incomplete,
                    protocol,
                    effects,
                );
                return Ok(());
            }
        }
    }
}

fn finish_foreground(
    args: &AutoWorkerArgs,
    code: i32,
    output_incomplete: bool,
    log_incomplete: &[String],
    protocol: &mut impl Write,
    effects: &mut impl WorkerEffects,
) {
    let _ = write_worker_message(
        protocol,
        &WorkerMessage::ForegroundResult {
            code,
            output_incomplete,
        },
    );
    if let Some(tool_use_id) = args.tool_use_id.as_deref() {
        if effects.wait_for_receipt(args, tool_use_id) {
            super::super::output::discard_output(&args.task_id, &args.log_file);
            effects.finish_without_notification();
        } else {
            effects.complete_task(args, code, log_incomplete);
        }
    } else {
        effects.finish_without_notification();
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
    use std::fs;
    use std::os::unix::process::ExitStatusExt;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::Sender;
    use std::time::SystemTime;

    use indoc::formatdoc;
    use rstest::{fixture, rstest};

    use super::super::super::auto::POST_EXIT_OUTPUT_GRACE;
    use super::*;
    use crate::commands::agent::{bg::worker_record, bg_storage};

    #[derive(Debug, Default, PartialEq, Eq)]
    struct RecordingEffects {
        registered_tasks: Vec<(String, u32)>,
        completed_tasks: Vec<(String, i32, Vec<String>)>,
        receipt_waits: Vec<(String, String)>,
        finish_without_notifications: usize,
        receipt_received: bool,
        registration_fails: bool,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum CrashDuring {
        ReceiptWait,
        AfterMarkerClear,
    }

    struct LifecycleEffects {
        record: Option<worker_record::WorkerRecord>,
        marker_path: PathBuf,
        crash_during: Option<CrashDuring>,
        receipt_received: bool,
        events: Vec<&'static str>,
        notifications: Vec<String>,
    }

    impl LifecycleEffects {
        fn new(
            marker_root: &Path,
            args: &AutoWorkerArgs,
            crash_during: Option<CrashDuring>,
            receipt_received: bool,
        ) -> Self {
            let record = worker_record::WorkerRecord::create(
                &args.session,
                &worker_record::WorkerRecordData::Auto {
                    task_id: args.task_id.clone(),
                    command: args.command.clone(),
                    log_file: args.log_file.clone(),
                },
            )
            .expect("worker record should be created before command start");
            Self {
                record: Some(record),
                marker_path: marker_root.join("task-markers").join(&args.task_id),
                crash_during,
                receipt_received,
                events: Vec::new(),
                notifications: Vec::new(),
            }
        }

        fn clear_record(&mut self) {
            if let Some(record) = self.record.take() {
                record.clear().expect("worker record should be removed");
                self.events.push("worker-record-cleared");
            }
        }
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
        effects: &mut impl WorkerEffects,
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

    fn run_supervise_with_closed_events(
        args: &AutoWorkerArgs,
        events: impl IntoIterator<Item = Event>,
        completed_early: Option<(i32, Duration)>,
        log: Option<File>,
        output_drain_window: Duration,
        effects: &mut impl WorkerEffects,
    ) -> Result<Vec<u8>> {
        let (receiver, sender) = event_queue(events);
        drop(sender);
        let mut protocol = encoded_messages(&[WorkerMessage::Started]);
        run(
            args,
            42,
            WorkerEvents::new(receiver, Arc::new(Mutex::new(completed_early))),
            log,
            &mut protocol,
            output_drain_window,
            effects,
        )?;
        Ok(protocol)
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

    fn record_paths(session_id: &str) -> Vec<PathBuf> {
        let root = worker_record::root_dir().expect("worker record storage should be available");
        let directory = bg_storage::session_dir(&root, session_id);
        match fs::read_dir(directory) {
            Ok(entries) => entries
                .map(|entry| entry.expect("record entry should be readable").path())
                .collect(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => panic!("record directory should be readable: {error}"),
        }
    }

    fn expected_auto_recovery_notice(args: &AutoWorkerArgs) -> String {
        let command = format!("{:?}", args.command);
        let log_path =
            crate::shared::sanitize::strip_angle_brackets(&format!("{:?}", args.log_file));
        formatdoc! {"
            <background-task-complete>
            - Task ID: {task_id}
            - Command: {command}
            - Exit code: unavailable (worker terminated before reporting completion)
            - The command may still be running.
            - Combined log: {log_path}
            - Combined log tail unavailable (full output: {log_path})
            </background-task-complete>" ,
            task_id = args.task_id
        }
    }

    fn interrupted_args(mut args: AutoWorkerArgs) -> AutoWorkerArgs {
        args.session = format!("synthetic-session-{}", uuid::Uuid::new_v4());
        args.task_id = uuid::Uuid::new_v4().to_string();
        args.command = "echo synthetic-command --token sample-value".to_owned();
        args
    }

    impl WorkerEffects for LifecycleEffects {
        fn register_task(&mut self, _args: &AutoWorkerArgs, _command_pid: u32) -> Result<()> {
            fs::create_dir_all(
                self.marker_path
                    .parent()
                    .expect("marker path should have a parent"),
            )?;
            fs::write(&self.marker_path, b"pending")?;
            self.events.push("task-marker-registered");
            Ok(())
        }

        fn complete_task(&mut self, args: &AutoWorkerArgs, code: i32, log_incomplete: &[String]) {
            if let Err(error) = fs::remove_file(&self.marker_path)
                && error.kind() != io::ErrorKind::NotFound
            {
                panic!("task marker should be cleared: {error}");
            }
            self.events.push("task-marker-cleared");
            if self.crash_during == Some(CrashDuring::AfterMarkerClear) {
                panic!("fixture worker stopped after marker clear");
            }
            self.notifications
                .push(super::super::completion_message(args, code, log_incomplete));
            self.events.push("notification-saved");
            self.clear_record();
        }

        fn wait_for_receipt(&mut self, _args: &AutoWorkerArgs, _tool_use_id: &str) -> bool {
            self.events.push("receipt-wait-started");
            if self.crash_during == Some(CrashDuring::ReceiptWait) {
                panic!("fixture worker stopped during receipt wait");
            }
            if self.receipt_received {
                self.clear_record();
            }
            self.receipt_received
        }

        fn finish_without_notification(&mut self) {
            self.clear_record();
        }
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

    fn recover_worker_record(args: &AutoWorkerArgs) -> (bool, Vec<String>, usize) {
        let mut notifications = Vec::new();
        let root = worker_record::root_dir().expect("worker record storage should be available");
        let found = worker_record::recover_in(
            &root,
            &args.session,
            SystemTime::UNIX_EPOCH,
            false,
            |record| {
                notifications.push(record.completion_message());
                Ok(())
            },
        )
        .expect("orphaned worker should be recovered");
        (found, notifications, record_paths(&args.session).len())
    }

    fn marker_exists(effects: &LifecycleEffects) -> bool {
        effects.marker_path.exists()
    }

    fn expected_auto_notification(args: &AutoWorkerArgs, exit_code: &str) -> String {
        let command = format!("{:?}", args.command);
        let log_path =
            crate::shared::sanitize::strip_angle_brackets(&format!("{:?}", args.log_file));
        formatdoc! {"
            <background-task-complete>
            - Task ID: {task_id}
            - Command: {command}
            - Exit code: {exit_code}
            - Combined log: {log_path}
            - Combined log tail unavailable (full output: {log_path})
            </background-task-complete>",
            task_id = args.task_id
        }
    }

    #[rstest]
    fn recovers_a_worker_stopped_before_handoff(worker_args: AutoWorkerArgs) {
        let args = interrupted_args(worker_args);
        let root = tempfile::tempdir().expect("record storage should be available");
        let mut effects = LifecycleEffects::new(root.path(), &args, None, false);
        let record_count_before_run = record_paths(&args.session).len();
        let run_result = run_supervise_with_closed_events(
            &args,
            [Event::Control(Ok(1))],
            Some((0, Duration::from_secs(1))),
            None,
            Duration::ZERO,
            &mut effects,
        );
        let marker_exists_before_recovery = marker_exists(&effects);
        let effect_events = effects.events.clone();
        let record_count_before_worker_exit = record_paths(&args.session).len();
        drop(effects);
        let (found, notifications, record_count_after_recovery) = recover_worker_record(&args);

        assert_eq!(
            (
                run_result.is_err(),
                record_count_before_run,
                effect_events,
                marker_exists_before_recovery,
                record_count_before_worker_exit,
                found,
                notifications,
                record_count_after_recovery,
            ),
            (
                true,
                1,
                Vec::<&str>::new(),
                false,
                1,
                true,
                vec![expected_auto_recovery_notice(&args)],
                0,
            ),
        );
    }

    #[rstest]
    fn recovers_a_worker_stopped_after_handoff_while_the_command_runs(
        worker_args: AutoWorkerArgs,
        log_file: File,
    ) {
        let args = interrupted_args(worker_args);
        let root = tempfile::tempdir().expect("record storage should be available");
        let mut effects = LifecycleEffects::new(root.path(), &args, None, false);
        let record_count_before_run = record_paths(&args.session).len();
        let run_result = run_supervise_with_closed_events(
            &args,
            [Event::Control(Err(io::Error::from(
                io::ErrorKind::BrokenPipe,
            )))],
            None,
            Some(log_file),
            Duration::ZERO,
            &mut effects,
        );
        let marker_exists_before_recovery = marker_exists(&effects);
        let effect_events = effects.events.clone();
        let record_count_before_worker_exit = record_paths(&args.session).len();
        drop(effects);
        let (found, notifications, record_count_after_recovery) = recover_worker_record(&args);

        assert_eq!(
            (
                run_result.is_err(),
                record_count_before_run,
                effect_events,
                marker_exists_before_recovery,
                record_count_before_worker_exit,
                found,
                notifications,
                record_count_after_recovery,
            ),
            (
                true,
                1,
                vec!["task-marker-registered"],
                true,
                1,
                true,
                vec![expected_auto_recovery_notice(&args)],
                0,
            ),
        );
    }

    #[rstest]
    fn recovers_a_worker_stopped_while_waiting_for_receipt(mut worker_args: AutoWorkerArgs) {
        worker_args = interrupted_args(worker_args);
        worker_args.tool_use_id = Some("synthetic-tool-use".to_owned());
        let root = tempfile::tempdir().expect("record storage should be available");
        let mut effects = LifecycleEffects::new(
            root.path(),
            &worker_args,
            Some(CrashDuring::ReceiptWait),
            false,
        );
        let panic_result = catch_unwind(AssertUnwindSafe(|| {
            run_supervise(
                &worker_args,
                [
                    Event::Control(Ok(2)),
                    exit_event(0, Duration::from_secs(1)),
                    Event::Eof,
                    Event::Eof,
                ],
                None,
                None,
                POST_EXIT_OUTPUT_GRACE,
                &mut effects,
            )
        }));
        let marker_exists_before_recovery = marker_exists(&effects);
        let effect_events = effects.events.clone();
        let record_count_before_worker_exit = record_paths(&worker_args.session).len();
        drop(effects);
        let (found, notifications, record_count_after_recovery) =
            recover_worker_record(&worker_args);

        assert_eq!(
            (
                panic_result.is_err(),
                effect_events,
                marker_exists_before_recovery,
                record_count_before_worker_exit,
                found,
                notifications,
                record_count_after_recovery,
            ),
            (
                true,
                vec!["receipt-wait-started"],
                false,
                1,
                true,
                vec![expected_auto_recovery_notice(&worker_args)],
                0,
            ),
        );
    }

    #[rstest]
    fn recovers_a_worker_stopped_after_marker_clear_before_notification(
        worker_args: AutoWorkerArgs,
        log_file: File,
    ) {
        let args = interrupted_args(worker_args);
        let root = tempfile::tempdir().expect("record storage should be available");
        let mut effects = LifecycleEffects::new(
            root.path(),
            &args,
            Some(CrashDuring::AfterMarkerClear),
            false,
        );
        let panic_result = catch_unwind(AssertUnwindSafe(|| {
            run_supervise(
                &args,
                [
                    Event::Control(Err(io::Error::from(io::ErrorKind::BrokenPipe))),
                    exit_event(0, Duration::from_secs(9)),
                    Event::Eof,
                    Event::Eof,
                ],
                None,
                Some(log_file),
                POST_EXIT_OUTPUT_GRACE,
                &mut effects,
            )
        }));
        let marker_exists_before_recovery = marker_exists(&effects);
        let effect_events = effects.events.clone();
        let record_count_before_worker_exit = record_paths(&args.session).len();
        drop(effects);
        let (found, notifications, record_count_after_recovery) = recover_worker_record(&args);

        assert_eq!(
            (
                panic_result.is_err(),
                effect_events,
                marker_exists_before_recovery,
                record_count_before_worker_exit,
                found,
                notifications,
                record_count_after_recovery,
            ),
            (
                true,
                vec!["task-marker-registered", "task-marker-cleared"],
                false,
                1,
                true,
                vec![expected_auto_recovery_notice(&args)],
                0,
            ),
        );
    }

    #[rstest]
    #[case::receipt_received(true, vec!["receipt-wait-started", "worker-record-cleared"])]
    #[case::receipt_missing(false, vec!["receipt-wait-started", "task-marker-cleared", "notification-saved", "worker-record-cleared"])]
    fn completes_a_foreground_pipe_timeout_after_receipt_check(
        mut worker_args: AutoWorkerArgs,
        #[case] receipt_received: bool,
        #[case] expected_events: Vec<&'static str>,
    ) {
        worker_args = interrupted_args(worker_args);
        worker_args.tool_use_id = Some("synthetic-tool-use".to_owned());
        let root = tempfile::tempdir().expect("record storage should be available");
        let mut effects = LifecycleEffects::new(root.path(), &worker_args, None, receipt_received);
        let record_count_before_run = record_paths(&worker_args.session).len();
        let protocol = run_supervise(
            &worker_args,
            [
                Event::Control(Ok(1)),
                Event::Control(Ok(2)),
                exit_event(0, Duration::from_secs(1)),
            ],
            Some((0, Duration::from_secs(1))),
            None,
            POST_EXIT_OUTPUT_GRACE,
            &mut effects,
        );
        let notifications = effects.notifications.clone();
        let effect_events = effects.events.clone();
        let record_count_after_run = record_paths(&worker_args.session).len();
        let expected_notifications = if receipt_received {
            Vec::new()
        } else {
            vec![expected_auto_notification(&worker_args, "0")]
        };
        let expected_protocol = encoded_messages(&[
            WorkerMessage::Started,
            WorkerMessage::HandoffRejected(
                "command finished before the handoff deadline".to_owned(),
            ),
            WorkerMessage::ForegroundResult {
                code: 0,
                output_incomplete: true,
            },
        ]);

        assert_eq!(
            (
                record_count_before_run,
                protocol,
                effect_events,
                notifications,
                record_count_after_run,
            ),
            (
                1,
                expected_protocol,
                expected_events,
                expected_notifications,
                0,
            ),
        );
    }
}
