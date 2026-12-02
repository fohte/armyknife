use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use notify::RecommendedWatcher;

#[cfg(not(test))]
use notify::{RecursiveMode, Watcher};

use crate::commands::agent::usage::codex;
use crate::commands::agent::usage::model::EngineQuota;

pub(super) struct CodexRolloutWatcher {
    watcher: Option<RecommendedWatcher>,
    dirty: Arc<AtomicBool>,
    cached_quota: Option<EngineQuota>,
}

impl CodexRolloutWatcher {
    pub(super) fn start_or_warn(codex_home: Option<&Path>) -> Self {
        #[cfg(test)]
        {
            let _ = codex_home;
            Self::without_watcher()
        }

        #[cfg(not(test))]
        {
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
    }

    #[cfg(not(test))]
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

        let dirty = Arc::new(AtomicBool::new(true));
        let event_dirty = Arc::clone(&dirty);
        let mut watcher = notify::recommended_watcher(move |event| {
            forward_rollout_event(event, &event_dirty);
        })?;
        for root in roots {
            watcher.watch(&root, RecursiveMode::Recursive)?;
        }

        Ok(Self {
            watcher: Some(watcher),
            dirty,
            cached_quota: None,
        })
    }

    fn without_watcher() -> Self {
        Self {
            watcher: None,
            dirty: Arc::new(AtomicBool::new(true)),
            cached_quota: None,
        }
    }

    pub(super) fn read_latest_quota(
        &mut self,
        codex_home: &Path,
    ) -> anyhow::Result<Option<EngineQuota>> {
        let watching = self.watcher.is_some();
        if let QuotaReadDecision::Cached(quota) =
            quota_read_decision(watching, &self.dirty, self.cached_quota.clone())
        {
            return Ok(quota);
        }

        match codex::read_latest_quota_from(codex_home) {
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

    pub(super) fn mark_dirty(&self) {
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
    use std::sync::atomic::{AtomicBool, Ordering};

    use chrono::{TimeZone, Utc};
    use notify::EventKind;
    use rstest::rstest;

    use super::{QuotaReadDecision, forward_rollout_event, quota_read_decision};
    use crate::commands::agent::types::Engine;
    use crate::commands::agent::usage::model::{EngineQuota, RateLimits};

    fn quota_fixture() -> EngineQuota {
        EngineQuota {
            engine: Engine::Codex,
            rate_limits: RateLimits::default(),
            observed_at: Utc.with_ymd_and_hms(2020, 1, 1, 0, 0, 0).unwrap(),
        }
    }

    #[rstest]
    #[case::initial_scan(true, true, QuotaReadDecision::Refresh, false)]
    #[case::clean_without_cached_quota(true, false, QuotaReadDecision::Cached(None), false)]
    #[case::unavailable_watcher(false, false, QuotaReadDecision::Refresh, false)]
    fn refreshes_only_when_watcher_is_unavailable_or_dirty(
        #[case] watching: bool,
        #[case] initially_dirty: bool,
        #[case] expected_decision: QuotaReadDecision,
        #[case] expected_dirty_after_check: bool,
    ) {
        let dirty = AtomicBool::new(initially_dirty);

        assert_eq!(
            (
                quota_read_decision(watching, &dirty, None),
                dirty.load(Ordering::Acquire),
            ),
            (expected_decision, expected_dirty_after_check),
        );
    }

    #[test]
    fn returns_cached_quota_when_watcher_is_clean() {
        let dirty = AtomicBool::new(false);
        let cached_quota = quota_fixture();

        assert_eq!(
            quota_read_decision(true, &dirty, Some(cached_quota.clone())),
            QuotaReadDecision::Cached(Some(cached_quota)),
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
