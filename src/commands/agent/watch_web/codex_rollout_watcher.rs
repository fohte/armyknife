use std::path::Path;

use notify::{RecursiveMode, Watcher};
use tokio::sync::broadcast;

use crate::commands::agent::usage::codex::RolloutQuotaIndex;

pub(super) struct CodexRolloutWatcher {
    _watcher: notify::RecommendedWatcher,
    index: RolloutQuotaIndex,
    events: broadcast::Sender<()>,
}

impl CodexRolloutWatcher {
    pub(super) fn start(codex_home: &Path) -> notify::Result<Self> {
        let index = RolloutQuotaIndex::empty(codex_home);
        let (events, _) = broadcast::channel(64);
        let event_index = index.clone();
        let event_sender = events.clone();
        let mut watcher = notify::recommended_watcher(
            move |event: notify::Result<notify::Event>| match event {
                Ok(event) if event.need_rescan() => {
                    if let Err(error) = event_index.rescan() {
                        tracing::warn!(%error, "failed to rescan Codex rollouts after a watcher rescan event");
                    }
                    let _ = event_sender.send(());
                }
                Ok(event) => match event_index.apply_paths(&event.paths) {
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
                    if let Err(rescan_error) = event_index.rescan() {
                        tracing::warn!(%rescan_error, "failed to rescan Codex rollouts after a watcher error");
                    }
                    let _ = event_sender.send(());
                }
            },
        )?;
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
