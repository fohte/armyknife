use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::commands::agent::bg_tasks;
use crate::shared::hex;

mod watcher;

use watcher::{
    ReceiptWatchSet, TranscriptSnapshot, event_forces_transcript_read,
    reconcile_receipt_watches_after_event, reset_receipt_directory_watches,
    should_process_receipt_event, should_read_transcript, write_state_if_changed,
};

pub(crate) const WAIT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
enum ReceiptState {
    Deferred {
        transcript_path: PathBuf,
        #[serde(default)]
        turn_id: String,
        transcript_size: Option<u64>,
    },
}

pub(crate) fn register(session_id: &str, tool_use_id: &str) -> Result<()> {
    register_in(&receipt_directory()?, session_id, tool_use_id)
}

fn register_in(root: &Path, session_id: &str, tool_use_id: &str) -> Result<()> {
    let directory = key_directory(root, session_id, tool_use_id);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&directory)
        .with_context(|| {
            format!(
                "failed to create tool receipt directory: {}",
                directory.display()
            )
        })?;
    with_lock(&directory, || {
        let pending = directory.join("pending");
        let state = directory.join("state.json");
        let _ = fs::remove_file(state);
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(pending)
            .context("failed to register tool receipt")?;
        Ok(())
    })
}

pub(crate) fn acknowledge(
    session_id: &str,
    tool_use_id: &str,
    transcript_path: Option<&Path>,
    turn_id: &str,
) -> Result<()> {
    let Ok(root) = receipt_directory() else {
        return Ok(());
    };
    acknowledge_in(&root, session_id, tool_use_id, transcript_path, turn_id)
}

fn acknowledge_in(
    root: &Path,
    session_id: &str,
    tool_use_id: &str,
    transcript_path: Option<&Path>,
    turn_id: &str,
) -> Result<()> {
    let directory = key_directory(root, session_id, tool_use_id);
    if !directory.join("pending").exists() {
        return Ok(());
    }
    with_lock(&directory, || {
        if !directory.join("pending").exists() {
            return Ok(());
        }
        let Some(path) = transcript_path else {
            return Ok(());
        };
        write_state(
            &directory,
            &ReceiptState::Deferred {
                transcript_path: path.to_path_buf(),
                turn_id: turn_id.to_owned(),
                transcript_size: None,
            },
        )
    })
}

pub(crate) fn wait(session_id: &str, tool_use_id: &str, timeout: Duration) -> bool {
    let Ok(root) = receipt_directory() else {
        return false;
    };
    wait_in(&root, session_id, tool_use_id, timeout)
}

pub(crate) fn clear(session_id: &str, tool_use_id: &str) {
    if let Ok(root) = receipt_directory() {
        clear_in(&key_directory(&root, session_id, tool_use_id));
    }
}

fn wait_in(root: &Path, session_id: &str, tool_use_id: &str, timeout: Duration) -> bool {
    wait_in_with_callback(root, session_id, tool_use_id, timeout, || {})
}

fn wait_in_with_callback(
    root: &Path,
    session_id: &str,
    tool_use_id: &str,
    timeout: Duration,
    before_wait: impl FnOnce(),
) -> bool {
    wait_in_with_options(root, session_id, tool_use_id, timeout, true, before_wait)
}

