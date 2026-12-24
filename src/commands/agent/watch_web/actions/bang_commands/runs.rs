use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use tokio::sync::{OwnedMutexGuard, watch};

use super::super::keyed_mutex_registry::KeyedMutexRegistry;
use super::control::CommandControl;

// How long a restart keeps the result of a finished run.
const CARRIED_OVER_FOR_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Clone, Serialize, Deserialize)]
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
    Cancelled,
}

#[derive(Default)]
struct Activity {
    running: usize,
    closed: bool,
}

/// A finished run as it is handed to the process that replaces this one.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FinishedRun {
    run_id: String,
    session_id: String,
    finished_at: i64,
    status: RunStatus,
}

struct Record {
    session_id: String,
    status: watch::Receiver<RunStatus>,
    // Milliseconds since the Unix epoch.
    finished_at: Option<i64>,
    // `None` once finished.
    control: Option<Arc<CommandControl>>,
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
    pub(in crate::commands::agent::watch_web) cancelling: bool,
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
    // shortcut: finished runs are only dropped by a restart after a day, so this grows; add eviction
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
        let control = Arc::<CommandControl>::default();
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                run_id.clone(),
                Record {
                    session_id: new.session_id.clone(),
                    status: receiver,
                    finished_at: None,
                    control: Some(Arc::clone(&control)),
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
                cancelling: false,
            });
        });
        let run = ActiveRun {
            activity: Arc::clone(&self.activity),
            records: Arc::clone(&self.records),
            running: Arc::clone(&self.running),
            run_id: run_id.clone(),
            status,
            lock: Some(lock),
            control,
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

    /// Where the output of a running command is collected, once it has started.
    pub(super) fn output_path(&self, run_id: &str) -> Option<watch::Receiver<Option<PathBuf>>> {
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(run_id)
            .and_then(|record| record.control.as_ref())
            .map(|control| control.output_path())
    }

    /// Returns `false` for a run that is not tracked.
    pub(super) fn cancel(&self, session_id: &str, run_id: &str) -> bool {
        let control = {
            let records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(record) = records
                .get(run_id)
                .filter(|record| record.session_id == session_id)
            else {
                return false;
            };
            record.control.clone()
        };
        if control.is_some_and(|control| control.cancel()) {
            self.running.send_if_modified(|running| {
                let run = running.iter_mut().find(|run| run.run_id == run_id);
                run.map(|run| run.cancelling = true).is_some()
            });
        }
        true
    }

    /// Writes the results that the process replacing this one has to keep answering.
    pub(in crate::commands::agent::watch_web) fn save_finished(&self, path: &Path) {
        let oldest = chrono::Utc::now().timestamp_millis() - CARRIED_OVER_FOR_MS;
        let finished: Vec<FinishedRun> = self
            .records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter_map(|(run_id, record)| {
                Some(FinishedRun {
                    run_id: run_id.clone(),
                    session_id: record.session_id.clone(),
                    finished_at: record.finished_at.filter(|at| *at >= oldest)?,
                    status: record.status.borrow().clone(),
                })
            })
            .collect();
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| serde_json::to_vec(&finished).map_err(std::io::Error::from))
            .and_then(|json| std::fs::write(path, json));
        if let Err(error) = written {
            tracing::warn!(%error, "failed to keep command results across the restart");
        }
    }

    /// Takes over the results written by [`Self::save_finished`], and removes the file.
    pub(in crate::commands::agent::watch_web) fn restore_finished(&self, path: &Path) {
        let json = match std::fs::read(path) {
            Ok(json) => json,
            // The replaced binary may not have written one.
            Err(error) if error.kind() == ErrorKind::NotFound => return,
            Err(error) => {
                tracing::warn!(%error, "failed to read the command results of before the restart");
                return;
            }
        };
        if let Err(error) = std::fs::remove_file(path) {
            tracing::warn!(%error, "failed to remove the command results of before the restart");
        }
        let finished: Vec<FinishedRun> = match serde_json::from_slice(&json) {
            Ok(finished) => finished,
            Err(error) => {
                tracing::warn!(%error, "failed to read the command results of before the restart");
                return;
            }
        };
        let mut records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        for run in finished {
            records.insert(
                run.run_id,
                Record {
                    session_id: run.session_id,
                    status: watch::channel(run.status).1,
                    finished_at: Some(run.finished_at),
                    control: None,
                },
            );
        }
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
    records: Arc<Mutex<HashMap<String, Record>>>,
    activity: Arc<watch::Sender<Activity>>,
    running: Arc<watch::Sender<Vec<RunningCommand>>>,
    run_id: String,
    status: watch::Sender<RunStatus>,
    lock: Option<OwnedMutexGuard<()>>,
    control: Arc<CommandControl>,
}

