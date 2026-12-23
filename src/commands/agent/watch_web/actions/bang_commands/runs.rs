use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;
use tokio::sync::{OwnedMutexGuard, watch};

use super::super::keyed_mutex_registry::KeyedMutexRegistry;

#[derive(Clone, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(in crate::commands::agent::watch_web::actions) enum RunStatus {
    Running,
    Finished {
        exit_code: i32,
        succeeded: bool,
        timed_out: bool,
    },
    Failed {
        error: String,
    },
}

#[derive(Default)]
struct Activity {
    running: usize,
    closed: bool,
}

struct Record {
    session_id: String,
    status: watch::Receiver<RunStatus>,
}

/// Commands running independently of the requests that started them.
#[derive(Clone, Default)]
pub(in crate::commands::agent::watch_web) struct CommandRuns {
    locks: KeyedMutexRegistry<(String, String, Vec<String>)>,
    // shortcut: finished runs are never evicted, so this grows until watch-web restarts; add eviction
    // if its memory use becomes noticeable.
    records: Arc<Mutex<HashMap<String, Record>>>,
    activity: Arc<watch::Sender<Activity>>,
}

impl CommandRuns {
    pub(super) async fn try_lock(
        &self,
        key: (String, String, Vec<String>),
    ) -> Option<OwnedMutexGuard<()>> {
        self.locks.get_or_create(key).await.try_lock_owned().ok()
    }

    /// Returns `None` while a restart is pending.
    pub(super) fn begin(
        &self,
        session_id: &str,
        lock: OwnedMutexGuard<()>,
    ) -> Option<(String, ActiveRun)> {
        let mut accepted = false;
        self.activity.send_if_modified(|activity| {
            accepted = !activity.closed;
            if accepted {
                activity.running += 1;
            }
            accepted
        });
        if !accepted {
            return None;
        }
        let run_id = uuid::Uuid::new_v4().to_string();
        let (status, receiver) = watch::channel(RunStatus::Running);
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                run_id.clone(),
                Record {
                    session_id: session_id.to_owned(),
                    status: receiver,
                },
            );
        let run = ActiveRun {
            activity: Arc::clone(&self.activity),
            status,
            lock: Some(lock),
        };
        Some((run_id, run))
    }

    pub(super) fn status(
        &self,
        session_id: &str,
        run_id: &str,
    ) -> Option<watch::Receiver<RunStatus>> {
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(run_id)
            .filter(|record| record.session_id == session_id)
            .map(|record| record.status.clone())
    }

    /// Waits until no command is running, then refuses new ones until [`Self::reopen`].
    pub(in crate::commands::agent::watch_web) async fn close_when_idle(&self) {
        let mut changes = self.activity.subscribe();
        while !self.activity.send_if_modified(|activity| {
            activity.closed = activity.running == 0;
            activity.closed
        }) {
            // `self` owns the sender, so this cannot fail.
            let _ = changes.changed().await;
        }
    }

    pub(in crate::commands::agent::watch_web) fn reopen(&self) {
        self.activity
            .send_modify(|activity| activity.closed = false);
    }
}

pub(super) struct ActiveRun {
    activity: Arc<watch::Sender<Activity>>,
    status: watch::Sender<RunStatus>,
    lock: Option<OwnedMutexGuard<()>>,
}

impl ActiveRun {
    pub(super) fn finish(mut self, status: RunStatus) {
        // A client that sees the result may run the same command again at once.
        self.lock = None;
        self.status.send_replace(status);
    }
}

impl Drop for ActiveRun {
    fn drop(&mut self) {
        self.status.send_if_modified(|status| {
            let unfinished = matches!(status, RunStatus::Running);
            if unfinished {
                *status = RunStatus::Failed {
                    error: "the command run stopped unexpectedly".to_string(),
                };
            }
            unfinished
        });
        self.activity.send_modify(|activity| activity.running -= 1);
    }
}
