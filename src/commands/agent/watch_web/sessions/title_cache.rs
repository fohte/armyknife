use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::SystemTime;

use crate::commands::agent::claude_sessions;
use crate::commands::agent::session_title::title_display_name;
use crate::commands::agent::types::Session;

static TITLE_CACHE: OnceLock<TitleCache> = OnceLock::new();

#[derive(Default)]
pub(super) struct TitleCache {
    entries: Mutex<HashMap<PathBuf, CachedTitle>>,
}

struct CachedTitle {
    fingerprint: TranscriptFingerprint,
    title: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct TranscriptFingerprint {
    modified: SystemTime,
    len: u64,
}

impl TitleCache {
    fn resolve(
        &self,
        transcript_path: &Path,
        fingerprint: TranscriptFingerprint,
        resolve_title: impl FnOnce() -> String,
    ) -> String {
        {
            let entries = self.lock_entries();
            if let Some(entry) = entries
                .get(transcript_path)
                .filter(|entry| entry.fingerprint == fingerprint)
            {
                return entry.title.clone();
            }
        }

        let title = resolve_title();
        self.lock_entries().insert(
            transcript_path.to_path_buf(),
            CachedTitle {
                fingerprint,
                title: title.clone(),
            },
        );
        title
    }

    fn lock_entries(&self) -> MutexGuard<'_, HashMap<PathBuf, CachedTitle>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub(super) fn title_cache() -> &'static TitleCache {
    TITLE_CACHE.get_or_init(TitleCache::default)
}

pub(super) fn display_name(cache: &TitleCache, session: &Session) -> String {
    if session.label.is_some() {
        return title_display_name(session);
    }

    let Some(transcript_path) =
        claude_sessions::session_jsonl_path(&session.cwd, &session.session_id)
    else {
        return title_display_name(session);
    };
    let Ok(metadata) = fs::metadata(&transcript_path) else {
        return title_display_name(session);
    };
    let Ok(modified) = metadata.modified() else {
        return title_display_name(session);
    };

    cache.resolve(
        &transcript_path,
        TranscriptFingerprint {
            modified,
            len: metadata.len(),
        },
        || title_display_name(session),
    )
}

#[cfg(test)]
mod tests {
    use super::{TitleCache, TranscriptFingerprint};
    use std::path::Path;
    use std::time::SystemTime;

    #[test]
    fn cached_title_is_reused_when_transcript_fingerprint_is_unchanged() {
        let cache = TitleCache::default();
        let path = Path::new("/example/session.jsonl");
        let fingerprint = TranscriptFingerprint {
            modified: SystemTime::UNIX_EPOCH,
            len: 10,
        };
        let mut resolve_count = 0;

        let first = cache.resolve(path, fingerprint.clone(), || {
            resolve_count += 1;
            "first title".to_string()
        });
        let second = cache.resolve(path, fingerprint, || {
            resolve_count += 1;
            "second title".to_string()
        });

        assert_eq!(
            (first, second, resolve_count),
            ("first title".to_string(), "first title".to_string(), 1)
        );
    }

    #[test]
    fn cached_title_is_rederived_when_transcript_fingerprint_changes() {
        let cache = TitleCache::default();
        let path = Path::new("/example/session.jsonl");
        let initial_fingerprint = TranscriptFingerprint {
            modified: SystemTime::UNIX_EPOCH,
            len: 10,
        };
        let changed_fingerprint = TranscriptFingerprint {
            modified: SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1),
            len: 20,
        };
        let mut resolve_count = 0;

        let first = cache.resolve(path, initial_fingerprint, || {
            resolve_count += 1;
            "first title".to_string()
        });
        let changed = cache.resolve(path, changed_fingerprint, || {
            resolve_count += 1;
            "changed title".to_string()
        });

        assert_eq!(
            (first, changed, resolve_count),
            ("first title".to_string(), "changed title".to_string(), 2)
        );
    }
}
