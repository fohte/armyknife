use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::super::model::{ContextUsage, RateLimits, SessionUsage};
use super::{codex_context, codex_rate_limits, parse_timestamp};
use crate::commands::agent::types::Engine;

#[derive(Clone, Debug, PartialEq, Eq)]
struct TranscriptFileIdentity {
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(windows)]
    volume_serial_number: Option<u32>,
    #[cfg(windows)]
    file_index: Option<u64>,
    #[cfg(not(any(unix, windows)))]
    created: Option<std::time::SystemTime>,
}

#[derive(Clone, Default)]
struct TranscriptUsage {
    model: Option<String>,
    effort: Option<String>,
    version: Option<String>,
    context: Option<ContextUsage>,
    rate_limits: RateLimits,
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
                if parsed_rate_limits.has_any() {
                    self.rate_limits = parsed_rate_limits;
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
}

static ROLLOUT_TRANSCRIPT_CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedTranscript>>> =
    OnceLock::new();

pub(crate) fn read_transcript(path: &Path, session_id: &str) -> Option<SessionUsage> {
    let mut file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    let identity = transcript_file_identity(&metadata);
    let mut cache = ROLLOUT_TRANSCRIPT_CACHE
        .get_or_init(Default::default)
        .lock()
        .ok()?;
    let cached = cache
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
            return cached.session_usage(session_id);
        }
        let pending_length = cached.pending.len();
        let mut appended = std::mem::take(&mut cached.pending);
        if file.read_to_end(&mut appended).is_err() {
            appended.truncate(pending_length);
            appended.shrink_to_fit();
            cached.pending = appended;
            return cached.session_usage(session_id);
        }
        let bytes_read = appended.len().saturating_sub(pending_length);
        cached.offset = cached.offset.saturating_add(bytes_read as u64);
        let mut start = 0;
        while let Some(relative_end) = appended[start..].iter().position(|byte| *byte == b'\n') {
            let end = start + relative_end;
            if let Ok(record) = serde_json::from_slice::<Value>(&appended[start..end]) {
                cached.usage.apply(&record);
            }
            start = end + 1;
        }
        cached.pending_record = serde_json::from_slice(&appended[start..]).ok();
        cached.pending = appended[start..].to_vec();
    }

    cached.session_usage(session_id)
}

pub(crate) fn retain_transcript_cache(paths: &HashSet<PathBuf>) {
    let Some(cache) = ROLLOUT_TRANSCRIPT_CACHE.get() else {
        return;
    };
    if let Ok(mut cache) = cache.lock() {
        cache.retain(|path, _| paths.contains(path));
    }
}

fn transcript_file_identity(metadata: &fs::Metadata) -> TranscriptFileIdentity {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        TranscriptFileIdentity {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        TranscriptFileIdentity {
            volume_serial_number: metadata.volume_serial_number(),
            file_index: metadata.file_index(),
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        TranscriptFileIdentity {
            created: metadata.created().ok(),
        }
    }
}
