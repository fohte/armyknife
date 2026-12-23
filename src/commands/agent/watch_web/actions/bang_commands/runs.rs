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

/// A command that has started and not yet finished.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::commands::agent::watch_web) struct RunningCommand {
    pub(in crate::commands::agent::watch_web) run_id: String,
    pub(in crate::commands::agent::watch_web) session_id: String,
    pub(in crate::commands::agent::watch_web) session_title: String,
    pub(in crate::commands::agent::watch_web) message_text: String,
    pub(in crate::commands::agent::watch_web) commands: Vec<String>,
    /// Milliseconds since the Unix epoch.
    pub(in crate::commands::agent::watch_web) started_at: i64,
}

pub(super) struct NewRun {
    pub(super) session_id: String,
    pub(super) session_title: String,
    pub(super) message_text: String,
    pub(super) commands: Vec<String>,
}

/// Commands running independently of the requests that started them.
#[derive(Clone, Default)]
pub(in crate::commands::agent::watch_web) struct CommandRuns {
    locks: KeyedMutexRegistry<(String, String, Vec<String>)>,
    // shortcut: finished runs are never evicted, so this grows until watch-web restarts; add eviction
    // if its memory use becomes noticeable.
    records: Arc<Mutex<HashMap<String, Record>>>,
    activity: Arc<watch::Sender<Activity>>,
    // Apart from `activity`, so that only a start or an end wakes the subscribers.
    running: Arc<watch::Sender<Vec<RunningCommand>>>,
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
        new: NewRun,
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
                    session_id: new.session_id.clone(),
                    status: receiver,
                },
            );
        self.running.send_modify(|running| {
            running.push(RunningCommand {
                run_id: run_id.clone(),
                session_id: new.session_id,
                session_title: new.session_title,
                message_text: new.message_text,
                commands: new.commands,
                started_at: chrono::Utc::now().timestamp_millis(),
            });
        });
        let run = ActiveRun {
            activity: Arc::clone(&self.activity),
            running: Arc::clone(&self.running),
            run_id: run_id.clone(),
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

    /// The running commands, in the order they started.
    pub(in crate::commands::agent::watch_web) fn subscribe(
        &self,
    ) -> watch::Receiver<Vec<RunningCommand>> {
        self.running.subscribe()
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
    running: Arc<watch::Sender<Vec<RunningCommand>>>,
    run_id: String,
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
        // After the status, which clients ask for once the run leaves the list.
        self.running
            .send_modify(|running| running.retain(|run| run.run_id != self.run_id));
        self.activity.send_modify(|activity| activity.running -= 1);
    }
}
