use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};

use crate::commands::agent::bg_tasks;
use crate::shared::hex;

pub(crate) const WAIT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
enum ReceiptState {
    Deferred {
        transcript_path: PathBuf,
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
) -> Result<()> {
    let Ok(root) = receipt_directory() else {
        return Ok(());
    };
    acknowledge_in(&root, session_id, tool_use_id, transcript_path)
}

fn acknowledge_in(
    root: &Path,
    session_id: &str,
    tool_use_id: &str,
    transcript_path: Option<&Path>,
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
    let directory = key_directory(root, session_id, tool_use_id);
    let (sender, events) = mpsc::channel();
    let mut watcher = match notify::recommended_watcher(move |event| {
        let _ = sender.send(event);
    }) {
        Ok(mut watcher) => {
            if let Err(error) = watcher.watch(&directory, RecursiveMode::NonRecursive) {
                tracing::warn!(
                    event = "agent.bg_auto.receipt_watch_failed",
                    path = %directory.display(),
                    error = %error,
                );
            }
            Some(watcher)
        }
        Err(error) => {
            tracing::warn!(
                event = "agent.bg_auto.receipt_watcher_create_failed",
                error = %error,
            );
            None
        }
    };
    let deadline = Instant::now() + timeout;
    let mut watched_transcript_parent = None;
    let mut before_wait = Some(before_wait);
    loop {
        let state = read_state(&directory);
        match state {
            Some(ReceiptState::Deferred {
                transcript_path,
                transcript_size,
            }) => {
                if let Some(parent) = transcript_path.parent()
                    && watched_transcript_parent.as_deref() != Some(parent)
                {
                    if let Some(watcher) = watcher.as_mut()
                        && let Err(error) = watcher.watch(parent, RecursiveMode::NonRecursive)
                    {
                        tracing::warn!(
                            event = "agent.bg_auto.transcript_watch_failed",
                            path = %parent.display(),
                            error = %error,
                        );
                    }
                    watched_transcript_parent = Some(parent.to_path_buf());
                }
                let current_size = fs::metadata(&transcript_path).map(|metadata| metadata.len());
                let transcript_changed = transcript_size.is_none()
                    || current_size.is_ok_and(|size| Some(size) != transcript_size);
                if transcript_changed
                    && let Ok((has_unreceived_cell, updated_size)) =
                        transcript_state(&transcript_path)
                {
                    if !has_unreceived_cell {
                        clear_in(&directory);
                        return true;
                    }
                    let _ = write_state(
                        &directory,
                        &ReceiptState::Deferred {
                            transcript_path,
                            transcript_size: Some(updated_size),
                        },
                    );
                }
            }
            None => {}
        }
        if Instant::now() >= deadline {
            clear_in(&directory);
            return false;
        }
        if let Some(before_wait) = before_wait.take() {
            before_wait();
        }
        match events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                clear_in(&directory);
                return false;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                clear_in(&directory);
                return false;
            }
        }
    }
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

fn transcript_state(path: &Path) -> Result<(bool, u64)> {
    let mut file = File::open(path)
        .with_context(|| format!("failed to open Codex transcript: {}", path.display()))?;
    let size = file.metadata()?.len();
    let start = latest_turn_start(&mut file, size)?.unwrap_or(0);
    file.seek(SeekFrom::Start(start))?;
    let mut transcript = String::new();
    file.take(size.saturating_sub(start))
        .read_to_string(&mut transcript)
        .with_context(|| format!("failed to read Codex transcript: {}", path.display()))?;
    let observed_size = start.saturating_add(u64::try_from(transcript.len()).unwrap_or(u64::MAX));
    Ok((has_unreceived_cell(&transcript), observed_size))
}

fn latest_turn_start(file: &mut File, file_size: u64) -> Result<Option<u64>> {
    const CHUNK_SIZE: u64 = 64 * 1024;

    let mut cursor = file_size;
    let mut reversed_line = Vec::new();
    while cursor > 0 {
        let chunk_start = cursor.saturating_sub(CHUNK_SIZE);
        let chunk_length =
            usize::try_from(cursor - chunk_start).context("transcript chunk is too large")?;
        file.seek(SeekFrom::Start(chunk_start))?;
        let mut chunk = vec![0; chunk_length];
        file.read_exact(&mut chunk)?;
        for (index, byte) in chunk.iter().enumerate().rev() {
            if *byte == b'\n' {
                let line_start = chunk_start + u64::try_from(index).unwrap_or(u64::MAX) + 1;
                if is_turn_started_from_reversed_line(&mut reversed_line) {
                    return Ok(Some(line_start));
                }
                reversed_line.clear();
            } else {
                reversed_line.push(*byte);
            }
        }
        cursor = chunk_start;
    }
    if is_turn_started_from_reversed_line(&mut reversed_line) {
        return Ok(Some(0));
    }
    Ok(None)
}

