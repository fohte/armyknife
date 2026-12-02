use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow};

use super::{FileSignature, file_signature, quota_from_line, rollout_paths_from};
use crate::commands::agent::usage::model::EngineQuota;

type RolloutKey = (Reverse<std::time::SystemTime>, PathBuf);

#[derive(Clone)]
pub(crate) struct RolloutQuotaIndex {
    inner: Arc<Mutex<RolloutQuotaIndexInner>>,
    watcher_available: Arc<AtomicBool>,
}

struct RolloutQuotaIndexInner {
    codex_home: PathBuf,
    rollouts: BTreeMap<RolloutKey, IndexedRollout>,
    keys_by_path: HashMap<PathBuf, RolloutKey>,
    directory_rollout_counts: HashMap<PathBuf, usize>,
    cached_reads: HashMap<PathBuf, CachedRolloutRead>,
    latest_quota: Option<EngineQuota>,
}

struct IndexedRollout {
    signature: FileSignature,
    quota: Option<EngineQuota>,
    quota_loaded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RolloutFileIdentity {
    device: u64,
    inode: u64,
}

struct CachedRolloutRead {
    identity: RolloutFileIdentity,
    signature: FileSignature,
    offset: u64,
    pending: Vec<u8>,
    quota: Option<EngineQuota>,
}

impl RolloutQuotaIndex {
    pub(crate) fn empty(codex_home: &Path) -> Self {
        let codex_home = canonicalize_event_path(codex_home);
        Self {
            inner: Arc::new(Mutex::new(RolloutQuotaIndexInner {
                codex_home,
                rollouts: BTreeMap::new(),
                keys_by_path: HashMap::new(),
                directory_rollout_counts: HashMap::new(),
                cached_reads: HashMap::new(),
                latest_quota: None,
            })),
            watcher_available: Arc::new(AtomicBool::new(true)),
        }
    }

    #[cfg(test)]
    fn new_with(
        codex_home: &Path,
        scan_paths: impl FnMut(&Path) -> Result<Vec<PathBuf>>,
        signature_for: impl FnMut(&Path) -> Result<Option<FileSignature>>,
    ) -> Result<Self> {
        let index = Self::empty(codex_home);
        index
            .inner
            .lock()
            .map_err(|_| anyhow!("Codex rollout index lock is poisoned"))?
            .rescan_with(scan_paths, signature_for, &mut |_| {})?;
        Ok(index)
    }

    pub(crate) fn latest_quota(&self) -> Result<Option<EngineQuota>> {
        self.inner
            .lock()
            .map(|index| index.latest_quota.clone())
            .map_err(|_| anyhow!("Codex rollout index lock is poisoned"))
    }

    pub(crate) fn watcher_available(&self) -> bool {
        self.watcher_available.load(Ordering::Relaxed)
    }

    pub(crate) fn set_watcher_available(&self, available: bool) {
        self.watcher_available.store(available, Ordering::Relaxed);
    }

    pub(crate) fn apply_paths(&self, paths: &[PathBuf]) -> Result<bool> {
        self.apply_paths_with(
            paths,
            &mut rollout_paths_from,
            &mut file_signature,
            &mut |_| {},
        )
    }

    fn apply_paths_with(
        &self,
        paths: &[PathBuf],
        scan_paths: &mut impl FnMut(&Path) -> Result<Vec<PathBuf>>,
        signature_for: &mut impl FnMut(&Path) -> Result<Option<FileSignature>>,
        bytes_read: &mut impl FnMut(u64),
    ) -> Result<bool> {
        let mut index = self
            .inner
            .lock()
            .map_err(|_| anyhow!("Codex rollout index lock is poisoned"))?;
        let paths = paths
            .iter()
            .map(|path| canonicalize_event_path(path))
            .collect::<Vec<_>>();
        if paths
            .iter()
            .any(|path| index.is_relevant_directory_event(path))
        {
            index.rescan_with(scan_paths, signature_for, bytes_read)?;
            return Ok(true);
        }
        let relevant_paths = paths
            .into_iter()
            .filter(|path| index.is_rollout_path(path))
            .collect::<HashSet<_>>();
        if relevant_paths.is_empty() {
            return Ok(false);
        }

        for path in relevant_paths {
            index.update_path_with(&path, signature_for)?;
        }
        index.refresh_latest_quota_with(signature_for, bytes_read)?;
        Ok(true)
    }