fn wait_in_with_options(
    root: &Path,
    session_id: &str,
    tool_use_id: &str,
    timeout: Duration,
    watch_for_changes: bool,
    before_wait: impl FnOnce(),
) -> bool {
    let directory = key_directory(root, session_id, tool_use_id);
    let (sender, events) = mpsc::channel();
    let _keep_sender = sender.clone();
    let mut watcher = match watch_for_changes.then(|| {
        notify::recommended_watcher(move |event| {
            if should_process_receipt_event(&event) {
                let _ = sender.send(event);
            }
        })
    }) {
        Some(Ok(watcher)) => Some(watcher),
        Some(Err(error)) => {
            tracing::warn!(
                event = "agent.bg_auto.receipt_watcher_create_failed",
                error = %error,
            );
            None
        }
        None => None,
    };
    let deadline = Instant::now() + timeout;
    let mut watch_set = ReceiptWatchSet::default();
    let mut transcript_path = None;
    let mut transcript_snapshot = None;
    let mut refresh_watches = true;
    let mut force_read_transcript = true;
    let mut before_wait = Some(before_wait);
    loop {
        if refresh_watches && let Some(watcher) = watcher.as_mut() {
            if let Err(error) = reset_receipt_directory_watches(
                &directory,
                transcript_path.as_deref(),
                &mut watch_set,
                watcher,
                None,
                false,
            ) {
                tracing::warn!(
                    event = "agent.bg_auto.receipt_watch_failed",
                    path = %directory.display(),
                    error = %error,
                );
            }
        }
        refresh_watches = false;
        let state = read_state(&directory);
        match state {
            Some(ReceiptState::Deferred {
                transcript_path: current_transcript_path,
                turn_id,
                ..
            }) => {
                if transcript_path.as_ref() != Some(&current_transcript_path) {
                    transcript_path = Some(current_transcript_path.clone());
                    transcript_snapshot = None;
                    if let Some(watcher) = watcher.as_mut()
                        && let Err(error) = reset_receipt_directory_watches(
                            &directory,
                            transcript_path.as_deref(),
                            &mut watch_set,
                            watcher,
                            None,
                            false,
                        )
                    {
                        tracing::warn!(
                            event = "agent.bg_auto.transcript_watch_failed",
                            path = %current_transcript_path.display(),
                            error = %error,
                        );
                    }
                }
                let snapshot = TranscriptSnapshot::read(&current_transcript_path);
                let should_read = should_read_transcript(
                    &transcript_snapshot,
                    &current_transcript_path,
                    snapshot,
                    force_read_transcript,
                );
                force_read_transcript = false;
                if snapshot.is_none() {
                    transcript_snapshot = None;
                }
                if should_read {
                    match transcript_state(&current_transcript_path, &turn_id) {
                        Ok((has_unreceived_cell, updated_size)) => {
                            transcript_snapshot =
                                TranscriptSnapshot::read(&current_transcript_path)
                                    .map(|snapshot| (current_transcript_path.clone(), snapshot));
                            if !has_unreceived_cell {
                                clear_in(&directory);
                                return true;
                            }
                            let updated_state = ReceiptState::Deferred {
                                transcript_path: current_transcript_path,
                                turn_id,
                                transcript_size: Some(updated_size),
                            };
                            if let Err(error) = write_state_if_changed(&directory, &updated_state) {
                                tracing::warn!(
                                    event = "agent.bg_auto.receipt_state_write_failed",
                                    path = %directory.display(),
                                    error = %error,
                                );
                            }
                        }
                        Err(_) => {
                            transcript_snapshot =
                                TranscriptSnapshot::read(&current_transcript_path)
                                    .map(|snapshot| (current_transcript_path, snapshot));
                        }
                    }
                }
            }
            None => {
                transcript_path = None;
                transcript_snapshot = None;
            }
        }
        if Instant::now() >= deadline {
            return finish_wait(&directory);
        }
        if let Some(before_wait) = before_wait.take() {
            before_wait();
        }
        match events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Ok(event)) => {
                force_read_transcript =
                    event_forces_transcript_read(&event, &directory, transcript_path.as_deref());
                if let Some(watcher) = watcher.as_mut() {
                    match reconcile_receipt_watches_after_event(
                        &event,
                        &directory,
                        transcript_path.as_deref(),
                        &mut watch_set,
                        watcher,
                    ) {
                        Ok(()) => refresh_watches = false,
                        Err(error) => {
                            tracing::warn!(
                                event = "agent.bg_auto.receipt_watch_failed",
                                path = %directory.display(),
                                error = %error,
                            );
                            refresh_watches = true;
                        }
                    }
                }
            }
            Ok(Err(error)) => {
                tracing::warn!(
                    event = "agent.bg_auto.receipt_watch_failed",
                    path = %directory.display(),
                    error = %error,
                );
                force_read_transcript = true;
                if let Some(watcher) = watcher.as_mut() {
                    refresh_watches = match reset_receipt_directory_watches(
                        &directory,
                        transcript_path.as_deref(),
                        &mut watch_set,
                        watcher,
                        None,
                        true,
                    ) {
                        Ok(()) => false,
                        Err(error) => {
                            tracing::warn!(
                                event = "agent.bg_auto.receipt_watch_failed",
                                path = %directory.display(),
                                error = %error,
                            );
                            true
                        }
                    };
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return finish_wait(&directory);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return finish_wait(&directory);
            }
        }
    }
}

