//! "Send now" interrupts a Codex turn, which drops every message it has not read, so their
//! senders, still waiting for them to be read, send them again. Other interrupts do not.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyhow::Result;

use super::ActionRuntime;
use crate::commands::agent::codex_steer::DeliveryError;
use crate::commands::agent::types::{Engine, Session};

/// The deliveries to Codex that are waiting for the message to be read.
#[derive(Default)]
pub(in crate::commands::agent::watch_web) struct CodexDeliveries {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    next_id: u64,
    waiting: BTreeMap<u64, Waiting>,
}

struct Waiting {
    session_id: String,
    message_id: Option<String>,
    rushed: bool,
}

impl CodexDeliveries {
    pub(in crate::commands::agent::watch_web) const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                next_id: 0,
                waiting: BTreeMap::new(),
            }),
        }
    }

    /// Asks every sender of the session to send again if its message is dropped. Returns what
    /// this call marked, or marks nothing and returns `None` when one of `message_ids` has no
    /// sender to send it again.
    pub(super) fn rush(&self, session_id: &str, message_ids: &[&str]) -> Option<Vec<u64>> {
        let mut state = self.state();
        message_ids
            .iter()
            .all(|message_id| {
                state.waiting.values().any(|waiting| {
                    waiting.session_id == session_id
                        && waiting.message_id.as_deref() == Some(*message_id)
                })
            })
            .then(|| {
                state
                    .waiting
                    .iter_mut()
                    .filter(|(_, waiting)| waiting.session_id == session_id && !waiting.rushed)
                    .map(|(id, waiting)| {
                        waiting.rushed = true;
                        *id
                    })
                    .collect()
            })
    }

    pub(super) fn unrush(&self, ids: &[u64]) {
        let mut state = self.state();
        for id in ids {
            if let Some(waiting) = state.waiting.get_mut(id) {
                waiting.rushed = false;
            }
        }
    }

    fn register(&self, session_id: &str, message_id: Option<&str>) -> Registration<'_> {
        let mut state = self.state();
        let id = state.next_id;
        state.next_id += 1;
        state.waiting.insert(
            id,
            Waiting {
                session_id: session_id.to_owned(),
                message_id: message_id.map(str::to_owned),
                rushed: false,
            },
        );
        Registration {
            deliveries: self,
            id,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Registration<'a> {
    deliveries: &'a CodexDeliveries,
    id: u64,
}

impl Registration<'_> {
    fn take_rush(&self) -> bool {
        self.deliveries
            .state()
            .waiting
            .get_mut(&self.id)
            .is_some_and(|waiting| std::mem::take(&mut waiting.rushed))
    }
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        self.deliveries.state().waiting.remove(&self.id);
    }
}

/// `ActionRuntime::send_message`, repeated while an interrupt asked for by "Send now" drops the
/// message. An unconfirmed delivery is never repeated, because the message may have been read.
pub(super) fn send_message(
    runtime: &dyn ActionRuntime,
    session: &Session,
    message_id: Option<&str>,
    content: &str,
) -> Result<Option<u32>> {
    if session.engine != Engine::Codex {
        return runtime.send_message(session, content);
    }
    let registration = runtime
        .codex_deliveries()
        .register(&session.session_id, message_id);
    loop {
        let result = runtime.send_message(session, content);
        let dropped = result.as_ref().is_err_and(|error| {
            matches!(
                error.downcast_ref::<DeliveryError>(),
                Some(DeliveryError::NotDelivered(_))
            )
        });
        if !(dropped && registration.take_rush()) {
            return result;
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::CodexDeliveries;

    #[rstest]
    fn rush_marks_every_waiting_sender_of_the_session_only() {
        let deliveries = CodexDeliveries::default();
        let queued = deliveries.register("sample-session", Some("sample-message"));
        let without_id = deliveries.register("sample-session", None);
        let other = deliveries.register("other-session", Some("sample-message"));

        deliveries.rush("sample-session", &["sample-message"]);

        assert_eq!(
            (
                queued.take_rush(),
                without_id.take_rush(),
                other.take_rush()
            ),
            (true, true, false),
        );
    }
}