    pub(crate) fn rescan(&self) -> Result<()> {
        let mut index = self
            .inner
            .lock()
            .map_err(|_| anyhow!("Codex rollout index lock is poisoned"))?;
        index.rescan_with(rollout_paths_from, file_signature, &mut |_| {})
    }
}

impl RolloutQuotaIndexInner {
    fn rescan_with(
        &mut self,
        mut scan_paths: impl FnMut(&Path) -> Result<Vec<PathBuf>>,
        mut signature_for: impl FnMut(&Path) -> Result<Option<FileSignature>>,
        bytes_read: &mut impl FnMut(u64),
    ) -> Result<()> {
        let paths = self.scan_paths(&mut scan_paths)?;
        let current_paths = paths.iter().cloned().collect::<HashSet<_>>();
        let stale_paths = self
            .keys_by_path
            .keys()
            .filter(|path| !current_paths.contains(*path))
            .cloned()
            .collect::<Vec<_>>();
        for path in stale_paths {
            self.remove_path(&path);
        }
        for path in paths {
            self.update_path_with(&path, &mut signature_for)?;
        }
        self.refresh_latest_quota_with(&mut signature_for, bytes_read)
    }

    fn is_rollout_path(&self, path: &Path) -> bool {
        self.is_session_path(path)
            && path
                .extension()
                .is_some_and(|extension| extension == "jsonl")
            && path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("rollout-"))
    }

    fn is_relevant_directory_event(&self, path: &Path) -> bool {
        self.is_session_path(path)
            && (path.is_dir() || self.directory_rollout_counts.contains_key(path))
    }

    fn is_session_path(&self, path: &Path) -> bool {
        path.starts_with(self.codex_home.join("sessions"))
            || path.starts_with(self.codex_home.join("archived_sessions"))
    }

    fn scan_paths(
        &self,
        scan_paths: &mut impl FnMut(&Path) -> Result<Vec<PathBuf>>,
    ) -> Result<Vec<PathBuf>> {
        let mut paths = Vec::new();
        for root in [
            self.codex_home.join("sessions"),
            self.codex_home.join("archived_sessions"),
        ] {
            paths.extend(scan_paths(&root)?);
        }
        paths.sort();
        paths.dedup();
        Ok(paths)
    }

    fn update_path_with(
        &mut self,
        path: &Path,
        signature_for: &mut impl FnMut(&Path) -> Result<Option<FileSignature>>,
    ) -> Result<()> {
        let signature = signature_for(path)?;
        if let Some(signature) = signature {
            if self
                .keys_by_path
                .get(path)
                .and_then(|key| self.rollouts.get(key))
                .is_some_and(|rollout| rollout.signature == signature)
            {
                return Ok(());
            }
            self.remove_indexed_path(path);
            let key = (Reverse(signature.modified), path.to_path_buf());
            self.keys_by_path.insert(path.to_path_buf(), key.clone());
            self.rollouts.insert(
                key,
                IndexedRollout {
                    signature,
                    quota: None,
                    quota_loaded: false,
                },
            );
            self.update_directory_rollout_count(path, true);
        } else {
            self.remove_path(path);
        }
        Ok(())
    }

    fn remove_path(&mut self, path: &Path) {
        self.cached_reads.remove(path);
        self.remove_indexed_path(path);
    }

    fn remove_indexed_path(&mut self, path: &Path) {
        if let Some(key) = self.keys_by_path.remove(path) {
            self.rollouts.remove(&key);
            self.update_directory_rollout_count(path, false);
        }
    }