fn finish_wait(directory: &Path) -> bool {
    let received = read_state(directory).is_some_and(|state| match state {
        ReceiptState::Deferred {
            transcript_path,
            turn_id,
            ..
        } => transcript_state(&transcript_path, &turn_id)
            .is_ok_and(|(has_unreceived_cell, _)| !has_unreceived_cell),
    });
    clear_in(directory);
    received
}

fn clear_in(directory: &Path) {
    if with_lock(directory, || {
        let _ = fs::remove_file(directory.join("pending"));
        let _ = fs::remove_file(directory.join("state.json"));
        Ok(())
    })
    .is_ok()
    {
        let _ = fs::remove_file(directory.join(".lock"));
        let _ = fs::remove_dir(directory);
        if let Some(session_directory) = directory.parent() {
            let _ = fs::remove_dir(session_directory);
        }
    }
}

fn read_state(directory: &Path) -> Option<ReceiptState> {
    let content = fs::read(directory.join("state.json")).ok()?;
    serde_json::from_slice(&content).ok()
}

fn write_state(directory: &Path, state: &ReceiptState) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(directory.join("state.json"))
        .context("failed to save tool receipt")?;
    serde_json::to_writer(&mut file, state)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(())
}

fn with_lock<T>(directory: &Path, operation: impl FnOnce() -> Result<T>) -> Result<T> {
    let lock_path = directory.join(".lock");
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&lock_path)
        .with_context(|| format!("failed to open tool receipt lock: {}", lock_path.display()))?;
    lock.lock()
        .with_context(|| format!("failed to lock tool receipt: {}", lock_path.display()))?;
    operation()
}

fn receipt_directory() -> Result<PathBuf> {
    let tasks_dir = bg_tasks::tasks_dir()?;
    let agent_bg_dir = tasks_dir
        .parent()
        .context("background tasks directory has no parent")?;
    Ok(agent_bg_dir.join("receipts"))
}

fn key_directory(root: &Path, session_id: &str, tool_use_id: &str) -> PathBuf {
    root.join(hex::encode(session_id.as_bytes()))
        .join(hex::encode(tool_use_id.as_bytes()))
}

