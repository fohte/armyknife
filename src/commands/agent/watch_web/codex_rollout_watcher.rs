use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use notify::{EventKind, RecursiveMode, Watcher};
use tokio::sync::broadcast;

use crate::commands::agent::usage::codex::RolloutQuotaIndex;

type RolloutWatchers = Arc<Mutex<HashMap<PathBuf, notify::RecommendedWatcher>>>;

const ROLLOUT_ROOT_NAMES: [&str; 2] = ["sessions", "archived_sessions"];

pub(super) struct CodexRolloutWatcher {
    _codex_home_watcher: notify::RecommendedWatcher,
    _rollout_watchers: RolloutWatchers,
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

fn spawn_index_rescan(
    runtime: &tokio::runtime::Handle,
    index: &RolloutQuotaIndex,
    event_sender: &broadcast::Sender<()>,
    codex_home: &Path,
    rollout_watchers: &RolloutWatchers,
) {
    let rollout_watchers = Arc::clone(rollout_watchers);
    spawn_index_rescan_with(
        runtime,
        index,
        event_sender,
        codex_home,
        move |index, codex_home| match rollout_watchers.lock() {
            Ok(watchers) => {
                set_watcher_availability_from_registered_roots(index, codex_home, |root| {
                    watchers.contains_key(root)
                })
            }
            Err(_) => index.set_watcher_available(false),
        },
    );
}

fn spawn_index_rescan_with(
    runtime: &tokio::runtime::Handle,
    index: &RolloutQuotaIndex,
    event_sender: &broadcast::Sender<()>,
    codex_home: &Path,
    update_watcher_availability: impl FnOnce(&RolloutQuotaIndex, &Path) + Send + 'static,
) {
    let index = index.clone();
    let event_sender = event_sender.clone();
    let codex_home = codex_home.to_path_buf();
    drop(runtime.spawn_blocking(move || {
        match index.rescan() {
            Ok(()) => update_watcher_availability(&index, &codex_home),
            Err(error) => {
                index.set_watcher_available(false);
                tracing::warn!(%error, "failed to rescan Codex rollouts after rollout roots changed");
            }
        }
        let _ = event_sender.send(());
    }));
}

fn create_rollout_watcher(
    index: &RolloutQuotaIndex,
    event_sender: &broadcast::Sender<()>,
) -> notify::Result<notify::RecommendedWatcher> {
    let index = index.clone();
    let event_sender = event_sender.clone();
    notify::recommended_watcher(move |event| {
        forward_rollout_event(event, &index, &event_sender);
    })
}

fn forward_codex_home_event(
    event: notify::Result<notify::Event>,
    codex_home: &Path,
    index: &RolloutQuotaIndex,
    event_sender: &broadcast::Sender<()>,
    runtime: &tokio::runtime::Handle,
    rollout_watchers: &RolloutWatchers,
) {
    let mut watchers = match rollout_watchers.lock() {
        Ok(watchers) => watchers,
        Err(_) => {
            index.set_watcher_available(false);
            tracing::warn!("failed to update Codex rollout root watches: watcher lock is poisoned");
            forward_rollout_event(event, index, event_sender);
            return;
        }
    };
    let mut registered_roots = watchers.keys().cloned().collect::<HashSet<_>>();
    forward_codex_home_event_with(
        event,
        codex_home,
        index,
        event_sender,
        &mut registered_roots,
        |path, mode| match mode {
            Some(mode) => {
                let mut watcher = create_rollout_watcher(index, event_sender)?;
                watcher.watch(path, mode)?;
                watchers.insert(path.to_path_buf(), watcher);
                Ok(())
            }
            None => {
                watchers.remove(path);
                Ok(())
            }
        },
        || spawn_index_rescan(runtime, index, event_sender, codex_home, rollout_watchers),
    );
}

fn forward_codex_home_event_with(
    event: notify::Result<notify::Event>,
    codex_home: &Path,
    index: &RolloutQuotaIndex,
    event_sender: &broadcast::Sender<()>,
    registered_roots: &mut HashSet<PathBuf>,
    update_watch: impl FnMut(&Path, Option<RecursiveMode>) -> notify::Result<()>,
    schedule_rescan: impl FnOnce(),
) {
    let reconcile_roots = match &event {
        Ok(event) => event.need_rescan(),
        Err(_) => true,
    };
    let root_event = if reconcile_roots {
        None
    } else {
        event.as_ref().ok()
    };
    let root_update =
        update_rollout_root_registrations(codex_home, root_event, registered_roots, update_watch);

    match root_update {
        Ok(true) => {
            index.set_watcher_available(false);
            schedule_rescan();
            return;
        }
        Ok(false) => {}
        Err(error) => {
            index.set_watcher_available(false);
            tracing::warn!(%error, "failed to update Codex rollout root watches");
        }
    }

    forward_rollout_event(event, index, event_sender);
}

impl CodexRolloutWatcher {
    pub(super) async fn start(codex_home: &Path) -> notify::Result<Self> {
        let codex_home = canonical_codex_home(codex_home)?;
        let index = RolloutQuotaIndex::empty(&codex_home);
        let (events, _) = broadcast::channel(64);
        let rollout_watchers = Arc::new(Mutex::new(HashMap::new()));
        let runtime = tokio::runtime::Handle::current();
        let mut codex_home_watcher = None;
        {
            let mut initially_registered_watchers = rollout_watchers
                .lock()
                .map_err(|_| notify::Error::generic("Codex rollout watcher lock is poisoned"))?;
            register_rollout_watch_roots(&codex_home, |path, mode| match mode {
                RecursiveMode::NonRecursive => {
                    let event_index = index.clone();
                    let event_sender = events.clone();
                    let event_codex_home = codex_home.clone();
                    let event_runtime = runtime.clone();
                    let event_rollout_watchers = Arc::clone(&rollout_watchers);
                    let mut watcher = notify::recommended_watcher(move |event| {
                        forward_codex_home_event(
                            event,
                            &event_codex_home,
                            &event_index,
                            &event_sender,
                            &event_runtime,
                            &event_rollout_watchers,
                        );
                    })?;
                    watcher.watch(path, mode)?;
                    codex_home_watcher = Some(watcher);
                    Ok(())
                }
                RecursiveMode::Recursive => {
                    let mut watcher = create_rollout_watcher(&index, &events)?;
                    watcher.watch(path, mode)?;
                    initially_registered_watchers.insert(path.to_path_buf(), watcher);
                    Ok(())
                }
            })?;
        }

        let index_for_rescan = index.clone();
        tokio::task::spawn_blocking(move || index_for_rescan.rescan())
            .await
            .map_err(|error| {
                notify::Error::generic(&format!("initial Codex rollout scan task failed: {error}"))
            })?
            .map_err(|error| notify::Error::generic(&error.to_string()))?;

        let codex_home_watcher = codex_home_watcher
            .ok_or_else(|| notify::Error::generic("Codex home watcher was not registered"))?;
        Ok(Self {
            _codex_home_watcher: codex_home_watcher,
            _rollout_watchers: rollout_watchers,
            index,
            events,
        })
    }

