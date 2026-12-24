use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::{OwnedMutexGuard, watch};

use super::super::keyed_mutex_registry::KeyedMutexRegistry;
use super::control::CommandControl;

mod handover;
mod todo_success;

pub(in crate::commands::agent::watch_web) use handover::running_runs_path;
pub(super) use handover::{AdoptedRun, HandedOverRun};
use todo_success::TodoSuccess;
pub(super) use todo_success::{RequiredProgress, TodoTarget};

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
    Cancelled {
        /// Set when the session does not receive the result.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        undelivered: bool,
    },
}

#[derive(Default)]
struct Tracked {
    records: HashMap<String, Record>,
    // Set once every running command is held for the replacing process.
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
    #[serde(skip_serializing_if = "Option::is_none")]
    todo_success: Option<TodoSuccess>,
}

struct Active {
    control: Arc<CommandControl>,
    cwd: PathBuf,
}

struct Record {
    session_id: String,
    status: watch::Receiver<RunStatus>,
    // Milliseconds since the Unix epoch.
    finished_at: Option<i64>,
    // `None` once finished.
    active: Option<Active>,
    todo_success: Option<TodoSuccess>,
}

/// A command that has started and not yet finished.
#[derive(Clone, Serialize, Deserialize)]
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
    /// Lets any page retry the run for the same to-do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::commands::agent::watch_web) todo: Option<TodoTarget>,
}

pub(super) struct NewRun {
    pub(super) session_id: String,
    pub(super) session_title: String,
    pub(super) message_text: String,
    pub(super) commands: Vec<String>,
    pub(super) cwd: PathBuf,
    pub(super) todo: Option<TodoTarget>,
}

pub(super) enum Cancel {
    Accepted,
    Untracked,
    Restarting,
}

/// Commands running independently of the requests that started them.
#[derive(Clone, Default)]
pub(in crate::commands::agent::watch_web) struct CommandRuns {
    locks: KeyedMutexRegistry<(String, String, Vec<String>)>,
    // shortcut: finished runs are only dropped by a restart after a day, and successes of a to-do
    // never, so this grows; add eviction if its memory use becomes noticeable.
    tracked: Arc<Mutex<Tracked>>,
    // Wakes a pending restart.
    changes: Arc<watch::Sender<()>>,
    // Apart from `changes`, so that only a start or an end wakes the subscribers.
    running: Arc<watch::Sender<Vec<RunningCommand>>>,
    // Taken over from the replaced process and not yet waited for.
    adopted: Arc<Mutex<Vec<AdoptedRun>>>,
}

impl CommandRuns {
    pub(super) async fn try_lock(
        &self,
        key: (String, String, Vec<String>),
    ) -> Option<OwnedMutexGuard<()>> {
        self.locks.get_or_create(key).await.try_lock_owned().ok()
    }

    fn tracked(&self) -> MutexGuard<'_, Tracked> {
        self.tracked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns `None` while a restart is pending.
    pub(super) fn begin(
        &self,
        new: NewRun,
        lock: OwnedMutexGuard<()>,
    ) -> Option<(String, ActiveRun)> {
        let mut tracked = self.tracked();
        if tracked.closed {
            return None;
        }
        let run_id = uuid::Uuid::new_v4().to_string();
        let listed = RunningCommand {
            run_id: run_id.clone(),
            session_id: new.session_id,
            session_title: new.session_title,
            message_text: new.message_text,
            commands: new.commands,
            started_at: chrono::Utc::now().timestamp_millis(),
            cancelling: false,
            todo: new.todo,
        };
        let run = self.track(&mut tracked, listed, new.cwd, lock);
        Some((run_id, run))
    }

    fn track(
        &self,
        tracked: &mut Tracked,
        listed: RunningCommand,
        cwd: PathBuf,
        lock: OwnedMutexGuard<()>,
    ) -> ActiveRun {
        let (status, receiver) = watch::channel(RunStatus::Running);
        let control = Arc::new(CommandControl::notifying(Arc::clone(&self.changes)));
        tracked.records.insert(
            listed.run_id.clone(),
            Record {
                session_id: listed.session_id.clone(),
                status: receiver,
                finished_at: None,
                active: Some(Active {
                    control: Arc::clone(&control),
                    cwd,
                }),
                todo_success: None,
            },
        );
        let run = ActiveRun {
            tracked: Arc::clone(&self.tracked),
            changes: Arc::clone(&self.changes),
            running: Arc::clone(&self.running),
            run_id: listed.run_id.clone(),
            status,
            lock: Some(lock),
            control,
        };
        self.running.send_modify(|running| running.push(listed));
        run
    }

