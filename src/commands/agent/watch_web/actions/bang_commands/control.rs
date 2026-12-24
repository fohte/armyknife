use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::watch;

/// What wakes the thread that waits for a command.
pub(super) enum Wake {
    Cancel,
    ShellExited(io::Result<bool>),
}

#[derive(Default)]
struct State {
    cancelled: bool,
    ended: bool,
}

/// Cancels one command from outside the thread that runs it.
pub(in crate::commands::agent::watch_web) struct CommandControl {
    state: Mutex<State>,
    wakes: Sender<Wake>,
    woken: Mutex<Receiver<Wake>>,
    output_path: watch::Sender<Option<PathBuf>>,
}

impl Default for CommandControl {
    fn default() -> Self {
        let (wakes, woken) = mpsc::channel();
        Self {
            state: Mutex::default(),
            wakes,
            woken: Mutex::new(woken),
            output_path: watch::Sender::default(),
        }
    }
}

impl CommandControl {
    /// Tells the readers where the output of the command is collected.
    pub(super) fn publish_output(&self, path: &Path) {
        self.output_path.send_replace(Some(path.to_path_buf()));
    }

    pub(super) fn output_path(&self) -> watch::Receiver<Option<PathBuf>> {
        self.output_path.subscribe()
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
    /// Returns whether it was cancelled before that.
    pub(super) fn end(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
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

    pub(super) fn wait(&self, timeout: Duration) -> Result<Wake, RecvTimeoutError> {
        self.woken
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recv_timeout(timeout)
    }
}