#[derive(Deserialize)]
struct TurnStartMarker {
    #[serde(rename = "type")]
    record_type: Option<String>,
    payload: Option<TurnStartPayload>,
}

#[derive(Deserialize)]
struct TurnStartPayload {
    #[serde(rename = "type")]
    record_type: Option<String>,
}

fn is_turn_started_from_reversed_line(line: &mut Vec<u8>) -> bool {
    line.reverse();
    serde_json::from_slice::<TurnStartMarker>(line)
        .ok()
        .is_some_and(|marker| {
            marker.record_type.as_deref() == Some("turn_started")
                || marker
                    .payload
                    .and_then(|payload| payload.record_type)
                    .as_deref()
                    == Some("turn_started")
        })
}

fn has_unreceived_cell(transcript: &str) -> bool {
    let raw_records = transcript
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .collect::<Vec<_>>();
    let latest_turn_id = raw_records.iter().rev().find_map(turn_started_id);
    let records = raw_records
        .into_iter()
        .filter_map(|record| {
            let record_turn_id = record_turn_id(&record);
            (latest_turn_id.as_deref().is_none_or(|latest_turn_id| {
                record_turn_id.is_none() || record_turn_id.as_deref() == Some(latest_turn_id)
            }))
            .then_some(record)
        })
        .collect::<Vec<_>>();
    let exec_calls = records
        .iter()
        .filter(|record| {
            payload(record)
                .get("type")
                .and_then(serde_json::Value::as_str)
                == Some("custom_tool_call")
        })
        .filter(|record| {
            payload(record)
                .get("name")
                .and_then(serde_json::Value::as_str)
                == Some("exec")
        })
        .filter_map(|record| {
            payload(record)
                .get("call_id")
                .and_then(serde_json::Value::as_str)
        })
        .collect::<HashSet<_>>();
    let exec_outputs = records
        .iter()
        .filter(|record| {
            payload(record)
                .get("type")
                .and_then(serde_json::Value::as_str)
                == Some("custom_tool_call_output")
        })
        .filter_map(|record| {
            payload(record)
                .get("call_id")
                .and_then(serde_json::Value::as_str)
        })
        .collect::<HashSet<_>>();
    if exec_calls
        .iter()
        .any(|call_id| !exec_outputs.contains(call_id))
    {
        return true;
    }
    let pending_cells = records
        .iter()
        .filter(|record| {
            payload(record)
                .get("type")
                .and_then(serde_json::Value::as_str)
                == Some("custom_tool_call_output")
        })
        .filter_map(|record| {
            let record = payload(record);
            let call_id = record.get("call_id")?.as_str()?;
            exec_calls
                .contains(&call_id)
                .then(|| script_cell_id(record_output(record)?).map(str::to_owned))
                .flatten()
        })
        .collect::<HashSet<_>>();

    pending_cells.into_iter().any(|cell_id| {
        let wait_call = records.iter().rev().find(|record| {
            payload(record)
                .get("type")
                .and_then(serde_json::Value::as_str)
                == Some("function_call")
                && payload(record)
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    == Some("wait")
                && function_call_cell_id(record).as_deref() == Some(&cell_id)
        });
        let Some(wait_call) = wait_call else {
            return true;
        };
        let Some(call_id) = payload(wait_call)
            .get("call_id")
            .and_then(serde_json::Value::as_str)
        else {
            return true;
        };
        let Some(wait_output) = records.iter().find(|record| {
            payload(record)
                .get("type")
                .and_then(serde_json::Value::as_str)
                == Some("function_call_output")
                && payload(record)
                    .get("call_id")
                    .and_then(serde_json::Value::as_str)
                    == Some(call_id)
        }) else {
            return true;
        };
        record_output(payload(wait_output)).and_then(script_cell_id) == Some(cell_id.as_str())
    })
}

fn payload(record: &serde_json::Value) -> &serde_json::Value {
    record.get("payload").unwrap_or(record)
}

