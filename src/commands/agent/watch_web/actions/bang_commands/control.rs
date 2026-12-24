use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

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
}

impl Default for CommandControl {
    fn default() -> Self {
        let (wakes, woken) = mpsc::channel();
        Self {
            state: Mutex::default(),
            wakes,
            woken: Mutex::new(woken),
        }
    }
}

impl CommandControl {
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
