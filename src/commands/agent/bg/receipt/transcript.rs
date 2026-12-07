use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

pub(super) fn transcript_state(path: &Path, turn_id: &str) -> Result<(bool, u64)> {
    let mut file = File::open(path)
        .with_context(|| format!("failed to open Codex transcript: {}", path.display()))?;
    let size = file.metadata()?.len();
    let Some(start) = turn_start(&mut file, size, turn_id)? else {
        return Ok((true, size));
    };
    file.seek(SeekFrom::Start(start))?;
    let mut transcript = String::new();
    file.take(size.saturating_sub(start))
        .read_to_string(&mut transcript)
        .with_context(|| format!("failed to read Codex transcript: {}", path.display()))?;
    Ok((has_unreceived_cell(&transcript, turn_id), size))
}

fn turn_start(file: &mut File, file_size: u64, turn_id: &str) -> Result<Option<u64>> {
    const CHUNK_SIZE: u64 = 64 * 1024;

    let mut cursor = file_size;
    let mut reversed_line = Vec::new();
    let mut context_start = None;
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
                match turn_start_kind(&mut reversed_line, turn_id) {
                    Some(TurnStartKind::Task) => return Ok(Some(line_start)),
                    Some(TurnStartKind::Context) => {
                        context_start.get_or_insert(line_start);
                    }
                    None => {}
                }
                reversed_line.clear();
            } else {
                reversed_line.push(*byte);
            }
        }
        cursor = chunk_start;
    }
    match turn_start_kind(&mut reversed_line, turn_id) {
        Some(TurnStartKind::Task) => return Ok(Some(0)),
        Some(TurnStartKind::Context) => {
            context_start.get_or_insert(0);
        }
        None => {}
    }
    Ok(context_start)
}

#[derive(Clone, Copy)]
enum TurnStartKind {
    Task,
    Context,
}

#[derive(Deserialize)]
struct TurnStartMarker {
    #[serde(rename = "type")]
    record_type: Option<String>,
    payload: Option<TurnStartPayload>,
    turn_id: Option<String>,
}

#[derive(Deserialize)]
struct TurnStartPayload {
    #[serde(rename = "type")]
    record_type: Option<String>,
    turn_id: Option<String>,
}

fn turn_start_kind(line: &mut [u8], turn_id: &str) -> Option<TurnStartKind> {
    line.reverse();
    let marker = serde_json::from_slice::<TurnStartMarker>(line).ok()?;
    let payload_type = marker
        .payload
        .as_ref()
        .and_then(|payload| payload.record_type.as_deref());
    let payload_turn_id = marker
        .payload
        .as_ref()
        .and_then(|payload| payload.turn_id.as_deref());
    if payload_turn_id.or(marker.turn_id.as_deref()) != Some(turn_id) {
        return None;
    }
    match payload_type.or(marker.record_type.as_deref())? {
        "task_started" | "turn_started" => Some(TurnStartKind::Task),
        "turn_context" => Some(TurnStartKind::Context),
        _ => None,
    }
}

