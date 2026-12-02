use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use crate::commands::agent::usage::codex;
use crate::commands::agent::usage::model::EngineQuota;

pub(super) struct CodexRolloutWatcher {
    watcher: Option<RecommendedWatcher>,
    quota_cache: CodexQuotaCache,
}

impl CodexRolloutWatcher {
    pub(super) fn start_or_warn(codex_home: Option<&Path>) -> Self {
        let Some(codex_home) = codex_home else {
            return Self::without_watcher();
        };

        match Self::start(codex_home) {
            Ok(watcher) => watcher,
            Err(error) => {
                tracing::warn!(%error, "failed to start Codex rollout watcher; usage refreshes will scan rollouts");
                Self::without_watcher()
            }
        }
    }

    fn start(codex_home: &Path) -> notify::Result<Self> {
        let roots = [
            codex_home.join("sessions"),
            codex_home.join("archived_sessions"),
        ];
        if roots.iter().any(|root| !root.is_dir()) {
            // A root created later would be unobserved without registering another watch.
            return Err(notify::Error::generic(
                "not all Codex rollout directories exist yet",
            ));
        }

        let quota_cache = CodexQuotaCache::new();
        let event_dirty = Arc::clone(&quota_cache.dirty);
        let mut watcher = notify::recommended_watcher(move |event| {
            forward_rollout_event(event, &event_dirty);
        })?;
        for root in roots {
            watcher.watch(&root, RecursiveMode::Recursive)?;
        }

        Ok(Self {
            watcher: Some(watcher),
            quota_cache,
        })
    }

    fn without_watcher() -> Self {
        Self {
            watcher: None,
            quota_cache: CodexQuotaCache::new(),
        }
    }

    pub(super) fn read_latest_quota(
        &mut self,
        codex_home: &Path,
    ) -> anyhow::Result<Option<EngineQuota>> {
        self.quota_cache.read_latest_quota(
            self.watcher.is_some(),
            codex_home,
            codex::read_latest_quota_from,
        )
    }

    pub(super) fn mark_dirty(&self) {
        self.quota_cache.mark_dirty();
    }
}

struct CodexQuotaCache {
    dirty: Arc<AtomicBool>,
    cached_quota: Option<EngineQuota>,
}

impl CodexQuotaCache {
    fn new() -> Self {
        Self {
            dirty: Arc::new(AtomicBool::new(true)),
            cached_quota: None,
        }
    }

    fn read_latest_quota(
        &mut self,
        watching: bool,
        codex_home: &Path,
        read: impl FnOnce(&Path) -> anyhow::Result<Option<EngineQuota>>,
    ) -> anyhow::Result<Option<EngineQuota>> {
        if let QuotaReadDecision::Cached(quota) =
            quota_read_decision(watching, &self.dirty, self.cached_quota.clone())
        {
            return Ok(quota);
        }

        match read(codex_home) {
            Ok(quota) => {
                self.cached_quota = quota.clone();
                Ok(quota)
            }
            Err(error) => {
                self.dirty.store(true, Ordering::Release);
                Err(error)
            }
        }
    }

    fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Release);
    }
}

fn should_refresh(watching: bool, dirty: &AtomicBool) -> bool {
    !watching || dirty.swap(false, Ordering::AcqRel)
}

#[derive(Debug, PartialEq)]
enum QuotaReadDecision {
    Refresh,
    Cached(Option<EngineQuota>),
}

fn quota_read_decision(
    watching: bool,
    dirty: &AtomicBool,
    cached_quota: Option<EngineQuota>,
) -> QuotaReadDecision {
    if should_refresh(watching, dirty) {
        QuotaReadDecision::Refresh
    } else {
        QuotaReadDecision::Cached(cached_quota)
    }
}

