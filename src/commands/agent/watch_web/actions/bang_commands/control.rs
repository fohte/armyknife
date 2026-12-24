use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

/// What wakes the thread that waits for a command.
pub(super) enum Wake {
    Cancel,
    ShellExited(io::Result<bool>),
}

/// A started shell, as a replacing process needs it to go on with the command.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Shell {
    pub(super) pid: u32,
    pub(super) output_path: PathBuf,
}

#[derive(Default)]
struct State {
    cancelled: bool,
    ended: bool,
    /// Left for a replacing process to end.
    held: bool,
    shell: Option<Shell>,
}

/// Cancels one command from outside the thread that runs it.
pub(in crate::commands::agent::watch_web) struct CommandControl {
    state: Mutex<State>,
    released: Condvar,
    // Notified once the shell has started.
    changes: Arc<watch::Sender<()>>,
    wakes: Sender<Wake>,
    woken: Mutex<Receiver<Wake>>,
    output_path: watch::Sender<Option<PathBuf>>,
}

impl Default for CommandControl {
    fn default() -> Self {
        let (wakes, woken) = mpsc::channel();
        Self {
            state: Mutex::default(),
            released: Condvar::new(),
            changes: Arc::default(),
            wakes,
            woken: Mutex::new(woken),
            output_path: watch::Sender::default(),
        }
    }
}

impl CommandControl {
    /// Where the output of the command is collected, once its shell has started.
    pub(super) fn output_path(&self) -> watch::Receiver<Option<PathBuf>> {
        self.output_path.subscribe()
    }

    pub(super) fn notifying(changes: Arc<watch::Sender<()>>) -> Self {
        Self {
            changes,
            ..Self::default()
        }
    }

    pub(super) fn started(&self, shell: Shell) {
        self.output_path
            .send_replace(Some(shell.output_path.clone()));
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .shell = Some(shell);
        self.changes.send_replace(());
    }

    pub(super) fn shell(&self) -> Option<Shell> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .shell
            .clone()
    }

    /// Keeps the command from ending until [`Self::release`]. Returns `false` unless its shell
    /// has started and it has neither ended nor been cancelled.
    pub(super) fn hold(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.held = state.shell.is_some() && !state.cancelled && !state.ended;
        state.held
    }

    pub(super) fn release(&self) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .held = false;
        self.released.notify_all();
    }

    /// Returns whether this call started the cancellation: `false` once the command has ended
    /// or is already being cancelled.
    pub(super) fn cancel(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.ended || state.cancelled {
            return false;
        }
        state.cancelled = true;
        // The receiver lives as long as `self`, so this cannot fail.
        let _ = self.wakes.send(Wake::Cancel);
        true
    }

    /// Records that the command has ended, so that a later cancel has no effect.
    /// Returns whether it was cancelled before that. Blocks while the command is held.
    pub(super) fn end(&self) -> bool {
        let mut state = self
            .released
            .wait_while(
                self.state.lock().unwrap_or_else(PoisonError::into_inner),
                |state| state.held,
            )
            .unwrap_or_else(PoisonError::into_inner);
        state.ended = true;
        state.cancelled
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .cancelled
    }

    pub(super) fn wakes(&self) -> Sender<Wake> {
        self.wakes.clone()
    }

    pub(super) fn wait(&self, timeout: Option<Duration>) -> Result<Wake, RecvTimeoutError> {
        let woken = self.woken.lock().unwrap_or_else(PoisonError::into_inner);
        match timeout {
            Some(timeout) => woken.recv_timeout(timeout),
            None => woken.recv().map_err(|_| RecvTimeoutError::Disconnected),
        }
    }
}