    pub(super) fn status(
        &self,
        session_id: &str,
        run_id: &str,
    ) -> Option<watch::Receiver<RunStatus>> {
        self.tracked()
            .records
            .get(run_id)
            .filter(|record| record.session_id == session_id)
            .map(|record| record.status.clone())
    }

    /// Where the output of a running command is collected, once it has started.
    pub(super) fn output_path(&self, run_id: &str) -> Option<watch::Receiver<Option<PathBuf>>> {
        self.tracked()
            .records
            .get(run_id)
            .and_then(|record| record.active.as_ref())
            .map(|active| active.control.output_path())
    }

    pub(super) fn cancel(&self, session_id: &str, run_id: &str) -> Cancel {
        let tracked = self.tracked();
        let Some(record) = tracked
            .records
            .get(run_id)
            .filter(|record| record.session_id == session_id)
        else {
            return Cancel::Untracked;
        };
        let Some(active) = &record.active else {
            return Cancel::Accepted;
        };
        // The replacing process would not know about the cancellation.
        if tracked.closed {
            return Cancel::Restarting;
        }
        if active.control.cancel() {
            self.running.send_if_modified(|running| {
                let run = running.iter_mut().find(|run| run.run_id == run_id);
                run.map(|run| run.cancelling = true).is_some()
            });
        }
        Cancel::Accepted
    }

