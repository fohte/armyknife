use std::fs::{self, File, OpenOptions};
use std::io::Write;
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

#[derive(Deserialize, Serialize)]
enum ReceiptState {
    Received,
    Deferred {
        transcript_path: PathBuf,
        transcript_size: u64,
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
        let (has_unreceived_cell, transcript_size) =
            transcript_state(path).unwrap_or((true, u64::MAX));
        let state = if has_unreceived_cell {
            ReceiptState::Deferred {
                transcript_path: path.to_path_buf(),
                transcript_size,
            }
        } else {
            ReceiptState::Received
        };
        write_state(&directory, &state)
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
    loop {
        let state = read_state(&directory);
        match state {
            Some(ReceiptState::Received) => {
                clear_in(&directory);
                return true;
            }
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
                if current_size.is_ok_and(|size| size != transcript_size)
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
                            transcript_size: updated_size,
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
    let transcript = fs::read_to_string(path)
        .with_context(|| format!("failed to read Codex transcript: {}", path.display()))?;
    let size = u64::try_from(transcript.len()).unwrap_or(u64::MAX);
    Ok((has_unreceived_cell(&transcript), size))
}

fn has_unreceived_cell(transcript: &str) -> bool {
    let raw_records = transcript
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .collect::<Vec<_>>();
    let mut current_turn_id = None;
    let records = raw_records
        .iter()
        .map(|record| {
            let payload = record.get("payload").unwrap_or(record);
            if let Some(turn_id) = record
                .get("turn_id")
                .or_else(|| payload.get("turn_id"))
                .and_then(serde_json::Value::as_str)
            {
                current_turn_id = Some(turn_id.to_owned());
            }
            (current_turn_id.clone(), payload)
        })
        .collect::<Vec<_>>();
    let latest_turn_id = records
        .iter()
        .rev()
        .find_map(|(turn_id, _)| turn_id.clone());
    let records = records
        .into_iter()
        .filter_map(|(turn_id, record)| {
            (latest_turn_id.is_none() || turn_id == latest_turn_id).then_some(record)
        })
        .collect::<Vec<_>>();
    let exec_calls = records
        .iter()
        .filter(|record| {
            record.get("type").and_then(serde_json::Value::as_str) == Some("custom_tool_call")
        })
        .filter(|record| record.get("name").and_then(serde_json::Value::as_str) == Some("exec"))
        .filter_map(|record| record.get("call_id").and_then(serde_json::Value::as_str))
        .collect::<Vec<_>>();
    let exec_outputs = records
        .iter()
        .filter(|record| {
            record.get("type").and_then(serde_json::Value::as_str)
                == Some("custom_tool_call_output")
        })
        .filter_map(|record| record.get("call_id").and_then(serde_json::Value::as_str))
        .collect::<Vec<_>>();
    if exec_calls
        .iter()
        .any(|call_id| !exec_outputs.contains(call_id))
    {
        return true;
    }
    let pending_cells = records
        .iter()
        .filter(|record| {
            record.get("type").and_then(serde_json::Value::as_str)
                == Some("custom_tool_call_output")
        })
        .filter_map(|record| {
            let call_id = record.get("call_id")?.as_str()?;
            exec_calls
                .contains(&call_id)
                .then(|| script_cell_id(record_output(record)?))
                .flatten()
        })
        .collect::<Vec<_>>();

    pending_cells.into_iter().any(|cell_id| {
        let wait_call = records.iter().rev().find(|record| {
            record.get("type").and_then(serde_json::Value::as_str) == Some("function_call")
                && record.get("name").and_then(serde_json::Value::as_str) == Some("wait")
                && record
                    .get("arguments")
                    .and_then(|arguments| arguments.get("cell_id"))
                    .and_then(serde_json::Value::as_str)
                    == Some(cell_id)
        });
        let Some(wait_call) = wait_call else {
            return true;
        };
        let Some(call_id) = wait_call.get("call_id").and_then(serde_json::Value::as_str) else {
            return true;
        };
        let Some(wait_output) = records.iter().find(|record| {
            record.get("type").and_then(serde_json::Value::as_str) == Some("function_call_output")
                && record.get("call_id").and_then(serde_json::Value::as_str) == Some(call_id)
        }) else {
            return true;
        };
        record_output(wait_output).and_then(script_cell_id) == Some(cell_id)
    })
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
        {"turn_id":"turn-a","type":"custom_tool_call","call_id":"exec-a","name":"exec"}
        {"turn_id":"turn-a","type":"custom_tool_call_output","call_id":"exec-a","output":"Script running with cell ID cell-a"}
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
        {"type":"custom_tool_call","call_id":"exec-call","name":"exec"}
        {"type":"custom_tool_call_output","call_id":"exec-call","output":"Script running with cell ID cell-a"}
        {"type":"function_call","call_id":"wait-call","name":"wait","arguments":{"cell_id":"cell-a"}}
        {"type":"function_call_output","call_id":"wait-call","output":"cell output"}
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
    fn deferred_receipt_becomes_received_when_cell_finishes(
        receipt_root: (tempfile::TempDir, PathBuf),
    ) {
        let (_directory, root) = receipt_root;
        let transcript_path = root.join("rollout.jsonl");
        fs::create_dir_all(&root).expect("receipt root can be created");
        fs::write(
            &transcript_path,
            indoc! {r#"
                {"type":"custom_tool_call","call_id":"exec-call","name":"exec"}
                {"type":"custom_tool_call_output","call_id":"exec-call","output":"Script running with cell ID cell-a"}
            "#},
        )
        .expect("transcript can be written");
        register_in(&root, "session-a", "tool-a").expect("receipt can be registered");
        acknowledge_in(&root, "session-a", "tool-a", Some(&transcript_path))
            .expect("receipt can be deferred");
        fs::write(&transcript_path, "{}").expect("completed transcript can be written");
        assert!(wait_in(
            &root,
            "session-a",
            "tool-a",
            Duration::from_millis(1)
        ));
    }
}