    pub(super) async fn start_or_warn(codex_home: Option<&Path>) -> Option<Self> {
        let codex_home = codex_home?;
        match Self::start(codex_home).await {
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

fn canonical_codex_home(codex_home: &Path) -> notify::Result<PathBuf> {
    std::fs::canonicalize(codex_home)
        .map_err(|error| notify::Error::generic(&format!("canonicalizing Codex home: {error}")))
}

fn set_watcher_availability_from_registered_roots(
    index: &RolloutQuotaIndex,
    codex_home: &Path,
    mut is_watched: impl FnMut(&Path) -> bool,
) {
    index.set_watcher_available(
        rollout_root_paths(codex_home).all(|root| !root.is_dir() || is_watched(&root)),
    );
}

fn rollout_root_paths(codex_home: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    ROLLOUT_ROOT_NAMES
        .iter()
        .map(|directory| codex_home.join(directory))
}

fn register_rollout_watch_roots(
    codex_home: &Path,
    mut watch: impl FnMut(&Path, RecursiveMode) -> notify::Result<()>,
) -> notify::Result<()> {
    watch(codex_home, RecursiveMode::NonRecursive)?;
    for path in rollout_root_paths(codex_home) {
        if path.is_dir() {
            watch(&path, RecursiveMode::Recursive)?;
        }
    }
    Ok(())
}

fn update_rollout_root_registrations(
    codex_home: &Path,
    event: Option<&notify::Event>,
    registered_roots: &mut HashSet<PathBuf>,
    mut update_watch: impl FnMut(&Path, Option<RecursiveMode>) -> notify::Result<()>,
) -> notify::Result<bool> {
    let rollout_roots = rollout_root_paths(codex_home).collect::<HashSet<_>>();
    let paths = match event {
        Some(event) => event
            .paths
            .iter()
            .filter(|path| rollout_roots.contains(*path))
            .cloned()
            .collect::<HashSet<_>>(),
        None => rollout_roots,
    };
    let is_remove_event = event.is_some_and(|event| matches!(&event.kind, EventKind::Remove(_)));
    let mut changed = false;
    for path in paths {
        if is_remove_event && registered_roots.contains(&path) {
            update_watch(&path, None)?;
            registered_roots.remove(&path);
            changed = true;
        } else if path.is_dir() {
            if !registered_roots.contains(&path) {
                update_watch(&path, Some(RecursiveMode::Recursive))?;
                registered_roots.insert(path);
                changed = true;
            }
        } else if registered_roots.contains(&path) {
            update_watch(&path, None)?;
            registered_roots.remove(&path);
            changed = true;
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    use chrono::DateTime;
    use notify::event::{CreateKind, RemoveKind};
    use notify::{Event, EventKind, RecursiveMode};
    use tempfile::tempdir;
    use tokio::sync::broadcast;

    use super::{
        canonical_codex_home, forward_codex_home_event_with, forward_rollout_event,
        register_rollout_watch_roots, set_watcher_availability_from_registered_roots,
        spawn_index_rescan_with, update_rollout_root_registrations,
    };
    use crate::commands::agent::types::Engine;
    use crate::commands::agent::usage::codex::RolloutQuotaIndex;
    use crate::commands::agent::usage::model::{EngineQuota, RateLimitWindow, RateLimits};

    #[test]
    fn canonicalizes_a_symlinked_codex_home() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let symlink_parent = tempdir().expect("temporary symlink parent should be created");
        let symlinked_codex_home = symlink_parent.path().join("codex-home");
        symlink(codex_home.path(), &symlinked_codex_home)
            .expect("Codex home symlink should be created");

        assert_eq!(
            canonical_codex_home(&symlinked_codex_home)
                .expect("symlinked Codex home should canonicalize"),
            canonical_codex_home(codex_home.path()).expect("real Codex home should canonicalize"),
        );
    }

    #[test]
    fn watches_codex_home_non_recursively_and_rollout_roots_recursively() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        fs::create_dir_all(codex_home.path().join("sessions"))
            .expect("sessions directory should be created");
        fs::create_dir_all(codex_home.path().join("archived_sessions"))
            .expect("archived sessions directory should be created");
        fs::create_dir_all(codex_home.path().join("other"))
            .expect("unrelated directory should be created");
        let mut registrations = Vec::new();

        register_rollout_watch_roots(codex_home.path(), |path, mode| {
            registrations.push((
                path.strip_prefix(codex_home.path())
                    .expect("watch path should be within Codex home")
                    .to_path_buf(),
                matches!(mode, RecursiveMode::Recursive),
            ));
            Ok(())
        })
        .expect("rollout watch roots should register");

        assert_eq!(
            registrations,
            [
                (PathBuf::new(), false),
                (PathBuf::from("sessions"), true),
                (PathBuf::from("archived_sessions"), true),
            ],
        );
    }

    #[test]
    fn skips_rollout_roots_that_do_not_exist_yet() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let mut registrations = Vec::new();

        register_rollout_watch_roots(codex_home.path(), |path, mode| {
            registrations.push((
                path.strip_prefix(codex_home.path())
                    .expect("watch path should be within Codex home")
                    .to_path_buf(),
                matches!(mode, RecursiveMode::Recursive),
            ));
            Ok(())
        })
        .expect("Codex home should register when rollout roots are absent");

        assert_eq!(registrations, [(PathBuf::new(), false)]);
    }

    #[test]
    fn requires_every_existing_rollout_root_to_be_watched() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let sessions = codex_home.path().join("sessions");
        let archived_sessions = codex_home.path().join("archived_sessions");
        fs::create_dir(&sessions).expect("sessions directory should be created");
        fs::create_dir(&archived_sessions).expect("archived sessions directory should be created");
        let index = RolloutQuotaIndex::empty(codex_home.path());
        index.set_watcher_available(true);
        let sessions_only = HashSet::from([sessions.clone()]);
        let both_roots = HashSet::from([sessions, archived_sessions]);

        set_watcher_availability_from_registered_roots(&index, codex_home.path(), |root| {
            sessions_only.contains(root)
        });
        let only_sessions_watched = index.watcher_available();
        set_watcher_availability_from_registered_roots(&index, codex_home.path(), |root| {
            both_roots.contains(root)
        });

        assert_eq!(
            (only_sessions_watched, index.watcher_available()),
            (false, true),
        );
    }

    #[tokio::test]
    async fn rescan_worker_keeps_the_index_unavailable_when_a_root_is_unwatched() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let sessions = codex_home.path().join("sessions");
        let archived_sessions = codex_home.path().join("archived_sessions");
        fs::create_dir(&sessions).expect("sessions directory should be created");
        fs::create_dir(&archived_sessions).expect("archived sessions directory should be created");
        let index = RolloutQuotaIndex::empty(codex_home.path());
        index.set_watcher_available(false);
        let registered_roots = HashSet::from([sessions]);
        let (event_sender, mut event_receiver) = broadcast::channel(1);

        spawn_index_rescan_with(
            &tokio::runtime::Handle::current(),
            &index,
            &event_sender,
            codex_home.path(),
            move |index, codex_home| {
                set_watcher_availability_from_registered_roots(index, codex_home, |root| {
                    registered_roots.contains(root)
                });
            },
        );
        event_receiver
            .recv()
            .await
            .expect("completed rescan should notify usage refreshes");

        assert_eq!(
            (
                index.watcher_available(),
                index
                    .latest_quota()
                    .expect("empty index should have no quota"),
            ),
            (false, None),
        );
    }

