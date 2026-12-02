use anyhow::{Context, Result};

use super::{CRIT_KEY, QueueRuntime, QueueState, Review, ReviewDocumentQueue};
use crate::commands::agent::crit::toggle::{LiveCritPaneRuntime, show_review_pane};
use crate::commands::agent::store;
use crate::commands::agent::store::StoredReviewDocumentQueue;
use crate::commands::agent::types::{Session, SessionStatus, resolve_session_option};
use crate::commands::agent::{display_label, repo_name};
use crate::infra::tmux;

/// Registered editor reviews of an agent pane, as JSON.
const EDITORS_OPTION: &str = "@armyknife-review-editors";
const SHOWN_OPTION: &str = "@armyknife-review-shown";
const LAST_OPTION: &str = "@armyknife-review-last";
/// Queue text on the floating pane, with the displayed review in brackets.
const QUEUE_OPTION: &str = "@armyknife-review-queue";
/// Number of waiting reviews on the agent pane while none is displayed.
const COUNT_OPTION: &str = "@armyknife-review-count";

struct CritReview {
    url: String,
    title: String,
}

pub(crate) struct LiveQueueRuntime {
    crit: Option<CritReview>,
    session_id: Option<String>,
}

pub(crate) fn review_document_queue(
    session: &Session,
    stored_queue: Option<StoredReviewDocumentQueue>,
) -> ReviewDocumentQueue {
    if session.tmux_info.is_none() {
        return ReviewDocumentQueue::Unmanaged;
    };
    if session.status == SessionStatus::Ended || session.archived_at.is_some() {
        return ReviewDocumentQueue::Unavailable;
    }

    match stored_queue {
        Some(StoredReviewDocumentQueue::Managed(shown)) => ReviewDocumentQueue::Managed(shown),
        Some(StoredReviewDocumentQueue::Unmanaged) => ReviewDocumentQueue::Unmanaged,
        Some(StoredReviewDocumentQueue::Unavailable {
            pane_id,
            session_status,
        }) if session
            .tmux_info
            .as_ref()
            .is_some_and(|info| info.pane_id == pane_id)
            && session.status.display_name() == session_status =>
        {
            ReviewDocumentQueue::Unavailable
        }
        Some(StoredReviewDocumentQueue::Unavailable { .. }) => ReviewDocumentQueue::Unmanaged,
        None => ReviewDocumentQueue::Unavailable,
    }
}

pub(crate) fn load_review_document_queue(session: &Session) -> ReviewDocumentQueue {
    let stored_queue = store::sessions_dir()
        .and_then(|sessions_dir| {
            store::review_document_queue_from(&sessions_dir, &session.session_id)
        })
        .unwrap_or_else(|error| {
            tracing::warn!(
                event = "agent.review_queue.state_load_failed",
                session = %session.session_id,
                error = %error,
            );
            None
        });
    review_document_queue(session, stored_queue)
}

pub(crate) fn import_review_document_queue(session: &Session) -> Option<StoredReviewDocumentQueue> {
    let Some(tmux_info) = session.tmux_info.as_ref() else {
        return Some(StoredReviewDocumentQueue::Unmanaged);
    };
    if session.status == SessionStatus::Ended || session.archived_at.is_some() {
        return None;
    }

    let socket_path = tmux_info.socket_path.as_deref();
    let editors = tmux::get_pane_option_for_socket(socket_path, &tmux_info.pane_id, EDITORS_OPTION);
    let shown = tmux::get_pane_option_for_socket(socket_path, &tmux_info.pane_id, SHOWN_OPTION);
    if editors.is_some() || shown.is_some() {
        return Some(StoredReviewDocumentQueue::Managed(shown));
    }

    match tmux::is_pane_alive_for_socket(socket_path, &tmux_info.pane_id) {
        Ok(true) => Some(StoredReviewDocumentQueue::Unmanaged),
        Ok(false) => Some(StoredReviewDocumentQueue::Unavailable {
            pane_id: tmux_info.pane_id.clone(),
            session_status: session.status.display_name().to_string(),
        }),
        Err(error) => {
            tracing::warn!(
                event = "agent.review_queue.backfill_failed",
                session = %session.session_id,
                error = %error,
            );
            None
        }
    }
}

impl LiveQueueRuntime {
    pub(crate) fn without_crit() -> Self {
        Self {
            crit: None,
            session_id: None,
        }
    }