fn forward_rollout_event(event: notify::Result<notify::Event>, dirty: &AtomicBool) {
    match event {
        Ok(_) => dirty.store(true, Ordering::Release),
        Err(error) => {
            tracing::warn!(%error, "Codex rollout filesystem watcher reported an error");
            dirty.store(true, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};

    use chrono::{TimeZone, Utc};
    use notify::EventKind;
    use rstest::{fixture, rstest};

    use super::{CodexQuotaCache, QuotaReadDecision, forward_rollout_event, quota_read_decision};
    use crate::commands::agent::types::Engine;
    use crate::commands::agent::usage::model::{EngineQuota, RateLimits};

    fn quota_fixture(day: u32) -> EngineQuota {
        EngineQuota {
            engine: Engine::Codex,
            rate_limits: RateLimits::default(),
            observed_at: Utc.with_ymd_and_hms(2020, 1, day, 0, 0, 0).unwrap(),
        }
    }

    #[fixture]
    fn cached_quota() -> EngineQuota {
        quota_fixture(1)
    }

    #[fixture]
    fn refreshed_quota() -> EngineQuota {
        quota_fixture(2)
    }

    #[rstest]
    #[case::initial_scan(true, true, false, true, false)]
    #[case::clean_without_cached_quota(true, false, false, false, false)]
    #[case::clean_with_cached_quota(true, false, true, false, false)]
    #[case::unavailable_watcher(false, false, false, true, false)]
    fn refreshes_only_when_watcher_is_unavailable_or_dirty(
        cached_quota: EngineQuota,
        #[case] watching: bool,
        #[case] initially_dirty: bool,
        #[case] has_cached_quota: bool,
        #[case] expected_refresh: bool,
        #[case] expected_dirty_after_check: bool,
    ) {
        let dirty = AtomicBool::new(initially_dirty);
        let cached_quota = has_cached_quota.then_some(cached_quota);
        let expected_decision = if expected_refresh {
            QuotaReadDecision::Refresh
        } else {
            QuotaReadDecision::Cached(cached_quota.clone())
        };

        assert_eq!(
            (
                quota_read_decision(watching, &dirty, cached_quota),
                dirty.load(Ordering::Acquire),
            ),
            (expected_decision, expected_dirty_after_check),
        );
    }

    #[rstest]
    fn caches_clean_quota_and_refreshes_after_event(
        cached_quota: EngineQuota,
        refreshed_quota: EngineQuota,
    ) {
        let codex_home = Path::new("/fixture-codex-home");
        let read_count = Cell::new(0);
        let mut cache = CodexQuotaCache::new();
        let first = cache
            .read_latest_quota(true, codex_home, |_| {
                read_count.set(read_count.get() + 1);
                Ok(Some(cached_quota.clone()))
            })
            .expect("initial quota should be read");
        let unchanged = cache
            .read_latest_quota(true, codex_home, |_| {
                read_count.set(read_count.get() + 1);
                Ok(Some(refreshed_quota.clone()))
            })
            .expect("cached quota should be returned");
        forward_rollout_event(Ok(notify::Event::new(EventKind::Any)), &cache.dirty);
        let updated = cache
            .read_latest_quota(true, codex_home, |_| {
                read_count.set(read_count.get() + 1);
                Ok(Some(refreshed_quota.clone()))
            })
            .expect("updated quota should be read");

        assert_eq!(
            ([first, unchanged, updated], read_count.get()),
            (
                [
                    Some(cached_quota.clone()),
                    Some(cached_quota),
                    Some(refreshed_quota),
                ],
                2,
            ),
        );
    }

    #[rstest]
    #[case::filesystem_event(Ok(notify::Event::new(EventKind::Any)))]
    #[case::watcher_error(Err(notify::Error::generic("fixture watcher error")))]
    fn filesystem_events_and_errors_mark_rollouts_dirty(
        #[case] event: notify::Result<notify::Event>,
    ) {
        let dirty = AtomicBool::new(false);

        forward_rollout_event(event, &dirty);

        assert_eq!(
            (
                dirty.load(Ordering::Acquire),
                quota_read_decision(true, &dirty, None),
                dirty.load(Ordering::Acquire),
            ),
            (true, QuotaReadDecision::Refresh, false),
        );
    }
}
