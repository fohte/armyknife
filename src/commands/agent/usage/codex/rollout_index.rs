use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow};

use super::{FileSignature, file_signature, read_latest_quota_from_transcript, rollout_paths_from};
use crate::commands::agent::usage::model::EngineQuota;

type RolloutKey = (Reverse<std::time::SystemTime>, PathBuf);

#[derive(Clone)]
pub(crate) struct RolloutQuotaIndex {
    inner: Arc<Mutex<RolloutQuotaIndexInner>>,
}

struct RolloutQuotaIndexInner {
    codex_home: PathBuf,
    rollouts: BTreeMap<RolloutKey, IndexedRollout>,
    keys_by_path: HashMap<PathBuf, RolloutKey>,
    latest_quota: Option<EngineQuota>,
}

struct IndexedRollout {
    signature: FileSignature,
    quota: Option<EngineQuota>,
    quota_loaded: bool,
}

impl RolloutQuotaIndex {
    pub(crate) fn empty(codex_home: &Path) -> Self {
        Self {
            inner: Arc::new(Mutex::new(RolloutQuotaIndexInner {
                codex_home: codex_home.to_path_buf(),
                rollouts: BTreeMap::new(),
                keys_by_path: HashMap::new(),
                latest_quota: None,
            })),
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
            .rescan_with(scan_paths, signature_for)?;
        Ok(index)
    }

    pub(crate) fn latest_quota(&self) -> Result<Option<EngineQuota>> {
        self.inner
            .lock()
            .map(|index| index.latest_quota.clone())
            .map_err(|_| anyhow!("Codex rollout index lock is poisoned"))
    }

    pub(crate) fn apply_paths(&self, paths: &[PathBuf]) -> Result<bool> {
        let mut index = self
            .inner
            .lock()
            .map_err(|_| anyhow!("Codex rollout index lock is poisoned"))?;
        let relevant_paths = paths
            .iter()
            .filter(|path| index.is_rollout_path(path))
            .collect::<HashSet<_>>();
        if relevant_paths.is_empty() {
            return Ok(false);
        }

        for path in relevant_paths {
            index.update_path(path)?;
        }
        index.refresh_latest_quota()?;
        Ok(true)
    }

    pub(crate) fn rescan(&self) -> Result<()> {
        let mut index = self
            .inner
            .lock()
            .map_err(|_| anyhow!("Codex rollout index lock is poisoned"))?;
        index.rescan_with(rollout_paths_from, file_signature)
    }
}

impl RolloutQuotaIndexInner {
    fn rescan_with(
        &mut self,
        mut scan_paths: impl FnMut(&Path) -> Result<Vec<PathBuf>>,
        mut signature_for: impl FnMut(&Path) -> Result<Option<FileSignature>>,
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
        self.refresh_latest_quota_with(&mut signature_for)
    }

    fn is_rollout_path(&self, path: &Path) -> bool {
        let sessions = self.codex_home.join("sessions");
        let archived_sessions = self.codex_home.join("archived_sessions");
        (path.starts_with(sessions) || path.starts_with(archived_sessions))
            && path
                .extension()
                .is_some_and(|extension| extension == "jsonl")
            && path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("rollout-"))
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

    fn update_path(&mut self, path: &Path) -> Result<()> {
        self.update_path_with(path, &mut file_signature)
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
            self.remove_path(path);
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
        } else {
            self.remove_path(path);
        }
        Ok(())
    }

    fn remove_path(&mut self, path: &Path) {
        if let Some(key) = self.keys_by_path.remove(path) {
            self.rollouts.remove(&key);
        }
    }

    fn refresh_latest_quota(&mut self) -> Result<()> {
        self.refresh_latest_quota_with(&mut file_signature)
    }

