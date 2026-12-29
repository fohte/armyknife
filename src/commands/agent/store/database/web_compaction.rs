use anyhow::Result;
use chrono::{DateTime, Utc};

use super::{SessionLock, web_state};

pub(super) enum PendingWatchWebCompaction {
    Started(DateTime<Utc>),
    Completed(DateTime<Utc>),
    Cleared,
}

impl SessionLock {
    pub(crate) fn queue_watch_web_compaction_started(&self, started_at: DateTime<Utc>) {
        *self.pending_compacting.borrow_mut() =
            Some(PendingWatchWebCompaction::Started(started_at));
    }

    pub(crate) fn queue_watch_web_compaction_completed(&self, completed_at: DateTime<Utc>) {
        *self.pending_compacting.borrow_mut() =
            Some(PendingWatchWebCompaction::Completed(completed_at));
    }

    pub(crate) fn queue_watch_web_compaction_cleared(&self) {
        *self.pending_compacting.borrow_mut() = Some(PendingWatchWebCompaction::Cleared);
    }

    pub(super) fn apply_pending_watch_web_compacting(&self) -> Result<bool> {
        if let Some(update) = self.pending_compacting.borrow_mut().take() {
            match update {
                PendingWatchWebCompaction::Started(started_at) => {
                    web_state::start_watch_web_compaction_in_transaction(
                        &self.connection,
                        &self.session_id,
                        started_at,
                    )
                }
                PendingWatchWebCompaction::Completed(completed_at) => {
                    web_state::complete_watch_web_compaction_in_transaction(
                        &self.connection,
                        &self.session_id,
                        completed_at,
                    )
                }
                PendingWatchWebCompaction::Cleared => {
                    web_state::clear_watch_web_compaction_in_transaction(
                        &self.connection,
                        &self.session_id,
                    )
                }
            }
        } else {
            Ok(false)
        }
    }
}
