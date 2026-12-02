use std::path::Path;

use notify::{RecursiveMode, Watcher};
use tokio::sync::broadcast;

use crate::commands::agent::usage::codex::RolloutQuotaIndex;

pub(super) struct CodexRolloutWatcher {
    _watcher: notify::RecommendedWatcher,
    index: RolloutQuotaIndex,
    events: broadcast::Sender<()>,
}

fn forward_rollout_event(
    event: notify::Result<notify::Event>,
    index: &RolloutQuotaIndex,
    event_sender: &broadcast::Sender<()>,
) {
    match event {
        Ok(event) if event.need_rescan() => {
            if let Err(error) = index.rescan() {
                tracing::warn!(%error, "failed to rescan Codex rollouts after a watcher rescan event");
            }
            let _ = event_sender.send(());
        }
        Ok(event) => match index.apply_paths(&event.paths) {
            Ok(true) => {
                let _ = event_sender.send(());
            }
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(%error, "failed to update Codex rollout index");
                let _ = event_sender.send(());
            }
        },
        Err(error) => {
            tracing::warn!(%error, "Codex rollout filesystem watcher reported an error");
            if let Err(rescan_error) = index.rescan() {
                tracing::warn!(%rescan_error, "failed to rescan Codex rollouts after a watcher error");
            }
            let _ = event_sender.send(());
        }
    }
}

impl CodexRolloutWatcher {
    pub(super) fn start(codex_home: &Path) -> notify::Result<Self> {
        let index = RolloutQuotaIndex::empty(codex_home);
        let (events, _) = broadcast::channel(64);
        let event_index = index.clone();
        let event_sender = events.clone();
        let mut watcher = notify::recommended_watcher(move |event| {
            forward_rollout_event(event, &event_index, &event_sender);
        })?;
        watcher.watch(codex_home, RecursiveMode::Recursive)?;
        index
            .rescan()
            .map_err(|error| notify::Error::generic(&error.to_string()))?;

        Ok(Self {
            _watcher: watcher,
            index,
            events,
        })
    }

    pub(super) fn start_or_warn(codex_home: Option<&Path>) -> Option<Self> {
        let codex_home = codex_home?;
        match Self::start(codex_home) {
            Ok(watcher) => Some(watcher),
            Err(error) => {
                tracing::warn!(%error, "failed to start Codex rollout watcher; usage refreshes will scan rollout files");
                None
            }
        }
    }

    pub(super) fn index(&self) -> RolloutQuotaIndex {
        self.index.clone()
    }

    pub(super) fn subscribe(&self) -> broadcast::Receiver<()> {
        self.events.subscribe()
    }

    pub(super) fn subscribe_or_closed(watcher: Option<&Self>) -> broadcast::Receiver<()> {
        watcher.map(Self::subscribe).unwrap_or_else(|| {
            let (sender, receiver) = broadcast::channel(1);
            drop(sender);
            receiver
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use chrono::DateTime;
    use notify::event::CreateKind;
    use notify::{Event, EventKind};
    use tempfile::tempdir;
    use tokio::sync::broadcast;

    use super::forward_rollout_event;
    use crate::commands::agent::types::Engine;
    use crate::commands::agent::usage::codex::RolloutQuotaIndex;
    use crate::commands::agent::usage::model::{EngineQuota, RateLimitWindow, RateLimits};

    #[test]
    fn rollout_file_events_update_the_index_and_notify_usage_refreshes() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let rollout = codex_home
            .path()
            .join("sessions/fixture/rollout-session.jsonl");
        fs::create_dir_all(rollout.parent().expect("rollout should have a parent"))
            .expect("rollout directory should be created");
        let index = RolloutQuotaIndex::empty(codex_home.path());
        index.rescan().expect("empty index should initialize");
        fs::write(
            &rollout,
            r#"{"type":"event_msg","timestamp":"2026-11-16T12:00:00Z","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":22,"window_minutes":300,"resets_at":1794841200}}}}"#,
        )
        .expect("rollout quota should be written");
        let (event_sender, mut event_receiver) = broadcast::channel(1);

        forward_rollout_event(
            Ok(Event::new(EventKind::Create(CreateKind::File)).add_path(rollout)),
            &index,
            &event_sender,
        );

        assert_eq!(
            (
                index.latest_quota().expect("quota should be readable"),
                event_receiver.try_recv(),
            ),
            (
                Some(EngineQuota {
                    engine: Engine::Codex,
                    rate_limits: RateLimits {
                        five_hour: Some(RateLimitWindow {
                            used_percentage: 22.0,
                            resets_at: Some(1794841200),
                            window_seconds: 18_000,
                        }),
                        seven_day: None,
                    },
                    observed_at: DateTime::parse_from_rfc3339("2026-11-16T12:00:00Z")
                        .expect("fixture timestamp should parse")
                        .to_utc(),
                }),
                Ok(()),
            ),
        );
    }
}