fn has_unreceived_cell(transcript: &str, turn_id: &str) -> bool {
    let raw_records = transcript
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .collect::<Vec<_>>();
    let Some(turn_start_index) = raw_records
        .iter()
        .position(|record| turn_marker_id(record).as_deref() == Some(turn_id))
    else {
        return true;
    };
    let turn_end_index = raw_records
        .iter()
        .enumerate()
        .skip(turn_start_index + 1)
        .find_map(|(index, record)| {
            turn_marker_id(record)
                .is_some_and(|record_turn_id| record_turn_id != turn_id)
                .then_some(index)
        })
        .unwrap_or(raw_records.len());
    let exec_calls = raw_records[turn_start_index..turn_end_index]
        .iter()
        .filter(|record| {
            payload(record)
                .get("type")
                .and_then(serde_json::Value::as_str)
                == Some("custom_tool_call")
                && payload(record)
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    == Some("exec")
        })
        .filter_map(|record| {
            payload(record)
                .get("call_id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .collect::<HashSet<_>>();
    if exec_calls.is_empty() {
        return true;
    }
    let tail = &raw_records[turn_start_index..];
    let mut pending_cells = HashSet::new();
    for call_id in exec_calls {
        let output = tail.iter().rev().find(|record| {
            payload(record)
                .get("type")
                .and_then(serde_json::Value::as_str)
                == Some("custom_tool_call_output")
                && payload(record)
                    .get("call_id")
                    .and_then(serde_json::Value::as_str)
                    == Some(call_id.as_str())
        });
        let Some(output) = output else {
            return true;
        };
        if let Some(cell_id) =
            record_output(payload(output)).and_then(|output| script_cell_id(&output))
        {
            pending_cells.insert(cell_id);
        }
    }

    pending_cells
        .into_iter()
        .any(|cell_id| cell_is_unreceived(tail, &cell_id))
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

fn turn_marker_id(record: &serde_json::Value) -> Option<String> {
    let record_type = payload(record)
        .get("type")
        .or_else(|| record.get("type"))
        .and_then(serde_json::Value::as_str);
    (matches!(
        record_type,
        Some("task_started" | "turn_started" | "turn_context")
    ))
    .then(|| record_turn_id(record))
    .flatten()
}

fn record_output(record: &serde_json::Value) -> Option<String> {
    ["output", "result", "content"].into_iter().find_map(|key| {
        let output = record.get(key)?;
        match output {
            serde_json::Value::String(output) => Some(output.clone()),
            serde_json::Value::Array(items) => {
                let mut output_text = String::new();
                for item in items {
                    if item.get("type").and_then(serde_json::Value::as_str) == Some("input_text")
                        && let Some(text) = item.get("text").and_then(serde_json::Value::as_str)
                    {
                        output_text.push_str(text);
                    }
                }
                Some(output_text)
            }
            _ => None,
        }
    })
}

fn script_cell_id(output: &str) -> Option<String> {
    let marker = "Script running with cell ID ";
    let cell_id = output.strip_prefix(marker)?;
    let end = cell_id
        .find(|character: char| {
            !character.is_ascii_alphanumeric()
                && character != '-'
                && character != '_'
                && character != ':'
        })
        .unwrap_or(cell_id.len());
    (end > 0).then(|| cell_id[..end].to_owned())
}

fn cell_is_unreceived(records: &[serde_json::Value], cell_id: &str) -> bool {
    let mut pending_wait = false;
    let mut received = false;
    for (wait_index, wait_call) in records.iter().enumerate().filter(|(_, record)| {
        payload(record)
            .get("type")
            .and_then(serde_json::Value::as_str)
            == Some("function_call")
            && payload(record)
                .get("name")
                .and_then(serde_json::Value::as_str)
                == Some("wait")
            && function_call_cell_id(record).as_deref() == Some(cell_id)
    }) {
        let Some(call_id) = payload(wait_call)
            .get("call_id")
            .and_then(serde_json::Value::as_str)
        else {
            pending_wait = true;
            received = false;
            continue;
        };
        let output = records
            .iter()
            .enumerate()
            .skip(wait_index + 1)
            .find(|(_, record)| {
                payload(record)
                    .get("type")
                    .and_then(serde_json::Value::as_str)
                    == Some("function_call_output")
                    && payload(record)
                        .get("call_id")
                        .and_then(serde_json::Value::as_str)
                        == Some(call_id)
            });
        let Some((_, output)) = output else {
            pending_wait = true;
            received = false;
            continue;
        };
        pending_wait = record_output(payload(output))
            .and_then(|output| script_cell_id(&output))
            .as_deref()
            == Some(cell_id);
        received = !pending_wait;
    }
    pending_wait || !received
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
        fs::create_dir_all(&root).expect("receipt root can be created");
        (directory, root)
    }

    #[rstest]
    #[case::normal_exec_result_is_recorded(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"completed command output"}}
    "#}, false)]
    #[case::outer_exec_not_recorded_yet(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
    "#}, true)]
    #[case::missing_turn_is_unconfirmed(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-b"}}
    "#}, true)]
    #[case::exec_result_not_recorded_yet(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
    "#}, true)]
    #[case::string_output_keeps_colon_cell_id(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"Script running with cell ID g12:345"}}
    "#}, true)]
    #[case::array_output_keeps_colon_cell_id(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":[{"type":"input_text","text":"Script running with cell ID g12:345"}]}}
    "#}, true)]
    #[case::marker_in_output_middle_is_ignored(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"command log: Script running with cell ID g12:345"}}
    "#}, false)]
    #[case::wait_in_progress(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"Script running with cell ID g12:345"}}
        {"timestamp":"2099-01-01T00:00:03.000Z","type":"response_item","payload":{"type":"function_call","call_id":"wait-fixture-a","name":"wait","arguments":"{\"cell_id\":\"g12:345\"}"}}
    "#}, true)]
    #[case::completed_array_wait_delivers_cell(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":[{"type":"input_text","text":"Script running with cell ID g12:345"}]}}
        {"timestamp":"2099-01-01T00:00:03.000Z","type":"response_item","payload":{"type":"function_call","call_id":"wait-fixture-a","name":"wait","arguments":"{\"cell_id\":\"g12:345\"}"}}
        {"timestamp":"2099-01-01T00:00:04.000Z","type":"response_item","payload":{"type":"function_call_output","call_id":"wait-fixture-a","output":[{"type":"input_text","text":"completed cell output"}]}}
    "#}, false)]
    #[case::array_wait_output_still_running(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"Script running with cell ID g12:345"}}
        {"timestamp":"2099-01-01T00:00:03.000Z","type":"response_item","payload":{"type":"function_call","call_id":"wait-fixture-a","name":"wait","arguments":"{\"cell_id\":\"g12:345\"}"}}
        {"timestamp":"2099-01-01T00:00:04.000Z","type":"response_item","payload":{"type":"function_call_output","call_id":"wait-fixture-a","output":[{"type":"input_text","text":"Script running with cell ID g12:345"}]}}
    "#}, true)]
    #[case::marker_in_wait_output_middle_is_ignored(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"Script running with cell ID g12:345"}}
        {"timestamp":"2099-01-01T00:00:03.000Z","type":"response_item","payload":{"type":"function_call","call_id":"wait-fixture-a","name":"wait","arguments":"{\"cell_id\":\"g12:345\"}"}}
        {"timestamp":"2099-01-01T00:00:04.000Z","type":"response_item","payload":{"type":"function_call_output","call_id":"wait-fixture-a","output":"received: Script running with cell ID g12:345"}}
    "#}, false)]
    fn transcript_state_detects_unreceived_code_mode_results(
        receipt_root: (tempfile::TempDir, PathBuf),
        #[case] transcript: &str,
        #[case] expected: bool,
    ) {
        let (_directory, root) = receipt_root;
        let path = root.join("rollout.jsonl");
        fs::write(&path, transcript).expect("transcript can be written");

        assert_eq!(
            transcript_state(&path, "turn-fixture-a")
                .expect("transcript can be parsed")
                .0,
            expected
        );
    }

    #[rstest]
    #[case::target_cell_stays_pending_after_a_later_turn(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"Script running with cell ID g12:345"}}
        {"timestamp":"2099-01-01T00:00:03.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-b"}}
        {"timestamp":"2099-01-01T00:00:04.000Z","type":"response_item","payload":{"type":"message","content":"later turn"}}
    "#}, "turn-fixture-a", true)]
    #[case::later_turn_wait_resolves_target_cell(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"Script running with cell ID g12:345"}}
        {"timestamp":"2099-01-01T00:00:03.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-b"}}
        {"timestamp":"2099-01-01T00:00:04.000Z","type":"response_item","payload":{"type":"function_call","call_id":"wait-fixture-a","name":"wait","arguments":"{\"cell_id\":\"g12:345\"}"}}
        {"timestamp":"2099-01-01T00:00:05.000Z","type":"response_item","payload":{"type":"function_call_output","call_id":"wait-fixture-a","output":"completed cell output"}}
    "#}, "turn-fixture-a", false)]
    #[case::previous_turn_cell_does_not_poison_target(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-previous"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-previous","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-previous","output":"Script running with cell ID old:cell"}}
        {"timestamp":"2099-01-01T00:00:03.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:04.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:05.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"completed command output"}}
    "#}, "turn-fixture-a", false)]
    #[case::unrelated_later_turn_cell_does_not_poison_target(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"completed command output"}}
        {"timestamp":"2099-01-01T00:00:03.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-b"}}
        {"timestamp":"2099-01-01T00:00:04.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-b","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:05.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-b","output":"Script running with cell ID unrelated:cell"}}
    "#}, "turn-fixture-a", false)]
    #[case::legacy_root_level_turn_start(indoc! {r#"
        {"type":"turn_started","turn_id":"turn-fixture-a"}
        {"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}
        {"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"completed command output"}
    "#}, "turn-fixture-a", false)]
    #[case::turn_context_before_task_started_marks_same_turn(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"turn_context","payload":{"turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:03.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"completed command output"}}
        {"timestamp":"2099-01-01T00:00:04.000Z","type":"turn_context","payload":{"turn_id":"turn-fixture-b"}}
    "#}, "turn-fixture-a", false)]
    #[case::turn_context_can_identify_turn_without_task_started(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"turn_context","payload":{"turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"completed command output"}}
    "#}, "turn-fixture-a", false)]
    #[case::task_start_is_preferred_to_later_context(indoc! {r#"
        {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
        {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
        {"timestamp":"2099-01-01T00:00:02.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"completed command output"}}
        {"timestamp":"2099-01-01T00:00:03.000Z","type":"turn_context","payload":{"turn_id":"turn-fixture-a"}}
    "#}, "turn-fixture-a", false)]
    fn transcript_state_uses_hook_turn_and_later_wait_records(
        receipt_root: (tempfile::TempDir, PathBuf),
        #[case] transcript: &str,
        #[case] turn_id: &str,
        #[case] expected: bool,
    ) {
        let (_directory, root) = receipt_root;
        let path = root.join("rollout.jsonl");
        fs::write(&path, transcript).expect("transcript can be written");

        assert_eq!(
            transcript_state(&path, turn_id)
                .expect("transcript can be parsed")
                .0,
            expected
        );
    }

    #[test]
    fn transcript_state_finds_turn_start_across_large_lines_without_final_newline() {
        let directory = tempfile::tempdir().expect("receipt root is available");
        let path = directory.path().join("rollout.jsonl");
        let transcript = indoc! {r#"
            {"timestamp":"2099-01-01T00:00:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-a"}}
            {"timestamp":"2099-01-01T00:00:01.000Z","type":"response_item","payload":{"type":"custom_tool_call","call_id":"exec-fixture-a","name":"exec"}}
            {"timestamp":"2099-01-01T00:00:02.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-fixture-b"}}
            {"timestamp":"2099-01-01T00:00:03.000Z","type":"response_item","payload":{"type":"message","content":"__FILLER__"}}
            {"timestamp":"2099-01-01T00:00:04.000Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"exec-fixture-a","output":"Script running with cell ID g12:345"}}
        "#}
        .replace("__FILLER__", &"x".repeat(70 * 1024));
        let transcript = transcript.trim_end_matches('\n');
        fs::write(&path, transcript).expect("transcript can be written");

        assert!(
            transcript_state(&path, "turn-fixture-a")
                .expect("transcript can be parsed")
                .0
        );
    }
}
