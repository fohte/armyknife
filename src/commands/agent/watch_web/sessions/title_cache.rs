use std::collections::HashMap;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::SystemTime;

use crate::commands::agent::claude_sessions;
use crate::commands::agent::session_title::title_display_name;
use crate::commands::agent::types::Session;

static TITLE_CACHE: OnceLock<TitleCache> = OnceLock::new();
const MAX_CACHED_TITLES: usize = 1024;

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
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(unix)]
    changed_at_seconds: i64,
    #[cfg(unix)]
    changed_at_nanoseconds: i64,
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
        let mut entries = self.lock_entries();
        if entries.len() >= MAX_CACHED_TITLES
            && !entries.contains_key(transcript_path)
            && let Some(path) = entries.keys().next().cloned()
        {
            entries.remove(&path);
        }
        entries.insert(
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
            #[cfg(unix)]
            device: metadata.dev(),
            #[cfg(unix)]
            inode: metadata.ino(),
            #[cfg(unix)]
            changed_at_seconds: metadata.ctime(),
            #[cfg(unix)]
            changed_at_nanoseconds: metadata.ctime_nsec(),
        },
        || title_display_name(session),
    )
}

#[cfg(test)]
mod tests {
    use super::{TitleCache, TranscriptFingerprint};
    use rstest::rstest;
    use std::path::Path;
    use std::time::SystemTime;

    fn fingerprint(modified_seconds: u64, len: u64, _inode: u64) -> TranscriptFingerprint {
        TranscriptFingerprint {
            modified: SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(modified_seconds),
            len,
            #[cfg(unix)]
            device: 1,
            #[cfg(unix)]
            inode: _inode,
            #[cfg(unix)]
            changed_at_seconds: modified_seconds as i64,
            #[cfg(unix)]
            changed_at_nanoseconds: 0,
        }
    }

    #[rstest]
    #[case::unchanged(false, "first title", 1)]
    #[case::transcript_appended(true, "appended title", 2)]
    fn cached_title_is_reused_or_rederived_after_transcript_append(
        #[case] appended: bool,
        #[case] expected_title: &str,
        #[case] expected_resolve_count: usize,
    ) {
        let cache = TitleCache::default();
        let path = Path::new("/example/session.jsonl");
        let initial_fingerprint = fingerprint(0, 10, 1);
        let next_fingerprint = if appended {
            fingerprint(1, 20, 1)
        } else {
            initial_fingerprint.clone()
        };
        let mut resolve_count = 0;

        let first = cache.resolve(path, initial_fingerprint, || {
            resolve_count += 1;
            "first title".to_string()
        });
        let second = cache.resolve(path, next_fingerprint, || {
            resolve_count += 1;
            "appended title".to_string()
        });

        assert_eq!(
            (first, second, resolve_count),
            (
                "first title".to_string(),
                expected_title.to_string(),
                expected_resolve_count,
            ),
        );
    }
}