    pub(crate) fn for_session(session: &Session) -> Self {
        let crit = session.crit_urls.last().map(|url| CritReview {
            url: url.clone(),
            title: format!(
                " crit · {} · {} ",
                display_label(Some(session), &session.session_id),
                repo_name(&session.cwd)
            ),
        });
        Self {
            crit,
            session_id: Some(session.session_id.clone()),
        }
    }

    /// `None` when `pane_id` is not an agent pane, whose reviews are not queued.
    pub(crate) fn for_pane(pane_id: &str) -> Option<Self> {
        let session_id = resolve_session_option(|option| tmux::get_pane_option(pane_id, option))?;
        match store::load_session(&session_id) {
            Ok(Some(session)) => Some(Self::for_session(&session)),
            Ok(None) => Some(Self::without_crit()),
            Err(error) => {
                tracing::warn!(
                    event = "agent.review_queue.session_load_failed",
                    session = %session_id,
                    error = %error,
                );
                Some(Self::without_crit())
            }
        }
    }

    fn displayed_panes(parent: &str) -> Result<Vec<String>> {
        let mut panes = tmux::find_crit_panes_for_parent(parent)?;
        panes.extend(tmux::find_editor_panes_for_parent(parent)?);
        Ok(panes)
    }
}

fn unset_option(pane_id: &str, option: &str) -> Result<()> {
    tmux::run_tmux(&["set-option", "-p", "-u", "-t", pane_id, option])?;
    Ok(())
}

fn set_or_unset(pane_id: &str, option: &str, value: Option<&str>) -> Result<()> {
    match value {
        Some(value) => tmux::set_pane_option(pane_id, option, value)?,
        None => unset_option(pane_id, option)?,
    }
    Ok(())
}

impl QueueRuntime for LiveQueueRuntime {
    fn with_queue_lock<T>(
        &self,
        _parent: &str,
        operation: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let _lock = self
            .session_id
            .as_deref()
            .map(|session_id| {
                let sessions_dir = store::sessions_dir()?;
                store::lock_review_document_queue_from(&sessions_dir, session_id)
            })
            .transpose()?;
        operation()
    }

    fn editors(&self, parent: &str) -> Result<Vec<Review>> {
        let Some(json) = tmux::get_pane_option(parent, EDITORS_OPTION) else {
            return Ok(Vec::new());
        };
        serde_json::from_str(&json).context("failed to parse the registered editor reviews")
    }

    fn set_editors(&self, parent: &str, editors: &[Review]) -> Result<()> {
        let json = (!editors.is_empty())
            .then(|| serde_json::to_string(editors))
            .transpose()
            .context("failed to serialize the registered editor reviews")?;
        set_or_unset(parent, EDITORS_OPTION, json.as_deref())?;
        let shown = tmux::get_pane_option(parent, SHOWN_OPTION);
        let state = if !editors.is_empty() || shown.is_some() {
            StoredReviewDocumentQueue::Managed(shown)
        } else {
            StoredReviewDocumentQueue::Unmanaged
        };
        self.persist_queue_state(&state)
    }

    fn editor_alive(&self, session: &str) -> Result<bool> {
        crate::infra::shpool::session_is_alive(session)
    }

    fn has_crit(&self) -> bool {
        self.crit.is_some()
    }

    fn state(&self, parent: &str) -> QueueState {
        QueueState {
            shown: tmux::get_pane_option(parent, SHOWN_OPTION),
            last: tmux::get_pane_option(parent, LAST_OPTION),
        }
    }

    fn set_state(&self, parent: &str, state: &QueueState) -> Result<()> {
        set_or_unset(parent, SHOWN_OPTION, state.shown.as_deref())?;
        set_or_unset(parent, LAST_OPTION, state.last.as_deref())?;
        let editors = tmux::get_pane_option(parent, EDITORS_OPTION);
        let queue_state = if editors.is_some() || state.shown.is_some() {
            StoredReviewDocumentQueue::Managed(state.shown.clone())
        } else {
            StoredReviewDocumentQueue::Unmanaged
        };
        self.persist_queue_state(&queue_state)
    }

    fn is_displayed(&self, parent: &str) -> Result<bool> {
        Ok(!Self::displayed_panes(parent)?.is_empty())
    }

    fn show(&self, parent: &str, review: &Review) -> Result<()> {
        if review.key == CRIT_KEY {
            for pane in tmux::find_editor_panes_for_parent(parent)? {
                tmux::kill_pane(&pane)?;
            }
            let crit = self
                .crit
                .as_ref()
                .context("No crit review is associated with this agent session")?;
            return show_review_pane(parent, Some(&crit.url), &crit.title, &LiveCritPaneRuntime);
        }

        self.hide(parent)?;
        tmux::focus_pane(parent)?;
        tmux::open_editor_pane(tmux::EditorPaneSpec {
            parent_pane_id: parent,
            title: &review.label,
            shpool_session: &review.key,
            command: None,
            force_shpool_attach: true,
        })?;
        Ok(())
    }