    fn update_directory_rollout_count(&mut self, path: &Path, add: bool) {
        let Some(root) = [
            self.codex_home.join("sessions"),
            self.codex_home.join("archived_sessions"),
        ]
        .into_iter()
        .find(|root| path.starts_with(root)) else {
            return;
        };
        let mut directory = path.parent();
        while let Some(path) = directory {
            if !path.starts_with(&root) {
                break;
            }
            if add {
                *self
                    .directory_rollout_counts
                    .entry(path.to_path_buf())
                    .or_default() += 1;
            } else if let Some(count) = self.directory_rollout_counts.get_mut(path) {
                *count -= 1;
                if *count == 0 {
                    self.directory_rollout_counts.remove(path);
                }
            }
            if path == root {
                break;
            }
            directory = path.parent();
        }
    }

    fn refresh_latest_quota_with(
        &mut self,
        signature_for: &mut impl FnMut(&Path) -> Result<Option<FileSignature>>,
        bytes_read: &mut impl FnMut(u64),
    ) -> Result<()> {
        let missing_paths = {
            self.latest_quota = None;
            let (rollouts, cached_reads, latest_quota) = (
                &mut self.rollouts,
                &mut self.cached_reads,
                &mut self.latest_quota,
            );
            let mut missing_paths = Vec::new();
            for (key, rollout) in rollouts {
                if !rollout.quota_loaded {
                    let path = &key.1;
                    let cached_read = cached_reads.remove(path);
                    let read =
                        read_rollout_quota(path, &rollout.signature, cached_read, signature_for);
                    let (cached_read, stable, count) = match read {
                        Ok(read) => read,
                        Err(error) if is_not_found(&error) => {
                            missing_paths.push(path.clone());
                            continue;
                        }
                        Err(error) => return Err(error),
                    };
                    bytes_read(count);
                    rollout.quota = cached_read.quota.clone();
                    cached_reads.insert(path.clone(), cached_read);
                    if stable {
                        rollout.quota_loaded = true;
                    }
                }
                if let Some(quota) = &rollout.quota {
                    *latest_quota = Some(quota.clone());
                    break;
                }
            }
            missing_paths
        };
        for path in missing_paths {
            self.remove_path(&path);
        }
        Ok(())
    }
}

fn canonicalize_event_path(path: &Path) -> PathBuf {
    let mut ancestor = path;
    let mut missing_components = Vec::new();
    loop {
        if let Ok(mut canonical) = fs::canonicalize(ancestor) {
            for component in missing_components.iter().rev() {
                canonical.push(component);
            }
            return canonical;
        }
        let Some(name) = ancestor.file_name() else {
            return path.to_path_buf();
        };
        missing_components.push(name.to_os_string());
        let Some(parent) = ancestor.parent() else {
            return path.to_path_buf();
        };
        ancestor = parent;
    }
}