impl ActiveRun {
    pub(super) fn control(&self) -> Arc<CommandControl> {
        Arc::clone(&self.control)
    }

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
        // Before `activity`, which lets a pending restart read the records.
        if let Some(record) = self
            .records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(&self.run_id)
        {
            record.finished_at = Some(chrono::Utc::now().timestamp_millis());
            record.control = None;
        }
        // After the status, which clients ask for once the run leaves the list.
        self.running
            .send_modify(|running| running.retain(|run| run.run_id != self.run_id));
        self.activity.send_modify(|activity| activity.running -= 1);
    }
}

/// The file that hands results over a restart. `exec` keeps the process ID, which
/// tells apart the watch-web servers of other ports.
pub(in crate::commands::agent::watch_web) fn finished_runs_path() -> Option<PathBuf> {
    crate::shared::dirs::armyknife_state_dir().map(|dir| {
        dir.join(format!(
            "watch-web-command-runs-{}.json",
            std::process::id()
        ))
    })
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::{Value, json};

    use super::CommandRuns;

    fn finished_run(finished_at: i64) -> Value {
        json!({
            "runId": "run-1",
            "sessionId": "sample-session",
            "finishedAt": finished_at,
            "status": {"status": "finished", "exitCode": 1, "succeeded": false, "timedOut": false},
        })
    }

    #[rstest]
    #[case::finished_within_a_day(23, true)]
    #[case::finished_longer_ago(25, false)]
    fn keeps_handing_over_a_result_for_a_day(#[case] hours_ago: i64, #[case] kept: bool) {
        let directory = tempfile::tempdir().unwrap();
        let received = directory.path().join("received.json");
        let handed_on = directory.path().join("state").join("handed-on.json");
        let run = finished_run(chrono::Utc::now().timestamp_millis() - hours_ago * 60 * 60 * 1000);
        std::fs::write(&received, json!([run]).to_string()).unwrap();

        let runs = CommandRuns::default();
        runs.restore_finished(&received);
        runs.save_finished(&handed_on);

        let written: Value = serde_json::from_slice(&std::fs::read(&handed_on).unwrap()).unwrap();
        let expected: Vec<Value> = kept.then_some(run).into_iter().collect();
        assert_eq!(
            (received.exists(), written),
            (false, Value::Array(expected))
        );
    }

    #[test]
    fn hands_over_a_cancelled_run() {
        let directory = tempfile::tempdir().unwrap();
        let received = directory.path().join("received.json");
        let handed_on = directory.path().join("handed-on.json");
        let mut run = finished_run(chrono::Utc::now().timestamp_millis());
        run["status"] = json!({"status": "cancelled"});
        std::fs::write(&received, json!([run]).to_string()).unwrap();

        let runs = CommandRuns::default();
        runs.restore_finished(&received);
        runs.save_finished(&handed_on);

        let written: Value = serde_json::from_slice(&std::fs::read(&handed_on).unwrap()).unwrap();
        assert_eq!(written, json!([run]));
    }

    #[rstest]
    #[case::no_file(None)]
    #[case::broken_file(Some("not JSON"))]
    fn starts_without_results_that_cannot_be_read(#[case] content: Option<&str>) {
        let directory = tempfile::tempdir().unwrap();
        let received = directory.path().join("received.json");
        let handed_on = directory.path().join("handed-on.json");
        if let Some(content) = content {
            std::fs::write(&received, content).unwrap();
        }

        let runs = CommandRuns::default();
        runs.restore_finished(&received);
        runs.save_finished(&handed_on);

        assert_eq!(
            (
                received.exists(),
                std::fs::read_to_string(&handed_on).unwrap()
            ),
            (false, "[]".to_string())
        );
    }
}