    /// Writes the results that the process replacing this one has to keep answering.
    pub(in crate::commands::agent::watch_web) fn save_finished(&self, path: &Path) {
        let oldest = chrono::Utc::now().timestamp_millis() - CARRIED_OVER_FOR_MS;
        let finished: Vec<FinishedRun> = self
            .tracked()
            .records
            .iter()
            .filter_map(|(run_id, record)| {
                Some(FinishedRun {
                    run_id: run_id.clone(),
                    session_id: record.session_id.clone(),
                    // The rest of the commands of a to-do may succeed days later.
                    finished_at: record
                        .finished_at
                        .filter(|at| *at >= oldest || record.todo_success.is_some())?,
                    status: record.status.borrow().clone(),
                    todo_success: record.todo_success.clone(),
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
        let finished: Vec<FinishedRun> = take_handed_over(path);
        let mut tracked = self.tracked();
        for run in finished {
            tracked.records.insert(
                run.run_id,
                Record {
                    session_id: run.session_id,
                    status: watch::channel(run.status).1,
                    finished_at: Some(run.finished_at),
                    active: None,
                    todo_success: run.todo_success,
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
}

pub(super) struct ActiveRun {
    tracked: Arc<Mutex<Tracked>>,
    changes: Arc<watch::Sender<()>>,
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
        // Before `changes`, which lets a pending restart read the records.
        if let Some(record) = self
            .tracked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .records
            .get_mut(&self.run_id)
        {
            record.finished_at = Some(chrono::Utc::now().timestamp_millis());
            record.active = None;
        }
        // After the status, which clients ask for once the run leaves the list.
        self.running
            .send_modify(|running| running.retain(|run| run.run_id != self.run_id));
        self.changes.send_replace(());
    }
}

/// Reads a file left by the replaced process, and removes it.
fn take_handed_over<T: DeserializeOwned>(path: &Path) -> Vec<T> {
    let json = match std::fs::read(path) {
        Ok(json) => json,
        // The replaced binary may not have written one.
        Err(error) if error.kind() == ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            tracing::warn!(%error, "failed to read the commands of before the restart");
            return Vec::new();
        }
    };
    if let Err(error) = std::fs::remove_file(path) {
        tracing::warn!(%error, "failed to remove the commands of before the restart");
    }
    serde_json::from_slice(&json).unwrap_or_else(|error| {
        tracing::warn!(%error, "failed to read the commands of before the restart");
        Vec::new()
    })
}

/// The file that hands results over a restart.
pub(in crate::commands::agent::watch_web) fn finished_runs_path() -> Option<PathBuf> {
    handover_path("command-runs")
}

/// `exec` keeps the process ID, which tells apart the watch-web servers of other ports.
fn handover_path(name: &str) -> Option<PathBuf> {
    crate::shared::dirs::armyknife_state_dir()
        .map(|dir| dir.join(format!("watch-web-{name}-{}.json", std::process::id())))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::pin::pin;
    use std::sync::mpsc;
    use std::time::Duration;

    use futures_util::FutureExt;
    use rstest::rstest;
    use serde_json::{Value, json};

    use super::super::control::Shell;
    use super::{ActiveRun, CommandControl, CommandRuns, NewRun};

    fn finished_run(finished_at: i64) -> Value {
        json!({
            "runId": "run-1",
            "sessionId": "sample-session",
            "finishedAt": finished_at,
            "status": {"status": "finished", "exitCode": 1, "succeeded": false, "timedOut": false},
        })
    }

    fn start(control: &CommandControl) {
        control.started(Shell {
            pid: 12345,
            output_path: PathBuf::from("/fictional/output"),
        });
    }

    #[rstest]
    #[case::starting(|_: &CommandControl| {}, false)]
    #[case::running(start, true)]
    #[case::stopping(|control: &CommandControl| { start(control); control.cancel(); }, false)]
    #[case::sending_the_result(|control: &CommandControl| { start(control); control.end(); }, false)]
    #[tokio::test]
    async fn closes_for_a_restart_only_over_a_running_shell(
        #[case] reach: fn(&CommandControl),
        #[case] closes: bool,
    ) {
        let runs = CommandRuns::default();
        let run = begin(&runs, "printf safe").await;
        reach(&run.control());

        assert_eq!(runs.close_for_handover().now_or_never().is_some(), closes);
    }

    #[tokio::test]
    async fn closes_once_a_starting_command_has_its_shell() {
        let runs = CommandRuns::default();
        let run = begin(&runs, "printf safe").await;
        let mut closing = pin!(runs.close_for_handover());

        let while_starting = (&mut closing).now_or_never().is_some();
        start(&run.control());
        let once_started = closing.now_or_never().is_some();

        assert_eq!((while_starting, once_started), (false, true));
    }

    async fn begin(runs: &CommandRuns, command: &str) -> ActiveRun {
        let commands = vec![command.to_string()];
        let key = (
            "sample-session".to_string(),
            String::new(),
            commands.clone(),
        );
        let lock = runs.try_lock(key).await.unwrap();
        let new = NewRun {
            session_id: "sample-session".to_string(),
            session_title: "Sample session".to_string(),
            message_text: String::new(),
            commands,
            cwd: PathBuf::from("."),
            todo: None,
        };
        runs.begin(new, lock).unwrap().1
    }

    #[tokio::test]
    async fn releases_the_held_runs_when_another_cannot_be_held() {
        let runs = CommandRuns::default();
        let _starting = begin(&runs, "starting").await;
        // Many, as the runs are held in a random order.
        let mut running = Vec::new();
        for index in 0..32 {
            let run = begin(&runs, &format!("running {index}")).await;
            start(&run.control());
            running.push(run);
        }

        let closed = runs.close_for_handover().now_or_never().is_some();
        let controls: Vec<_> = running.iter().map(ActiveRun::control).collect();
        let (ended, all_ended) = mpsc::channel();
        // On a thread of its own, as `end` blocks while the run is held.
        std::thread::spawn(move || {
            for control in controls {
                control.end();
            }
            let _ = ended.send(());
        });

        assert_eq!(
            (closed, all_ended.recv_timeout(Duration::from_secs(5))),
            (false, Ok(())),
        );
    }

    #[test]
    fn removes_a_list_left_by_a_failed_restart() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("running.json");
        std::fs::write(&path, "[]").unwrap();

        let saved = CommandRuns::default().save_running(Some(&path));

        assert_eq!((saved.is_ok(), path.exists()), (true, false));
    }

    #[rstest]
    #[case::finished_within_a_day(23, None, true)]
    #[case::finished_longer_ago(25, None, false)]
    #[case::success_of_a_todo_finished_longer_ago(
        25,
        Some(json!({"seq": 1, "messageText": "Run `! printf safe`.", "commands": ["printf safe"]})),
        true,
    )]
    fn keeps_handing_over_a_result_for_a_day(
        #[case] hours_ago: i64,
        #[case] todo_success: Option<Value>,
        #[case] kept: bool,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let received = directory.path().join("received.json");
        let handed_on = directory.path().join("state").join("handed-on.json");
        let mut run =
            finished_run(chrono::Utc::now().timestamp_millis() - hours_ago * 60 * 60 * 1000);
        if let Some(todo_success) = todo_success {
            run["todoSuccess"] = todo_success;
        }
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
    #[tokio::test]
    async fn starts_without_runs_that_cannot_be_read(#[case] content: Option<&str>) {
        let directory = tempfile::tempdir().unwrap();
        let finished = directory.path().join("finished.json");
        let running = directory.path().join("running.json");
        let handed_on = directory.path().join("handed-on.json");
        if let Some(content) = content {
            std::fs::write(&finished, content).unwrap();
            std::fs::write(&running, content).unwrap();
        }

        let runs = CommandRuns::default();
        runs.restore_finished(&finished);
        runs.restore_running(&running).await;
        runs.save_finished(&handed_on);

        assert_eq!(
            (
                finished.exists(),
                running.exists(),
                std::fs::read_to_string(&handed_on).unwrap(),
                runs.subscribe().borrow().len(),
            ),
            (false, false, "[]".to_string(), 0)
        );
    }
}