    fn refresh_latest_quota_with(
        &mut self,
        signature_for: &mut impl FnMut(&Path) -> Result<Option<FileSignature>>,
    ) -> Result<()> {
        self.latest_quota = None;
        for (key, rollout) in &mut self.rollouts {
            if !rollout.quota_loaded {
                let path = &key.1;
                let quota = read_latest_quota_from_transcript(path).with_context(|| {
                    format!("reading quota from Codex rollout {}", path.display())
                })?;
                if signature_for(path)?.as_ref() == Some(&rollout.signature) {
                    rollout.quota = quota;
                    rollout.quota_loaded = true;
                }
            }
            if let Some(quota) = &rollout.quota {
                self.latest_quota = Some(quota.clone());
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io::Write;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::SystemTime;

    use chrono::DateTime;
    use tempfile::tempdir;

    use super::RolloutQuotaIndex;
    use crate::commands::agent::types::Engine;
    use crate::commands::agent::usage::codex::{file_signature, rollout_paths_from};
    use crate::commands::agent::usage::model::{EngineQuota, RateLimitWindow, RateLimits};

    fn quota_record(timestamp: &str, used_percentage: u8) -> String {
        let record = format!(
            r#"{{"type":"event_msg","timestamp":"{timestamp}","payload":{{"type":"token_count","rate_limits":{{"primary":{{"used_percent":{used_percentage},"window_minutes":300,"resets_at":1794841200}}}}}}}}"#
        );
        format!("{record}\n")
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

    #[test]
    fn updates_latest_quota_when_a_rollout_is_appended() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let rollout = codex_home
            .path()
            .join("sessions/fixture/rollout-session.jsonl");
        fs::create_dir_all(rollout.parent().expect("rollout should have a parent"))
            .expect("rollout directory should be created");
        fs::write(&rollout, quota_record("2026-11-16T12:00:00Z", 22))
            .expect("initial quota should be written");
        let index = initialized_index(codex_home.path());
        let appended = quota_record("2026-11-16T13:00:00Z", 100);
        File::options()
            .append(true)
            .open(&rollout)
            .expect("rollout should open for append")
            .write_all(appended.as_bytes())
            .expect("new quota should be appended");

        let changed = index
            .apply_paths(std::slice::from_ref(&rollout))
            .expect("appended rollout should update the index");

        assert_eq!(
            (
                changed,
                index.latest_quota().expect("quota should be readable")
            ),
            (true, Some(expected_quota(100.0, "2026-11-16T13:00:00Z"))),
        );
    }

    #[test]
    fn unchanged_refreshes_do_not_scan_directories_or_stat_rollouts() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let rollout = codex_home
            .path()
            .join("sessions/fixture/rollout-session.jsonl");
        fs::create_dir_all(rollout.parent().expect("rollout should have a parent"))
            .expect("rollout directory should be created");
        fs::write(&rollout, quota_record("2026-11-16T12:00:00Z", 22))
            .expect("rollout should be written");
        let scans = Arc::new(AtomicUsize::new(0));
        let stats = Arc::new(AtomicUsize::new(0));
        let scan_counter = Arc::clone(&scans);
        let stat_counter = Arc::clone(&stats);
        let index = RolloutQuotaIndex::new_with(
            codex_home.path(),
            move |root| {
                scan_counter.fetch_add(1, Ordering::SeqCst);
                rollout_paths_from(root)
            },
            move |path| {
                stat_counter.fetch_add(1, Ordering::SeqCst);
                file_signature(path)
            },
        )
        .expect("index should initialize");
        let counts_after_initial_scan =
            (scans.load(Ordering::SeqCst), stats.load(Ordering::SeqCst));

        let first = index.latest_quota().expect("first refresh should succeed");
        let second = index.latest_quota().expect("second refresh should succeed");

        assert_eq!(
            (
                first,
                second,
                counts_after_initial_scan,
                (scans.load(Ordering::SeqCst), stats.load(Ordering::SeqCst),)
            ),
            (
                Some(expected_quota(22.0, "2026-11-16T12:00:00Z")),
                Some(expected_quota(22.0, "2026-11-16T12:00:00Z")),
                (2, 2),
                (2, 2),
            ),
        );
    }
}