fn is_not_found(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

fn read_rollout_quota(
    path: &Path,
    signature: &FileSignature,
    cached: Option<CachedRolloutRead>,
    signature_for: &mut impl FnMut(&Path) -> Result<Option<FileSignature>>,
) -> Result<(CachedRolloutRead, bool, u64)> {
    let mut file =
        File::open(path).with_context(|| format!("opening Codex rollout {}", path.display()))?;
    let metadata = file
        .metadata()
        .with_context(|| format!("inspecting Codex rollout {}", path.display()))?;
    let identity = RolloutFileIdentity {
        device: metadata.dev(),
        inode: metadata.ino(),
    };
    let should_reset = cached.as_ref().is_none_or(|cached| {
        cached.identity != identity
            || signature.length < cached.offset
            || (signature.length == cached.offset
                && cached.signature.modified != signature.modified)
    });
    let mut cached = match cached {
        Some(cached) if !should_reset => cached,
        _ => CachedRolloutRead {
            identity,
            signature: signature.clone(),
            offset: 0,
            pending: Vec::new(),
            quota: None,
        },
    };

    let mut bytes_read = 0;
    if signature.length > cached.offset {
        file.seek(SeekFrom::Start(cached.offset))
            .with_context(|| format!("seeking in Codex rollout {}", path.display()))?;
        let mut appended = Vec::new();
        let remaining = signature.length - cached.offset;
        file.take(remaining)
            .read_to_end(&mut appended)
            .with_context(|| format!("reading Codex rollout {}", path.display()))?;
        bytes_read = appended.len() as u64;
        cached.offset = cached.offset.saturating_add(appended.len() as u64);
        cached.pending.extend_from_slice(&appended);
        let mut line_start = 0;
        for line_end in 0..cached.pending.len() {
            if cached.pending[line_end] == b'\n' {
                let line = String::from_utf8_lossy(&cached.pending[line_start..line_end]);
                if let Some(quota) = quota_from_line(&line) {
                    cached.quota = Some(quota);
                }
                line_start = line_end + 1;
            }
        }
        if line_start > 0 {
            cached.pending.drain(..line_start);
        }
        let trailing_line = String::from_utf8_lossy(&cached.pending);
        if let Some(quota) = quota_from_line(&trailing_line) {
            cached.quota = Some(quota);
        }
    }

    let current_signature = signature_for(path)?.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("Codex rollout {} disappeared while reading", path.display()),
        )
    })?;
    let stable = &current_signature == signature;
    cached.signature = signature.clone();
    Ok((cached, stable, bytes_read))
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io::Write;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    use chrono::DateTime;
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use tempfile::tempdir;

    use super::{RolloutQuotaIndex, read_rollout_quota};
    use crate::commands::agent::types::Engine;
    use crate::commands::agent::usage::codex::{file_signature, rollout_paths_from};
    use crate::commands::agent::usage::model::{EngineQuota, RateLimitWindow, RateLimits};

    struct RolloutWithQuota {
        codex_home: tempfile::TempDir,
        path: PathBuf,
    }

    #[fixture]
    fn rollout_with_quota() -> RolloutWithQuota {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let path = codex_home
            .path()
            .join("sessions/fixture/rollout-session.jsonl");
        fs::create_dir_all(path.parent().expect("rollout should have a parent"))
            .expect("rollout directory should be created");
        fs::write(&path, quota_record("2026-11-16T12:00:00Z", 22))
            .expect("initial quota should be written");
        RolloutWithQuota { codex_home, path }
    }

    fn quota_record(timestamp: &str, used_percentage: u8) -> String {
        let mut record = format!(
            r#"{{"type":"event_msg","timestamp":"{timestamp}","payload":{{"type":"token_count","rate_limits":{{"primary":{{"used_percent":{used_percentage},"window_minutes":300,"resets_at":1794841200}}}}}}}}"#
        );
        record.push('\n');
        record
    }

    fn expected_quota(used_percentage: f64, timestamp: &str) -> EngineQuota {
        EngineQuota {
            engine: Engine::Codex,
            rate_limits: RateLimits {
                five_hour: Some(RateLimitWindow {
                    used_percentage,
                    resets_at: Some(1794841200),
                    window_seconds: 18000,
                }),
                seven_day: None,
            },
            observed_at: DateTime::parse_from_rfc3339(timestamp)
                .expect("fixture timestamp should parse")
                .to_utc(),
        }
    }

    fn initialized_index(codex_home: &Path) -> RolloutQuotaIndex {
        let index = RolloutQuotaIndex::empty(codex_home);
        index.rescan().expect("index should initialize");
        index
    }

    fn quota_free_record() -> String {
        let mut record = indoc! {r#"
            {"type":"event_msg","timestamp":"2026-11-16T12:30:00Z","payload":{"type":"token_count","info":{"last_token_usage":{"total_tokens":1}}}}
        "#}
        .to_owned();
        record.push('\n');
        record
    }

    #[test]
    fn updates_latest_quota_when_a_rollout_is_created() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let old_path = codex_home.path().join("sessions/fixture/rollout-old.jsonl");
        fs::create_dir_all(old_path.parent().expect("rollout should have a parent"))
            .expect("rollout directory should be created");
        fs::write(&old_path, quota_record("2026-11-16T12:00:00Z", 22))
            .expect("old rollout should be written");
        File::open(&old_path)
            .expect("old rollout should open")
            .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(10))
            .expect("old rollout time should be set");
        let index = initialized_index(codex_home.path());

        let new_path = codex_home.path().join("sessions/fixture/rollout-new.jsonl");
        fs::write(&new_path, quota_record("2026-11-16T13:00:00Z", 100))
            .expect("new rollout should be written");
        File::open(&new_path)
            .expect("new rollout should open")
            .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(20))
            .expect("new rollout time should be set");

        let changed = index
            .apply_paths(std::slice::from_ref(&new_path))
            .expect("new rollout should update the index");

        assert_eq!(
            (
                changed,
                index.latest_quota().expect("quota should be readable")
            ),
            (true, Some(expected_quota(100.0, "2026-11-16T13:00:00Z"))),
        );
    }

    #[rstest]
    fn updates_latest_quota_when_a_rollout_is_appended(rollout_with_quota: RolloutWithQuota) {
        let rollout = rollout_with_quota;
        let index = initialized_index(rollout.codex_home.path());
        let appended = quota_record("2026-11-16T13:00:00Z", 100);
        File::options()
            .append(true)
            .open(&rollout.path)
            .expect("rollout should open for append")
            .write_all(appended.as_bytes())
            .expect("new quota should be appended");

        let changed = index
            .apply_paths(std::slice::from_ref(&rollout.path))
            .expect("appended rollout should update the index");

        assert_eq!(
            (
                changed,
                index.latest_quota().expect("quota should be readable")
            ),
            (true, Some(expected_quota(100.0, "2026-11-16T13:00:00Z"))),
        );
    }

    #[rstest]
    fn append_events_read_only_new_bytes_through_index_updates(
        rollout_with_quota: RolloutWithQuota,
    ) {
        let rollout = rollout_with_quota;
        let quota_free_tail = quota_free_record().repeat(2048);
        File::options()
            .append(true)
            .open(&rollout.path)
            .expect("rollout should open for quota-free append")
            .write_all(quota_free_tail.as_bytes())
            .expect("quota-free tail should be appended");
        let index = initialized_index(rollout.codex_home.path());
        let appended = quota_record("2026-11-16T13:00:00Z", 100);
        File::options()
            .append(true)
            .open(&rollout.path)
            .expect("rollout should open for quota append")
            .write_all(appended.as_bytes())
            .expect("quota record should be appended");

        let mut scans = 0;
        let mut scan_paths = |root: &Path| {
            scans += 1;
            rollout_paths_from(root)
        };
        let mut signature_for = |path: &Path| file_signature(path);
        let mut bytes_read = 0;
        let changed = index
            .apply_paths_with(
                std::slice::from_ref(&rollout.path),
                &mut scan_paths,
                &mut signature_for,
                &mut |count| bytes_read += count,
            )
            .expect("appended rollout should update the index");

        assert_eq!(
            (
                changed,
                scans,
                bytes_read,
                index.latest_quota().expect("quota should be readable"),
            ),
            (
                true,
                0,
                appended.len() as u64,
                Some(expected_quota(100.0, "2026-11-16T13:00:00Z")),
            ),
        );
    }

    #[test]
    fn skips_a_rollout_removed_after_signature_lookup() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let old_path = codex_home.path().join("sessions/fixture/rollout-old.jsonl");
        let latest_path = codex_home
            .path()
            .join("sessions/fixture/rollout-latest.jsonl");
        fs::create_dir_all(old_path.parent().expect("rollout should have a parent"))
            .expect("rollout directory should be created");
        fs::write(&old_path, quota_record("2026-11-16T12:00:00Z", 22))
            .expect("old rollout should be written");
        File::open(&old_path)
            .expect("old rollout should open")
            .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(10))
            .expect("old rollout time should be set");
        fs::write(&latest_path, quota_record("2026-11-16T13:00:00Z", 100))
            .expect("latest rollout should be written");
        File::open(&latest_path)
            .expect("latest rollout should open")
            .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(20))
            .expect("latest rollout time should be set");
        let mut latest_removed = false;
        let index = RolloutQuotaIndex::new_with(codex_home.path(), rollout_paths_from, |path| {
            let signature = file_signature(path)?;
            if path == super::canonicalize_event_path(&latest_path) && !latest_removed {
                fs::remove_file(path).expect("latest rollout should be removed");
                latest_removed = true;
            }
            Ok(signature)
        })
        .expect("index should skip the rollout removed after its signature lookup");

        assert_eq!(
            (
                latest_removed,
                index.latest_quota().expect("quota should be readable"),
            ),
            (true, Some(expected_quota(22.0, "2026-11-16T12:00:00Z")),),
        );
    }

    #[test]
    fn matches_events_when_codex_home_is_a_symlink() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let symlink_parent = tempdir().expect("temporary symlink parent should be created");
        let symlinked_codex_home = symlink_parent.path().join("codex-home");
        let rollout = codex_home
            .path()
            .join("sessions/fixture/rollout-session.jsonl");
        fs::create_dir_all(rollout.parent().expect("rollout should have a parent"))
            .expect("rollout directory should be created");
        fs::write(&rollout, quota_record("2026-11-16T12:00:00Z", 22))
            .expect("rollout quota should be written");
        symlink(codex_home.path(), &symlinked_codex_home)
            .expect("Codex home symlink should be created");
        let index = initialized_index(&symlinked_codex_home);
        let appended = quota_record("2026-11-16T13:00:00Z", 100);
        File::options()
            .append(true)
            .open(&rollout)
            .expect("rollout should open for append")
            .write_all(appended.as_bytes())
            .expect("new quota should be appended");

        let changed = index
            .apply_paths(std::slice::from_ref(&rollout))
            .expect("rollout event should match the canonical Codex home");

        assert_eq!(
            (
                changed,
                index.latest_quota().expect("quota should be readable"),
            ),
            (true, Some(expected_quota(100.0, "2026-11-16T13:00:00Z")),),
        );
    }

    #[derive(Clone, Copy, Debug)]
    enum DirectoryChange {
        Delete,
        Rename,
    }

    #[rstest]
    #[case::deleted(DirectoryChange::Delete)]
    #[case::renamed(DirectoryChange::Rename)]
    fn directory_events_refresh_descendant_rollouts(#[case] change: DirectoryChange) {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let session_directory = codex_home.path().join("sessions/fixture");
        let rollout = session_directory.join("rollout-session.jsonl");
        fs::create_dir_all(&session_directory).expect("session directory should be created");
        fs::write(&rollout, quota_record("2026-11-16T12:00:00Z", 22))
            .expect("rollout quota should be written");
        let index = initialized_index(codex_home.path());
        let renamed_directory = codex_home.path().join("sessions/renamed");
        let changed_paths = match change {
            DirectoryChange::Delete => {
                fs::remove_dir_all(&session_directory)
                    .expect("session directory should be removed");
                vec![session_directory]
            }
            DirectoryChange::Rename => {
                fs::rename(&session_directory, &renamed_directory)
                    .expect("session directory should be renamed");
                vec![session_directory, renamed_directory]
            }
        };

        let changed = index
            .apply_paths(&changed_paths)
            .expect("directory event should refresh descendant rollouts");

        let expected_quota = match change {
            DirectoryChange::Delete => None,
            DirectoryChange::Rename => Some(expected_quota(22.0, "2026-11-16T12:00:00Z")),
        };
        assert_eq!(
            (
                changed,
                index.latest_quota().expect("quota should be readable"),
            ),
            (true, expected_quota),
        );
    }

    #[rstest]
    fn reads_only_appended_bytes_after_a_large_quota_free_tail(
        rollout_with_quota: RolloutWithQuota,
    ) {
        let rollout = rollout_with_quota;
        let quota_free_tail = quota_free_record().repeat(2048);
        File::options()
            .append(true)
            .open(&rollout.path)
            .expect("rollout should open for append")
            .write_all(quota_free_tail.as_bytes())
            .expect("quota-free tail should be appended");
        let initial_signature = file_signature(&rollout.path)
            .expect("rollout signature should be readable")
            .expect("rollout should exist");
        let (cached_read, initial_stable, initial_bytes_read) =
            read_rollout_quota(&rollout.path, &initial_signature, None, &mut file_signature)
                .expect("rollout should be read");
        let appended_quota = quota_record("2026-11-16T13:00:00Z", 100);
        File::options()
            .append(true)
            .open(&rollout.path)
            .expect("rollout should open for quota append")
            .write_all(appended_quota.as_bytes())
            .expect("quota record should be appended");
        let updated_signature = file_signature(&rollout.path)
            .expect("updated signature should be readable")
            .expect("updated rollout should exist");
        let (updated_cache, updated_stable, appended_bytes_read) = read_rollout_quota(
            &rollout.path,
            &updated_signature,
            Some(cached_read),
            &mut file_signature,
        )
        .expect("updated rollout should be read");

        assert_eq!(
            (
                initial_stable,
                initial_bytes_read,
                updated_stable,
                appended_bytes_read,
                updated_cache.quota,
            ),
            (
                true,
                initial_signature.length,
                true,
                appended_quota.len() as u64,
                Some(expected_quota(100.0, "2026-11-16T13:00:00Z")),
            ),
        );
    }

    #[rstest]
    fn watcher_updates_do_not_reread_a_signature_after_an_unstable_read(
        rollout_with_quota: RolloutWithQuota,
    ) {
        let rollout = rollout_with_quota;
        let older_path = rollout
            .codex_home
            .path()
            .join("sessions/fixture/rollout-older.jsonl");
        fs::write(&older_path, quota_record("2026-11-16T11:00:00Z", 8))
            .expect("older rollout should be written");
        File::open(&older_path)
            .expect("older rollout should open")
            .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(10))
            .expect("older rollout time should be set");
        File::open(&rollout.path)
            .expect("latest rollout should open")
            .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(20))
            .expect("latest rollout time should be set");
        let latest_path =
            fs::canonicalize(&rollout.path).expect("latest rollout path should canonicalize");
        let index = initialized_index(rollout.codex_home.path());
        let appended = quota_free_record();
        let mut file = File::options()
            .append(true)
            .open(&rollout.path)
            .expect("rollout should open for append");
        file.write_all(appended.as_bytes())
            .expect("first append should be written");

        let mut latest_signature_calls = 0;
        let mut scans = 0;
        let mut first_bytes_read = 0;
        let mut scan_paths = |root: &Path| {
            scans += 1;
            rollout_paths_from(root)
        };
        let mut signature_for = |path: &Path| {
            if path == latest_path {
                latest_signature_calls += 1;
                if latest_signature_calls == 2 {
                    let mut file = File::options()
                        .append(true)
                        .open(path)
                        .expect("rollout should open for concurrent append");
                    file.write_all(quota_free_record().as_bytes())
                        .expect("concurrent append should be written");
                }
            }
            file_signature(path)
        };
        let first_changed = index
            .apply_paths_with(
                std::slice::from_ref(&rollout.path),
                &mut scan_paths,
                &mut signature_for,
                &mut |count| first_bytes_read += count,
            )
            .expect("rollout event should update the index");
        let mut retry_bytes_read = 0;
        let retry_changed = index
            .apply_paths_with(
                std::slice::from_ref(&older_path),
                &mut scan_paths,
                &mut signature_for,
                &mut |count| retry_bytes_read += count,
            )
            .expect("another rollout event should refresh the active quota");

        assert_eq!(
            (
                first_changed,
                first_bytes_read,
                retry_changed,
                retry_bytes_read,
                scans,
                latest_signature_calls,
                index.latest_quota().expect("quota should be readable"),
            ),
            (
                true,
                appended.len() as u64,
                true,
                0,
                0,
                3,
                Some(expected_quota(22.0, "2026-11-16T12:00:00Z")),
            ),
        );
    }
}
