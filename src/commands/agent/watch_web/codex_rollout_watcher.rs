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
        ];
        if roots.iter().any(|root| !root.is_dir()) {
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
            _watcher: Some(watcher),
            dirty,
            cached_quota: None,
        })
    }

    pub(super) fn without_watcher() -> Self {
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
    use std::fs;

    use chrono::{TimeZone, Utc};
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use tempfile::{TempDir, tempdir};

    use super::CodexRolloutWatcher;
    use crate::commands::agent::types::Engine;
    use crate::commands::agent::usage::model::{EngineQuota, RateLimitWindow, RateLimits};

    #[fixture]
    fn codex_home() -> TempDir {
        tempdir().expect("Codex home fixture should be created")
    }

    fn expected_quota(
        used_percentage: f64,
        observed_at: (i32, u32, u32, u32, u32, u32),
        resets_at: i64,
    ) -> Option<EngineQuota> {
        Some(EngineQuota {
            engine: Engine::Codex,
            rate_limits: RateLimits {
                five_hour: Some(RateLimitWindow {
                    used_percentage,
                    resets_at: Some(resets_at),
                    window_seconds: 18_000,
                }),
                seven_day: None,
            },
            observed_at: Utc
                .with_ymd_and_hms(
                    observed_at.0,
                    observed_at.1,
                    observed_at.2,
                    observed_at.3,
                    observed_at.4,
                    observed_at.5,
                )
                .unwrap(),
        })
    }

    #[rstest]
    fn refreshes_cached_quota_after_a_rollout_update(codex_home: TempDir) {
        let sessions = codex_home.path().join("sessions");
        let archived_sessions = codex_home.path().join("archived_sessions");
        fs::create_dir_all(&sessions).expect("sessions root should be created");
        fs::create_dir_all(&archived_sessions).expect("archived sessions root should be created");
        let rollout = sessions.join("rollout-delta.jsonl");
        fs::write(
            &rollout,
            indoc! {r#"
                {"type":"event_msg","timestamp":"2020-01-01T00:00:00Z","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":22,"window_minutes":300,"resets_at":1577840400}}}}
            "#},
        )
        .expect("initial rollout should be written");
        let mut watcher = CodexRolloutWatcher::start_or_warn(Some(codex_home.path()));
        let first = watcher
            .read_latest_quota(codex_home.path())
            .expect("initial quota should be read");
        let unchanged = watcher
            .read_latest_quota(codex_home.path())
            .expect("cached quota should be returned");
        fs::write(
            &rollout,
            indoc! {r#"
                {"type":"event_msg","timestamp":"2020-01-01T01:00:00Z","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":100,"window_minutes":300,"resets_at":1577844000}}}}
            "#},
        )
        .expect("updated rollout should be written");
        watcher.mark_dirty();

        let updated = watcher
            .read_latest_quota(codex_home.path())
            .expect("updated quota should be read");

        assert_eq!(
            [first, unchanged, updated],
            [
                expected_quota(22.0, (2020, 1, 1, 0, 0, 0), 1_577_840_400),
                expected_quota(22.0, (2020, 1, 1, 0, 0, 0), 1_577_840_400),
                expected_quota(100.0, (2020, 1, 1, 1, 0, 0), 1_577_844_000),
            ],
        );
    }

    #[rstest]
    fn rescans_when_a_rollout_root_is_missing_at_startup(codex_home: TempDir) {
        let sessions = codex_home.path().join("sessions");
        fs::create_dir_all(&sessions).expect("sessions root should be created");
        let mut watcher = CodexRolloutWatcher::start_or_warn(Some(codex_home.path()));
        let before_archive_exists = watcher
            .read_latest_quota(codex_home.path())
            .expect("initial quota scan should succeed");

        let archived_sessions = codex_home.path().join("archived_sessions");
        fs::create_dir_all(&archived_sessions).expect("archived sessions root should be created");
        fs::write(
            archived_sessions.join("rollout-archive.jsonl"),
            indoc! {r#"
                {"type":"event_msg","timestamp":"2020-01-01T02:00:00Z","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":45,"window_minutes":300,"resets_at":1577847600}}}}
            "#},
        )
        .expect("archived rollout should be written");
        let after_archive_exists = watcher
            .read_latest_quota(codex_home.path())
            .expect("quota scan should include the new archive root");

        assert_eq!(
            [before_archive_exists, after_archive_exists],
            [
                None,
                expected_quota(45.0, (2020, 1, 1, 2, 0, 0), 1_577_847_600),
            ],
        );
    }
}
