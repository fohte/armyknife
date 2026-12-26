use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use serde_json::Value;

use super::messages::claude_content_text;
use crate::commands::agent::types::Session;

const INTERRUPT_PREFIX: &str = "[Request interrupted by user";

/// Finds the end of a turn in what a transcript gains after `start`.
#[derive(Clone)]
pub(super) struct TurnEndWatch {
    path: PathBuf,
    offset: u64,
}

impl TurnEndWatch {
    /// `None` when the session has no readable transcript.
    pub(super) fn start(session: &Session) -> Option<Self> {
        let path = session.transcript_path.clone()?;
        let offset = std::fs::metadata(&path).ok()?.len();
        Some(Self { path, offset })
    }

    /// Whether the user interrupted the turn, or the input of another turn arrived.
    pub(super) fn turn_ended(&self) -> bool {
        let mut appended = Vec::new();
        let read = File::open(&self.path).and_then(|mut file| {
            file.seek(SeekFrom::Start(self.offset))?;
            file.read_to_end(&mut appended)
        });
        read.is_ok()
            && String::from_utf8_lossy(&appended)
                .lines()
                // A line still being written does not parse.
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .any(|record| {
                    record.get("type").and_then(Value::as_str) == Some("user")
                        && (record.pointer("/origin/kind").is_some() || is_interrupt(&record))
                })
    }
}

fn is_interrupt(user_record: &Value) -> bool {
    claude_content_text(
        user_record
            .get("message")
            .and_then(|message| message.get("content")),
    )
    .starts_with(INTERRUPT_PREFIX)
}
