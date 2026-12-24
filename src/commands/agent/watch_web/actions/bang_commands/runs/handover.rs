//! Hands running commands over to the process that replaces watch-web with `exec`, which keeps
//! their shells as its children.

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};

use serde::{Deserialize, Serialize};

use super::super::control::{CommandControl, Shell};
use super::{ActiveRun, CommandRuns, RunningCommand, handover_path, take_handed_over};

/// A running command as it is handed to the process that replaces this one.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in super::super) struct HandedOverRun {
    run_id: String,
    pub(in super::super) session_id: String,
    session_title: String,
    message_text: String,
    pub(in super::super) commands: Vec<String>,
    /// Milliseconds since the Unix epoch.
    pub(in super::super) started_at: i64,
    pub(in super::super) cwd: PathBuf,
    #[serde(flatten)]
    pub(in super::super) shell: Shell,
}

/// A command taken over from the replaced process.
pub(in super::super) struct AdoptedRun {
    pub(in super::super) run: ActiveRun,
    pub(in super::super) handed: HandedOverRun,
}

impl CommandRuns {
    /// Waits until every running command can be handed over, then keeps them from ending and
    /// refuses new commands and cancellations until [`Self::reopen`].
    pub(in crate::commands::agent::watch_web) async fn close_for_handover(&self) {
        let mut changes = self.changes.subscribe();
        while !self.try_close() {
            // `self` owns the sender, so this cannot fail.
            let _ = changes.changed().await;
        }
    }

    fn try_close(&self) -> bool {
        let mut tracked = self.tracked();
        let mut held: Vec<&Arc<CommandControl>> = Vec::new();
        for active in tracked.records.values().filter_map(|r| r.active.as_ref()) {
            if !active.control.hold() {
                held.iter().for_each(|control| control.release());
                return false;
            }
            held.push(&active.control);
        }
        tracked.closed = true;
        true
    }

    pub(in crate::commands::agent::watch_web) fn reopen(&self) {
        let mut tracked = self.tracked();
        tracked.closed = false;
        for active in tracked.records.values().filter_map(|r| r.active.as_ref()) {
            active.control.release();
        }
    }

    /// Writes the running commands, after [`Self::close_for_handover`]. An error means that
    /// replacing this process would lose them.
    pub(in crate::commands::agent::watch_web) fn save_running(
        &self,
        path: Option<&Path>,
    ) -> io::Result<()> {
        let handed: Vec<HandedOverRun> = {
            let tracked = self.tracked();
            self.running
                .borrow()
                .iter()
                .filter_map(|listed| {
                    let active = tracked.records.get(&listed.run_id)?.active.as_ref()?;
                    Some(HandedOverRun {
                        run_id: listed.run_id.clone(),
                        session_id: listed.session_id.clone(),
                        session_title: listed.session_title.clone(),
                        message_text: listed.message_text.clone(),
                        commands: listed.commands.clone(),
                        started_at: listed.started_at,
                        cwd: active.cwd.clone(),
                        shell: active.control.shell()?,
                    })
                })
                .collect()
        };
        if handed.is_empty() {
            // One left by a failed `exec` must not reach a later process.
            if let Some(path) = path
                && let Err(error) = std::fs::remove_file(path)
                && error.kind() != ErrorKind::NotFound
            {
                tracing::warn!(%error, "failed to remove the list of running commands");
            }
            return Ok(());
        }
        let (path, directory) = path
            .and_then(|path| Some((path, path.parent()?)))
            .ok_or_else(|| {
                io::Error::new(ErrorKind::NotFound, "no directory to keep running commands")
            })?;
        std::fs::create_dir_all(directory)?;
        // Readable by the owner only, as it holds commands and messages.
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(&mut file, &handed)?;
        file.persist(path).map_err(|error| error.error)?;
        Ok(())
    }

    /// Takes over the commands written by [`Self::save_running`], and removes the file.
    pub(in crate::commands::agent::watch_web) async fn restore_running(&self, path: &Path) {
        for handed in take_handed_over::<HandedOverRun>(path) {
            let key = (
                handed.session_id.clone(),
                handed.message_text.clone(),
                handed.commands.clone(),
            );
            let lock = self.locks.get_or_create(key).await.lock_owned().await;
            let listed = RunningCommand {
                run_id: handed.run_id.clone(),
                session_id: handed.session_id.clone(),
                session_title: handed.session_title.clone(),
                message_text: handed.message_text.clone(),
                commands: handed.commands.clone(),
                started_at: handed.started_at,
                cancelling: false,
            };
            let run = self.track(&mut self.tracked(), listed, handed.cwd.clone(), lock);
            run.control.started(handed.shell.clone());
            self.adopted
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(AdoptedRun { run, handed });
        }
    }

    pub(in super::super) fn take_adopted(&self) -> Vec<AdoptedRun> {
        std::mem::take(&mut *self.adopted.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The file that hands running commands over a restart.
pub(in crate::commands::agent::watch_web) fn running_runs_path() -> Option<PathBuf> {
    handover_path("running-commands")
}
