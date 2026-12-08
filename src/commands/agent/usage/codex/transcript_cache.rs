use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::super::model::{ContextUsage, EngineQuota, RateLimits, SessionUsage};
use super::{codex_context, codex_rate_limits, parse_timestamp};
use crate::commands::agent::types::Engine;

#[derive(Clone, Debug, PartialEq, Eq)]
struct TranscriptFileIdentity {
    device: u64,
    inode: u64,
}

#[derive(Clone, Default)]
struct TranscriptUsage {
    model: Option<String>,
    effort: Option<String>,
    version: Option<String>,
    context: Option<ContextUsage>,
    rate_limits: RateLimits,
    // Later token_count records can omit rate limits while still advancing observed_at.
    rate_limits_observed_at: Option<DateTime<Utc>>,
    observed_at: Option<DateTime<Utc>>,
}

impl TranscriptUsage {
    fn apply(&mut self, record: &Value) {
        match record.get("type").and_then(Value::as_str) {
            Some("turn_context") => {
                if let Some(payload) = record.get("payload") {
                    if let Some(value) = payload.get("model").and_then(Value::as_str) {
                        self.model = Some(value.to_owned());
                    }
                    if let Some(value) = payload
                        .get("effort")
                        .or_else(|| payload.get("reasoning_effort"))
                        .and_then(Value::as_str)
                    {
                        self.effort = Some(value.to_owned());
                    }
                }
            }
            Some("session_meta") => {
                self.version = record
                    .pointer("/payload/cli_version")
                    .and_then(Value::as_str)
                    .or_else(|| record.get("cli_version").and_then(Value::as_str))
                    .map(str::to_owned)
                    .or_else(|| self.version.clone());
            }
            Some("event_msg")
                if record.pointer("/payload/type").and_then(Value::as_str)
                    == Some("token_count") =>
            {
                let payload = record.get("payload");
                let info = payload.and_then(|payload| payload.get("info"));
                if let Some(info) = info
                    && let Some(usage) = info
                        .get("last_token_usage")
                        .or_else(|| info.get("total_token_usage"))
                {
                    self.context = codex_context(usage, info.get("model_context_window"));
                }
                let parsed_rate_limits = codex_rate_limits(
                    payload
                        .and_then(|payload| payload.get("rate_limits"))
                        .or_else(|| info.and_then(|info| info.get("rate_limits"))),
                );
                if parsed_rate_limits.has_any()
                    && let Some(observed_at) = record
                        .get("timestamp")
                        .and_then(Value::as_str)
                        .and_then(parse_timestamp)
                {
                    self.rate_limits = parsed_rate_limits;
                    self.rate_limits_observed_at = Some(observed_at);
                }
                self.observed_at = record
                    .get("timestamp")
                    .and_then(Value::as_str)
                    .and_then(parse_timestamp);
            }
            _ => {}
        }
    }

    fn session_usage(&self, session_id: &str) -> Option<SessionUsage> {
        (self.model.is_some()
            || self.effort.is_some()
            || self.context.is_some()
            || self.rate_limits.has_any()
            || self.version.is_some())
        .then(|| SessionUsage {
            session_id: session_id.to_owned(),
            engine: Engine::Codex,
            model: self.model.clone(),
            effort: self.effort.clone(),
            context: self.context.clone(),
            rate_limits: self.rate_limits.clone(),
            version: self.version.clone(),
            observed_at: self.observed_at.unwrap_or_else(Utc::now),
        })
    }

    fn quota(&self) -> Option<EngineQuota> {
        Some(EngineQuota {
            engine: Engine::Codex,
            rate_limits: self.rate_limits.clone(),
            observed_at: self.rate_limits_observed_at?,
        })
        .filter(|_| self.rate_limits.has_any())
    }
}

#[derive(Clone)]
struct CachedTranscript {
    identity: TranscriptFileIdentity,
    offset: u64,
    pending: Vec<u8>,
    pending_record: Option<Value>,
    usage: TranscriptUsage,
}

impl CachedTranscript {
    fn session_usage(&self, session_id: &str) -> Option<SessionUsage> {
        let mut usage = self.usage.clone();
        if let Some(record) = &self.pending_record {
            usage.apply(record);
        }
        usage.session_usage(session_id)
    }

    fn quota(&self) -> Option<EngineQuota> {
        let mut usage = self.usage.clone();
        if let Some(record) = &self.pending_record {
            usage.apply(record);
        }
        usage.quota()
    }
}

#[derive(Default)]
pub(crate) struct TranscriptCache {
    entries: HashMap<PathBuf, CachedTranscript>,
}

impl TranscriptCache {
    pub(crate) fn read_transcript(
        &mut self,
        path: &Path,
        session_id: &str,
    ) -> Option<SessionUsage> {
        self.refresh_transcript(path);
        self.entries.get(path)?.session_usage(session_id)
    }

    pub(crate) fn read_quota(&mut self, path: &Path) -> Option<EngineQuota> {
        self.refresh_transcript(path);
        self.entries.get(path)?.quota()
    }

    fn refresh_transcript(&mut self, path: &Path) {
        let Ok(mut file) = File::open(path) else {
            return;
        };
        let Ok(metadata) = file.metadata() else {
            return;
        };
        let identity = transcript_file_identity(&metadata);
        let cached = self
            .entries
            .entry(path.to_path_buf())
            .or_insert_with(|| CachedTranscript {
                identity: identity.clone(),
                offset: 0,
                pending: Vec::new(),
                pending_record: None,
                usage: TranscriptUsage::default(),
            });
        // Codex rollouts are append-only, so unchanged prefixes are trusted between refreshes.
        if cached.identity != identity || metadata.len() < cached.offset {
            *cached = CachedTranscript {
                identity,
                offset: 0,
                pending: Vec::new(),
                pending_record: None,
                usage: TranscriptUsage::default(),
            };
        }

        if metadata.len() > cached.offset {
            if file.seek(SeekFrom::Start(cached.offset)).is_err() {
                return;
            }
            let mut pending = cached.pending.clone();
            let mut usage = cached.usage.clone();
            let mut bytes_read = 0_u64;
            let mut chunk = [0_u8; 8 * 1024];
            loop {
                let count = match file.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(count) => count,
                    Err(_) => return,
                };
                bytes_read = bytes_read.saturating_add(count as u64);
                let mut line_start = 0;
                let mut search_from = pending.len();
                pending.extend_from_slice(&chunk[..count]);
                while let Some(relative_end) = pending[search_from..]
                    .iter()
                    .position(|byte| *byte == b'\n')
                {
                    let end = search_from + relative_end;
                    if let Ok(record) = serde_json::from_slice::<Value>(&pending[line_start..end]) {
                        usage.apply(&record);
                    }
                    line_start = end + 1;
                    search_from = line_start;
                }
                if line_start > 0 {
                    pending.drain(..line_start);
                    if pending.capacity() > pending.len().saturating_add(32 * 1024) {
                        pending.shrink_to_fit();
                    }
                }
            }
            if bytes_read > 0 {
                cached.offset = cached.offset.saturating_add(bytes_read);
                cached.pending_record = serde_json::from_slice(&pending).ok();
                cached.pending = pending;
                cached.usage = usage;
            }
        }
    }

    pub(crate) fn retain(&mut self, paths: &HashSet<PathBuf>) {
        self.entries.retain(|path, _| paths.contains(path));
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }
}

fn transcript_file_identity(metadata: &fs::Metadata) -> TranscriptFileIdentity {
    use std::os::unix::fs::MetadataExt;
    TranscriptFileIdentity {
        device: metadata.dev(),
        inode: metadata.ino(),
    }
}