fn record_turn_id(record: &serde_json::Value) -> Option<String> {
    record
        .get("turn_id")
        .or_else(|| payload(record).get("turn_id"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

fn function_call_cell_id(record: &serde_json::Value) -> Option<String> {
    let arguments = payload(record).get("arguments")?;
    let arguments = match arguments {
        serde_json::Value::Object(_) => arguments.clone(),
        serde_json::Value::String(arguments) => serde_json::from_str(arguments).ok()?,
        _ => return None,
    };
    arguments
        .get("cell_id")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

fn turn_started_id(record: &serde_json::Value) -> Option<String> {
    (payload(record)
        .get("type")
        .and_then(serde_json::Value::as_str)
        == Some("turn_started"))
    .then(|| record_turn_id(record))
    .flatten()
}

fn record_output(record: &serde_json::Value) -> Option<&str> {
    ["output", "result", "content"]
        .into_iter()
        .find_map(|key| record.get(key).and_then(serde_json::Value::as_str))
}

fn script_cell_id(output: &str) -> Option<&str> {
    let marker = "Script running with cell ID ";
    let start = output.find(marker)? + marker.len();
    let end = output[start..]
        .find(|character: char| {
            !character.is_ascii_alphanumeric() && character != '-' && character != '_'
        })
        .map_or(output.len(), |offset| start + offset);
    (end > start).then_some(&output[start..end])
}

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
        (directory, root)
    }

    #[rstest]
    #[case::no_code_cell("", false)]
    #[case::pending_cell_from_previous_turn_does_not_poison_current_turn(indoc! {r#"
        {"type":"event_msg","payload":{"type":"turn_started","turn_id":"turn-a"}}
        {"turn_id":"turn-a","type":"custom_tool_call","call_id":"exec-a","name":"exec"}
        {"turn_id":"turn-a","type":"custom_tool_call_output","call_id":"exec-a","output":"Script running with cell ID cell-a"}
        {"type":"event_msg","payload":{"type":"turn_started","turn_id":"turn-b"}}
        {"turn_id":"turn-b","type":"message","content":"new turn"}
    "#}, false)]
    #[case::exec_cell_still_running(indoc! {r#"
        {"type":"custom_tool_call","call_id":"exec-call","name":"exec"}
    "#}, true)]
    #[case::unreceived_code_cell(indoc! {r#"
        {"type":"custom_tool_call","call_id":"exec-call","name":"exec"}
        {"type":"custom_tool_call_output","call_id":"exec-call","output":"Script running with cell ID cell-a"}
    "#}, true)]
    #[case::cell_wait_in_progress(indoc! {r#"
        {"type":"custom_tool_call","call_id":"exec-call","name":"exec"}
        {"type":"custom_tool_call_output","call_id":"exec-call","output":"Script running with cell ID cell-a"}
        {"type":"function_call","call_id":"wait-call","name":"wait","arguments":{"cell_id":"cell-a"}}
    "#}, true)]
    #[case::completed_wait_delivers_the_cell(indoc! {r#"
        {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-call","name":"exec"}}
        {"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-call","output":"Script running with cell ID cell-a"}}
        {"type":"response_item","payload":{"type":"function_call","call_id":"wait-call","name":"wait","arguments":"{\"cell_id\":\"cell-a\"}"}}
        {"type":"response_item","payload":{"type":"function_call_output","call_id":"wait-call","output":"cell output"}}
    "#}, false)]
    #[case::wait_for_another_cell_does_not_resolve(indoc! {r#"
        {"type":"custom_tool_call","call_id":"exec-call","name":"exec"}
        {"type":"custom_tool_call_output","call_id":"exec-call","output":"Script running with cell ID cell-a"}
        {"type":"function_call","call_id":"wait-call","name":"wait","arguments":{"cell_id":"cell-b"}}
    "#}, true)]
    fn detects_code_cells_without_a_matching_wait(
        #[case] transcript: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(has_unreceived_cell(transcript), expected);
    }

    #[rstest]
    #[case::previous_turn_cell_is_ignored(indoc! {r#"
        {"type":"event_msg","payload":{"type":"turn_started","turn_id":"turn-a"}}
        {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-old","name":"exec"}}
        {"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-old","output":"Script running with cell ID cell-old"}}
        {"type":"event_msg","payload":{"type":"turn_started","turn_id":"turn-b"}}
        {"type":"message","content":"current turn"}
    "#}, false)]
    #[case::latest_turn_cell_is_detected(indoc! {r#"
        {"type":"event_msg","payload":{"type":"turn_started","turn_id":"turn-a"}}
        {"type":"message","content":"previous turn"}
        {"type":"event_msg","payload":{"type":"turn_started","turn_id":"turn-b"}}
        {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-current","name":"exec"}}
        {"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-current","output":"Script running with cell ID cell-current"}}
    "#}, true)]
    #[case::late_prior_turn_terminal_does_not_hide_current_cell(indoc! {r#"
        {"type":"event_msg","payload":{"type":"turn_started","turn_id":"turn-a"}}
        {"type":"event_msg","payload":{"type":"turn_started","turn_id":"turn-b"}}
        {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-current","name":"exec"}}
        {"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-current","output":"Script running with cell ID cell-current"}}
        {"type":"event_msg","payload":{"type":"turn_complete","turn_id":"turn-a"}}
    "#}, true)]
    #[case::late_prior_turn_terminal_does_not_add_previous_cell(indoc! {r#"
        {"type":"event_msg","payload":{"type":"turn_started","turn_id":"turn-a"}}
        {"type":"event_msg","payload":{"type":"turn_started","turn_id":"turn-b"}}
        {"type":"response_item","payload":{"type":"message","content":"current turn"}}
        {"type":"event_msg","payload":{"type":"turn_complete","turn_id":"turn-a"}}
    "#}, false)]
    fn transcript_state_only_checks_latest_turn(
        receipt_root: (tempfile::TempDir, PathBuf),
        #[case] transcript: &str,
        #[case] expected: bool,
    ) {
        let (_directory, root) = receipt_root;
        fs::create_dir_all(&root).expect("receipt root can be created");
        let path = root.join("rollout.jsonl");
        fs::write(&path, transcript).expect("transcript can be written");

        assert_eq!(
            transcript_state(&path).expect("transcript can be parsed").0,
            expected
        );
    }

    #[test]
    fn transcript_state_finds_turn_start_across_large_lines_without_final_newline() {
        let directory = tempfile::tempdir().expect("receipt root is available");
        let path = directory.path().join("rollout.jsonl");
        let transcript = indoc! {r#"
            {"type":"event_msg","payload":{"type":"turn_started","turn_id":"turn-a"}}
            {"type":"event_msg","payload":{"type":"turn_started","turn_id":"turn-b"}}
            {"type":"response_item","payload":{"type":"message","content":"__FILLER__"}}
            {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-current","name":"exec"}}
            {"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-current","output":"Script running with cell ID cell-current"}}
        "#}
        .replace("__FILLER__", &"x".repeat(70 * 1024));
        let transcript = transcript.trim_end_matches('\n');
        fs::write(&path, transcript).expect("transcript can be written");

        assert_eq!(
            transcript_state(&path).expect("transcript can be parsed"),
            (
                true,
                u64::try_from(transcript.len()).expect("transcript size fits")
            ),
        );
    }

    #[rstest]
    fn acknowledgement_defers_transcript_read_to_worker(
        receipt_root: (tempfile::TempDir, PathBuf),
    ) {
        let (_directory, root) = receipt_root;
        let transcript_path = root.join("rollout.jsonl");
        register_in(&root, "session-a", "tool-a").expect("receipt can be registered");
        acknowledge_in(&root, "session-a", "tool-a", Some(&transcript_path))
            .expect("receipt can be queued before the transcript exists");

        assert_eq!(
            read_state(&key_directory(&root, "session-a", "tool-a")),
            Some(ReceiptState::Deferred {
                transcript_path,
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
        fs::create_dir_all(&root).expect("receipt root can be created");
        fs::write(
            &transcript_path,
            indoc! {r#"
                {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-call","name":"exec"}}
                {"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-call","output":"Script running with cell ID cell-a"}}
            "#},
        )
        .expect("transcript can be written");
        register_in(&root, "session-a", "tool-a").expect("receipt can be registered");
        acknowledge_in(&root, "session-a", "tool-a", Some(&transcript_path))
            .expect("receipt can be deferred");
        let (ready_sender, ready_receiver) = mpsc::channel();
        let waiter = std::thread::spawn({
            let root = root.clone();
            move || {
                wait_in_with_callback(&root, "session-a", "tool-a", Duration::from_secs(5), || {
                    ready_sender.send(()).expect("receipt watcher is ready")
                })
            }
        });
        ready_receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("receipt watcher should start before transcript changes");
        fs::write(
            &transcript_path,
            indoc! {r#"
                {"type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-call","name":"exec"}}
                {"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-call","output":"Script running with cell ID cell-a"}}
                {"type":"response_item","payload":{"type":"function_call","call_id":"wait-call","name":"wait","arguments":"{\"cell_id\":\"cell-a\"}"}}
                {"type":"response_item","payload":{"type":"function_call_output","call_id":"wait-call","output":"cell output"}}
            "#},
        )
        .expect("completed transcript can be written");
        assert_eq!(waiter.join().expect("receipt waiter should finish"), true);
    }
}
