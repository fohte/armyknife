use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::messages::claude_content_text;
use crate::commands::agent::types::{Engine, Session, SessionStatus};

const MAX_TAIL_SIZE: usize = 64 * 1024;
const INTERRUPT_PREFIX: &str = "[Request interrupted by user";

pub(super) fn interrupted_session_ids(sessions: Vec<Session>) -> HashSet<String> {
    sessions
        .into_iter()
        .filter_map(|session| {
            is_waiting_after_user_interrupt(&session).then_some(session.session_id)
        })
        .collect()
}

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

pub(super) fn is_waiting_after_user_interrupt(session: &Session) -> bool {
    if session.engine != Engine::Claude || session.status != SessionStatus::Running {
        return false;
    }

    let Some(path) = session.transcript_path.as_deref() else {
        return false;
    };
    match latest_relevant_record_is_interrupt(path) {
        Ok(is_interrupted) => is_interrupted,
        Err(error) => {
            tracing::warn!(
                session_id = %session.session_id,
                transcript_path = %path.display(),
                %error,
                "failed to inspect Claude transcript for a user interrupt"
            );
            false
        }
    }
}

fn latest_relevant_record_is_interrupt(path: &Path) -> io::Result<bool> {
    let file = File::open(path)?;
    let file_size = file.metadata()?.len();
    if file_size == 0 {
        return Ok(false);
    }

    let read_size = file_size.min(MAX_TAIL_SIZE as u64) as usize;
    let mut reader = BufReader::new(file);
    reader.seek(SeekFrom::End(-(read_size as i64)))?;
    let mut buffer = vec![0; read_size];
    reader.read_exact(&mut buffer)?;

    let content = String::from_utf8_lossy(&buffer);
    let complete_content = if (read_size as u64) < file_size {
        let Some(first_newline) = content.find('\n') else {
            return Ok(false);
        };
        &content[first_newline + 1..]
    } else {
        &content
    };

    for line in complete_content.lines().rev() {
        if line.trim().is_empty() {
            continue;
        }
        let record = serde_json::from_str::<Value>(line)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;

        if record
            .get("attachment")
            .and_then(|attachment| attachment.get("type"))
            .and_then(Value::as_str)
            == Some("queued_command")
        {
            return Ok(false);
        }

        match record.get("type").and_then(Value::as_str) {
            Some("assistant") => return Ok(false),
            Some("user") => return Ok(is_interrupt(&record)),
            _ => {}
        }
    }

    Ok(false)
}
