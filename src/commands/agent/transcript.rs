use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

mod slim;

pub(super) use slim::run;
pub use slim::{SlimArgs, TranscriptCommands};

const CHUNK_SIZE: usize = 16 * 1024;

/// Claude Code records this model on responses no model produced, such as API errors.
const SYNTHETIC_MODEL: &str = "<synthetic>";

fn claude_assistant_model(record: &Value) -> Option<&str> {
    if record.get("type").and_then(Value::as_str) != Some("assistant") {
        return None;
    }

    record
        .pointer("/message/model")
        .and_then(Value::as_str)
        .filter(|model| !model.is_empty() && *model != SYNTHETIC_MODEL)
}

/// Returns the model of the last response in the transcript.
pub(super) fn latest_claude_model(path: &Path) -> Option<String> {
    let record = last_record(path, None, |record| {
        claude_assistant_model(record).is_some()
    })?;
    claude_assistant_model(&record).map(str::to_owned)
}

/// Reads the transcript backwards, giving up after `max_scan_bytes`.
pub(super) fn last_record(
    path: &Path,
    max_scan_bytes: Option<u64>,
    is_wanted: impl Fn(&Value) -> bool,
) -> Option<Value> {
    let mut file = File::open(path).ok()?;
    let mut remaining = file.seek(SeekFrom::End(0)).ok()?;
    let scan_start = max_scan_bytes.map_or(0, |limit| remaining.saturating_sub(limit));
    let mut carry = Vec::new();

    while remaining > scan_start {
        let start = remaining.saturating_sub(CHUNK_SIZE as u64).max(scan_start);
        let mut chunk = vec![0; usize::try_from(remaining - start).ok()?];
        file.seek(SeekFrom::Start(start)).ok()?;
        file.read_exact(&mut chunk).ok()?;
        chunk.extend_from_slice(&carry);

        let mut lines = chunk.split(|byte| *byte == b'\n').collect::<Vec<_>>();
        if start > 0 {
            if start > scan_start {
                carry = lines.first()?.to_vec();
                lines.remove(0);
            } else {
                carry.clear();
                if scan_start > 0 {
                    lines.remove(0);
                }
            }
        } else {
            carry.clear();
        }

        for line in lines.into_iter().rev().filter(|line| !line.is_empty()) {
            let Ok(value) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            if is_wanted(&value) {
                return Some(value);
            }
        }

        remaining = start;
    }

    None
}