    #[test]
    fn recursively_watches_a_rollout_root_created_after_startup() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let archived_sessions = codex_home.path().join("archived_sessions");
        let mut registered_roots = HashSet::new();
        let mut registrations = Vec::new();
        register_rollout_watch_roots(codex_home.path(), |path, mode| {
            if matches!(mode, RecursiveMode::Recursive) {
                registered_roots.insert(path.to_path_buf());
            }
            Ok(())
        })
        .expect("Codex home should register before the rollout root exists");
        fs::create_dir(&archived_sessions).expect("archived sessions directory should be created");
        let event =
            Event::new(EventKind::Create(CreateKind::Folder)).add_path(archived_sessions.clone());

        let changed = update_rollout_root_registrations(
            codex_home.path(),
            Some(&event),
            &mut registered_roots,
            |path, mode| {
                registrations.push((
                    path.to_path_buf(),
                    matches!(mode, Some(RecursiveMode::Recursive)),
                ));
                Ok(())
            },
        )
        .expect("new rollout root should register");

        assert_eq!(
            (
                changed,
                registrations,
                registered_roots.contains(&archived_sessions),
            ),
            (true, vec![(archived_sessions.clone(), true)], true,),
        );
    }

    #[test]
    fn root_creation_registers_rescans_and_notifies_usage_refreshes() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let sessions = codex_home.path().join("sessions");
        let rollout = sessions.join("fixture/rollout-session.jsonl");
        fs::create_dir_all(rollout.parent().expect("rollout should have a parent"))
            .expect("rollout directory should be created");
        fs::write(
            &rollout,
            r#"{"type":"event_msg","timestamp":"2026-11-16T12:00:00Z","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":22,"window_minutes":300,"resets_at":1794841200}}}}"#,
        )
        .expect("rollout quota should be written");
        let index = RolloutQuotaIndex::empty(codex_home.path());
        index.rescan().expect("empty index should initialize");
        let (event_sender, mut event_receiver) = broadcast::channel(1);
        let mut registered_roots = HashSet::new();
        let mut updates = Vec::new();
        let event = Event::new(EventKind::Create(CreateKind::Folder)).add_path(sessions.clone());