    fn hide(&self, parent: &str) -> Result<()> {
        for pane in tmux::find_crit_panes_for_parent(parent)? {
            tmux::close_crit_pane(&pane)?;
        }
        for pane in tmux::find_editor_panes_for_parent(parent)? {
            // Killing the pane only detaches the shpool session.
            tmux::kill_pane(&pane)?;
        }
        Ok(())
    }

    fn set_labels(&self, parent: &str, queue_text: Option<&str>, count: usize) -> Result<()> {
        match queue_text {
            Some(text) => {
                for pane in Self::displayed_panes(parent)? {
                    tmux::set_pane_option(&pane, QUEUE_OPTION, text)?;
                }
                unset_option(parent, COUNT_OPTION)?;
            }
            None => {
                let count = (count > 0).then(|| count.to_string());
                set_or_unset(parent, COUNT_OPTION, count.as_deref())?;
            }
        }
        // The pane border format is evaluated on layout changes only.
        tmux::run_tmux(&["set-hook", "-R", "-t", parent, "window-layout-changed"])?;
        Ok(())
    }
}

impl LiveQueueRuntime {
    fn persist_queue_state(&self, state: &StoredReviewDocumentQueue) -> Result<()> {
        let Some(session_id) = self.session_id.as_deref() else {
            return Ok(());
        };
        let sessions_dir = store::sessions_dir()?;
        store::set_review_document_queue_from(&sessions_dir, session_id, state)
    }
}

#[cfg(test)]
mod tests {
    use rstest::{fixture, rstest};

    use crate::commands::agent::test_support::deferred_stop_delegate;
    use crate::commands::agent::types::{Session, SessionStatus, TmuxInfo};

    use super::{ReviewDocumentQueue, StoredReviewDocumentQueue, review_document_queue};

    #[fixture]
    fn tmux_info() -> TmuxInfo {
        TmuxInfo {
            session_name: "fixture-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%42".to_string(),
            socket_path: Some("/fixture/tmux.sock".to_string()),
        }
    }

    #[rstest]
    fn review_document_queue_uses_persisted_state_without_tmux(
        mut deferred_stop_delegate: Session,
        tmux_info: TmuxInfo,
    ) {
        deferred_stop_delegate.tmux_info = Some(tmux_info);

        assert_eq!(
            review_document_queue(
                &deferred_stop_delegate,
                Some(StoredReviewDocumentQueue::Managed(Some(
                    "fixture-review".to_string(),
                ))),
            ),
            ReviewDocumentQueue::Managed(Some("fixture-review".to_string())),
        );
    }

    #[rstest]
    fn review_document_queue_preserves_unavailable_state_for_ended_sessions(
        mut deferred_stop_delegate: Session,
        tmux_info: TmuxInfo,
    ) {
        deferred_stop_delegate.tmux_info = Some(tmux_info);
        deferred_stop_delegate.status = SessionStatus::Ended;

        assert_eq!(
            review_document_queue(
                &deferred_stop_delegate,
                Some(StoredReviewDocumentQueue::Managed(Some(
                    "fixture-review".to_string(),
                ))),
            ),
            ReviewDocumentQueue::Unavailable,
        );
    }

    #[rstest]
    #[case::pane_remains_gone(SessionStatus::Stopped, "stopped", ReviewDocumentQueue::Unavailable)]
    #[case::session_resumed(SessionStatus::Running, "stopped", ReviewDocumentQueue::Unmanaged)]
    fn review_document_queue_uses_unavailable_state_only_for_its_pane_and_status(
        mut deferred_stop_delegate: Session,
        tmux_info: TmuxInfo,
        #[case] current_status: SessionStatus,
        #[case] stored_status: &str,
        #[case] expected: ReviewDocumentQueue,
    ) {
        deferred_stop_delegate.tmux_info = Some(tmux_info.clone());
        deferred_stop_delegate.status = current_status;

        assert_eq!(
            review_document_queue(
                &deferred_stop_delegate,
                Some(StoredReviewDocumentQueue::Unavailable {
                    pane_id: tmux_info.pane_id,
                    session_status: stored_status.to_string(),
                }),
            ),
            expected,
        );
    }
}