mod transcript;
use transcript::transcript_state;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use indoc::indoc;
    use rstest::{fixture, rstest};

    use super::*;

    #[fixture]
    fn receipt_root() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().expect("receipt root is available");
        let root = directory.path().join("receipts");
        fs::create_dir_all(&root).expect("receipt root can be created");
        (directory, root)
    }

    #[rstest]
    fn acknowledgement_defers_transcript_read_to_worker(
        receipt_root: (tempfile::TempDir, PathBuf),
    ) {
        let (_directory, root) = receipt_root;
        let transcript_path = root.join("rollout.jsonl");
        register_in(&root, "session-fixture-a", "tool-fixture-a")
            .expect("receipt can be registered");
        acknowledge_in(
            &root,
            "session-fixture-a",
            "tool-fixture-a",
            Some(&transcript_path),
            "turn-fixture-a",
        )
        .expect("receipt can be queued before the transcript exists");

        assert_eq!(
            read_state(&key_directory(&root, "session-fixture-a", "tool-fixture-a")),
            Some(ReceiptState::Deferred {
                transcript_path,
                turn_id: "turn-fixture-a".to_owned(),
                transcript_size: None,
            }),
        );
    }

    #[rstest]
    fn legacy_receipt_state_without_turn_id_remains_readable(
        receipt_root: (tempfile::TempDir, PathBuf),
    ) {
        let (_directory, root) = receipt_root;
        let transcript_path = root.join("rollout.jsonl");
        let directory = key_directory(&root, "session-fixture-a", "tool-fixture-a");
        fs::create_dir_all(&directory).expect("receipt directory can be created");
        let legacy_state = serde_json::json!({
            "Deferred": {
                "transcript_path": transcript_path.clone(),
                "transcript_size": null,
            },
        });
        fs::write(
            directory.join("state.json"),
            serde_json::to_vec(&legacy_state).expect("legacy receipt state can be encoded"),
        )
        .expect("legacy receipt state can be written");

        assert_eq!(
            read_state(&directory),
            Some(ReceiptState::Deferred {
                transcript_path,
                turn_id: String::new(),
                transcript_size: None,
            }),
        );
    }

    #[rstest]
    fn deferred_receipt_becomes_received_when_cell_finishes(
        receipt_root: (tempfile::TempDir, PathBuf),
    ) {
        let (_directory, root) = receipt_root;
        let transcript_path = root.join("rollout.jsonl");
        fs::write(
            &transcript_path,
            indoc! {r#"
                {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
                {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
                {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"Script running with cell ID g12:345"}}
            "#},
        )
        .expect("pending transcript can be written");
        register_in(&root, "session-fixture-a", "tool-fixture-a")
            .expect("receipt can be registered");
        acknowledge_in(
            &root,
            "session-fixture-a",
            "tool-fixture-a",
            Some(&transcript_path),
            "turn-fixture-a",
        )
        .expect("receipt can be deferred");
        let (ready_sender, ready_receiver) = mpsc::channel();
        let waiter = std::thread::spawn({
            let root = root.clone();
            move || {
                wait_in_with_callback(
                    &root,
                    "session-fixture-a",
                    "tool-fixture-a",
                    Duration::from_secs(5),
                    || ready_sender.send(()).expect("receipt watcher is ready"),
                )
            }
        });
        ready_receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("receipt watcher should start before transcript changes");
        fs::remove_file(&transcript_path).expect("transcript should be removed before recreation");
        fs::write(
            &transcript_path,
            indoc! {r#"
                {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
                {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
                {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":[{"type":"input_text","text":"Script running with cell ID g12:345"}]}}
                {"timestamp":"2099-01-01T00:00:03.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-b"}}
                {"timestamp":"2099-01-01T00:00:04.000Z","type":"response_item","payload":{"type":"function_call","call_id":"wait-fixture-a","name":"wait","arguments":"{\"cell_id\":\"g12:345\"}"}}
                {"timestamp":"2099-01-01T00:00:05.000Z","type":"response_item","payload":{"type":"function_call_output","call_id":"wait-fixture-a","output":"completed cell output"}}
            "#},
        )
        .expect("completed transcript can be written");

        assert!(waiter.join().expect("receipt waiter should finish"));
    }

    #[rstest]
    fn timeout_rechecks_transcript_when_watcher_misses_change(
        receipt_root: (tempfile::TempDir, PathBuf),
    ) {
        let (_directory, root) = receipt_root;
        let transcript_path = root.join("rollout.jsonl");
        fs::write(
            &transcript_path,
            indoc! {r#"
                {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
                {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
            "#},
        )
        .expect("initial transcript can be written");
        register_in(&root, "session-fixture-a", "tool-fixture-a")
            .expect("receipt can be registered");
        acknowledge_in(
            &root,
            "session-fixture-a",
            "tool-fixture-a",
            Some(&transcript_path),
            "turn-fixture-a",
        )
        .expect("receipt can be deferred");

        assert!(wait_in_with_options(
            &root,
            "session-fixture-a",
            "tool-fixture-a",
            Duration::from_millis(200),
            false,
            || {
                fs::write(
                        &transcript_path,
                        indoc! {r#"
                            {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
                            {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
                            {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"completed command output"}}
                        "#},
                    )
                    .expect("completed transcript can be written without watcher events");
            },
        ),);
    }
}