        forward_codex_home_event_with(
            Ok(event),
            codex_home.path(),
            &index,
            &event_sender,
            &mut registered_roots,
            |path, mode| {
                updates.push((path.to_path_buf(), mode));
                Ok(())
            },
            || {
                index.rescan().expect("new rollout root should be indexed");
                index.set_watcher_available(true);
                let _ = event_sender.send(());
            },
        );

        assert_eq!(
            (
                updates,
                registered_roots.contains(&sessions),
                index.watcher_available(),
                index.latest_quota().expect("quota should be available"),
                event_receiver.try_recv().is_ok(),
            ),
            (
                vec![(sessions.clone(), Some(RecursiveMode::Recursive))],
                true,
                true,
                Some(EngineQuota {
                    engine: Engine::Codex,
                    rate_limits: RateLimits {
                        five_hour: Some(RateLimitWindow {
                            used_percentage: 22.0,
                            resets_at: Some(1794841200),
                            window_seconds: 18000,
                        }),
                        seven_day: None,
                    },
                    observed_at: DateTime::parse_from_rfc3339("2026-11-16T12:00:00Z")
                        .expect("fixture timestamp should parse")
                        .to_utc(),
                }),
                true,
            ),
        );
    }

    #[test]
    fn failed_root_registration_disables_indexed_usage_reads() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let sessions = codex_home.path().join("sessions");
        let rollout = sessions.join("fixture/rollout-session.jsonl");
        fs::create_dir_all(rollout.parent().expect("rollout should have a parent"))
            .expect("rollout directory should be created");
        fs::write(
            &rollout,
            r#"{"type":"event_msg","timestamp":"2026-11-16T12:00:00Z","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":22,"window_minutes":300,"resets_at":1794841200}}}}"#,
        )
        .expect("rollout quota should be written");
        let index = RolloutQuotaIndex::empty(codex_home.path());
        index.rescan().expect("empty index should initialize");
        let (event_sender, _) = broadcast::channel(1);
        let mut registered_roots = HashSet::new();
        let event = Event::new(EventKind::Create(CreateKind::Folder)).add_path(sessions);

        forward_codex_home_event_with(
            Ok(event),
            codex_home.path(),
            &index,
            &event_sender,
            &mut registered_roots,
            |_, _| Err(notify::Error::generic("watch registration failed")),
            || panic!("a failed registration must not schedule a rescan"),
        );

        assert_eq!(
            (
                index.watcher_available(),
                index
                    .latest_quota()
                    .expect("event should still update the index"),
            ),
            (
                false,
                Some(EngineQuota {
                    engine: Engine::Codex,
                    rate_limits: RateLimits {
                        five_hour: Some(RateLimitWindow {
                            used_percentage: 22.0,
                            resets_at: Some(1794841200),
                            window_seconds: 18000,
                        }),
                        seven_day: None,
                    },
                    observed_at: DateTime::parse_from_rfc3339("2026-11-16T12:00:00Z")
                        .expect("fixture timestamp should parse")
                        .to_utc(),
                }),
            ),
        );
    }

    #[test]
    fn stops_watching_a_rollout_root_that_was_removed() {
        let codex_home = tempdir().expect("temporary Codex home should be created");
        let sessions = codex_home.path().join("sessions");
        fs::create_dir(&sessions).expect("sessions directory should be created");
        let mut registered_roots = HashSet::from([sessions.clone()]);
        let mut removed_roots = Vec::new();
        let event = Event::new(EventKind::Remove(RemoveKind::Folder)).add_path(sessions.clone());
        fs::remove_dir(&sessions).expect("sessions directory should be removed");

        let changed = update_rollout_root_registrations(
            codex_home.path(),
            Some(&event),
            &mut registered_roots,
            |path, mode| {
                if mode.is_none() {
                    removed_roots.push(path.to_path_buf());
                }
                Ok(())
            },
        )
        .expect("removed rollout root should be unregistered");

        assert_eq!(
            (changed, registered_roots.is_empty(), removed_roots),
            (true, true, vec![sessions]),
        );
    }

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
