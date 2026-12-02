use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use crate::commands::agent::usage::codex;
use crate::commands::agent::usage::model::EngineQuota;

pub(super) struct CodexRolloutWatcher {
    _watcher: Option<RecommendedWatcher>,
    dirty: Arc<AtomicBool>,
    cached_quota: Option<Option<EngineQuota>>,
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
        ]
        .into_iter()
        .filter(|root| root.is_dir())
        .collect::<Vec<_>>();
        if roots.is_empty() {
            return Err(notify::Error::generic(
                "no Codex rollout directories exist yet",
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
            _watcher: Some(watcher),
            dirty,
            cached_quota: None,
        })
    }

    fn without_watcher() -> Self {
        Self {
            _watcher: None,
            dirty: Arc::new(AtomicBool::new(true)),
            cached_quota: None,
        }
    }

    pub(super) fn read_latest_quota(
        &mut self,
        codex_home: &Path,
    ) -> anyhow::Result<Option<EngineQuota>> {
        let watching = self._watcher.is_some();
        if !should_refresh(watching, &self.dirty) {
            return Ok(self.cached_quota.clone().flatten());
        }

        match codex::read_latest_quota_from(codex_home) {
            Ok(quota) => {
                self.cached_quota = Some(quota.clone());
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
    use std::sync::atomic::AtomicBool;

    use notify::EventKind;
    use rstest::rstest;

    use super::{forward_rollout_event, should_refresh};

    #[rstest]
    #[case::initial_scan(true, true, true, false)]
    #[case::clean_watcher(true, false, false, false)]
    #[case::unavailable_watcher(false, false, true, false)]
    fn refreshes_only_when_watcher_is_unavailable_or_dirty(
        #[case] watching: bool,
        #[case] initially_dirty: bool,
        #[case] expected_refresh: bool,
        #[case] expected_dirty_after_check: bool,
    ) {
        let dirty = AtomicBool::new(initially_dirty);

        assert_eq!(
            (
                should_refresh(watching, &dirty),
                dirty.load(std::sync::atomic::Ordering::Acquire),
            ),
            (expected_refresh, expected_dirty_after_check),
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

        let expected_dirty = true;
        assert_eq!(
            dirty.load(std::sync::atomic::Ordering::Acquire),
            expected_dirty,
        );
    }
}
