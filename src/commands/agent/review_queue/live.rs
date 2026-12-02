use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};

use super::{CRIT_KEY, QueueRuntime, QueueState, Review, ReviewDocumentQueue};
use crate::commands::agent::crit::toggle::{LiveCritPaneRuntime, show_review_pane};
use crate::commands::agent::store;
use crate::commands::agent::store::StoredReviewDocumentQueue;
use crate::commands::agent::types::{Session, resolve_session_option};
use crate::commands::agent::{display_label, repo_name};
use crate::infra::tmux;
use crate::shared::log::short_run_id;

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
    session_id: String,
    sessions_dir: Option<PathBuf>,
    tmux: Arc<dyn ReviewQueueTmux>,
}

pub(crate) trait ReviewQueueStateReader: Send + Sync {
    fn get_pane_option(&self, pane_id: &str, option: &str) -> Option<String>;
    fn get_pane_option_for_socket(
        &self,
        socket_path: Option<&str>,
        pane_id: &str,
        option: &str,
    ) -> Option<String>;
    fn is_pane_alive_for_socket(&self, socket_path: Option<&str>, pane_id: &str) -> Result<bool>;
}

pub(crate) trait ReviewQueueTmux: ReviewQueueStateReader {
    fn set_pane_option(&self, pane_id: &str, option: &str, value: &str) -> Result<()>;
    fn run_tmux(&self, args: &[&str]) -> Result<()>;
    fn find_crit_panes_for_parent(&self, parent: &str) -> Result<Vec<String>>;
    fn find_editor_panes_for_parent(&self, parent: &str) -> Result<Vec<String>>;
    fn editor_alive(&self, session: &str) -> Result<bool>;
    fn close_crit_pane(&self, pane_id: &str) -> Result<()>;
    fn kill_pane(&self, pane_id: &str) -> Result<()>;
    fn focus_pane(&self, pane_id: &str) -> Result<()>;
    fn open_editor_pane(&self, spec: tmux::EditorPaneSpec<'_>) -> Result<()>;
}

pub(crate) struct SystemReviewQueueTmux;

impl ReviewQueueStateReader for SystemReviewQueueTmux {
    fn get_pane_option(&self, pane_id: &str, option: &str) -> Option<String> {
        tmux::get_pane_option(pane_id, option)
    }

    fn get_pane_option_for_socket(
        &self,
        socket_path: Option<&str>,
        pane_id: &str,
        option: &str,
    ) -> Option<String> {
        tmux::get_pane_option_for_socket(socket_path, pane_id, option)
    }

    fn is_pane_alive_for_socket(&self, socket_path: Option<&str>, pane_id: &str) -> Result<bool> {
        Ok(tmux::is_pane_alive_for_socket(socket_path, pane_id)?)
    }
}

impl ReviewQueueTmux for SystemReviewQueueTmux {
    fn set_pane_option(&self, pane_id: &str, option: &str, value: &str) -> Result<()> {
        tmux::set_pane_option(pane_id, option, value)?;
        Ok(())
    }

    fn run_tmux(&self, args: &[&str]) -> Result<()> {
        tmux::run_tmux(args)?;
        Ok(())
    }

    fn find_crit_panes_for_parent(&self, parent: &str) -> Result<Vec<String>> {
        Ok(tmux::find_crit_panes_for_parent(parent)?)
    }

    fn find_editor_panes_for_parent(&self, parent: &str) -> Result<Vec<String>> {
        Ok(tmux::find_editor_panes_for_parent(parent)?)
    }

    fn editor_alive(&self, session: &str) -> Result<bool> {
        crate::infra::shpool::session_is_alive(session)
    }

    fn close_crit_pane(&self, pane_id: &str) -> Result<()> {
        tmux::close_crit_pane(pane_id)?;
        Ok(())
    }

    fn kill_pane(&self, pane_id: &str) -> Result<()> {
        tmux::kill_pane(pane_id)?;
        Ok(())
    }

    fn focus_pane(&self, pane_id: &str) -> Result<()> {
        tmux::focus_pane(pane_id)?;
        Ok(())
    }

    fn open_editor_pane(&self, spec: tmux::EditorPaneSpec<'_>) -> Result<()> {
        tmux::open_editor_pane(spec)?;
        Ok(())
    }
}

// Keep the response boundary injectable so tests can detect future pane probes.
pub(crate) fn review_document_queue(
    session: &Session,
    stored_queue: Option<StoredReviewDocumentQueue>,
    _tmux: &dyn ReviewQueueStateReader,
) -> ReviewDocumentQueue {
    if session.tmux_info.is_none() {
        return ReviewDocumentQueue::Unmanaged;
    };
    match stored_queue {
        Some(StoredReviewDocumentQueue::Managed(shown)) => ReviewDocumentQueue::Managed(shown),
        Some(StoredReviewDocumentQueue::Unmanaged) => ReviewDocumentQueue::Unmanaged,
        Some(StoredReviewDocumentQueue::Unavailable {
            pane_id,
            session_status,
            socket_path,
        }) if session
            .tmux_info
            .as_ref()
            .is_some_and(|info| info.pane_id == pane_id && info.socket_path == socket_path)
            && session.status.display_name() == session_status =>
        {
            ReviewDocumentQueue::Unavailable
        }
        Some(StoredReviewDocumentQueue::Unavailable { .. }) => ReviewDocumentQueue::Unmanaged,
        None => ReviewDocumentQueue::Unmanaged,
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
    review_document_queue(session, stored_queue, &SystemReviewQueueTmux)
}

pub(crate) fn import_review_document_queue(
    session: &Session,
    tmux: &dyn ReviewQueueStateReader,
) -> Option<StoredReviewDocumentQueue> {
    let Some(tmux_info) = session.tmux_info.as_ref() else {
        return Some(StoredReviewDocumentQueue::Unmanaged);
    };

    let socket_path = tmux_info.socket_path.as_deref();
    let editors = tmux.get_pane_option_for_socket(socket_path, &tmux_info.pane_id, EDITORS_OPTION);
    let shown = tmux.get_pane_option_for_socket(socket_path, &tmux_info.pane_id, SHOWN_OPTION);
    if editors.is_some() || shown.is_some() {
        return Some(StoredReviewDocumentQueue::Managed(shown));
    }

    match tmux.is_pane_alive_for_socket(socket_path, &tmux_info.pane_id) {
        Ok(true) => Some(StoredReviewDocumentQueue::Unmanaged),
        Ok(false) => Some(StoredReviewDocumentQueue::Unavailable {
            pane_id: tmux_info.pane_id.clone(),
            session_status: session.status.display_name().to_string(),
            socket_path: tmux_info.socket_path.clone(),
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
    pub(crate) fn without_crit(session_id: &str) -> Self {
        Self::with_dependencies(session_id, None, None, Arc::new(SystemReviewQueueTmux))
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
        Self::with_dependencies(
            &session.session_id,
            crit,
            None,
            Arc::new(SystemReviewQueueTmux),
        )
    }

    fn with_dependencies(
        session_id: &str,
        crit: Option<CritReview>,
        sessions_dir: Option<PathBuf>,
        tmux: Arc<dyn ReviewQueueTmux>,
    ) -> Self {
        Self {
            crit,
            session_id: session_id.to_string(),
            sessions_dir,
            tmux,
        }
    }

    /// `None` when `pane_id` is not an agent pane, whose reviews are not queued.
    pub(crate) fn for_pane(pane_id: &str) -> Option<Self> {
        let session_id = resolve_session_option(|option| tmux::get_pane_option(pane_id, option))?;
        match store::load_session(&session_id) {
            Ok(Some(session)) => Some(Self::for_session(&session)),
            Ok(None) => Some(Self::without_crit(&session_id)),
            Err(error) => {
                tracing::warn!(
                    event = "agent.review_queue.session_load_failed",
                    session = %session_id,
                    error = %error,
                );
                Some(Self::without_crit(&session_id))
            }
        }
    }

    fn displayed_panes(&self, parent: &str) -> Result<Vec<String>> {
        let mut panes = self.tmux.find_crit_panes_for_parent(parent)?;
        panes.extend(self.tmux.find_editor_panes_for_parent(parent)?);
        Ok(panes)
    }
}

fn set_or_unset(
    tmux: &dyn ReviewQueueTmux,
    pane_id: &str,
    option: &str,
    value: Option<&str>,
) -> Result<()> {
    match value {
        Some(value) => tmux.set_pane_option(pane_id, option, value)?,
        None => tmux.run_tmux(&["set-option", "-p", "-u", "-t", pane_id, option])?,
    }
    Ok(())
}

impl QueueRuntime for LiveQueueRuntime {
    fn with_queue_lock<T>(
        &self,
        _parent: &str,
        operation: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let span = tracing::info_span!(
            "agent.review_queue",
            run_id = %short_run_id(),
            session = %self.session_id,
        );
        let _entered = span.enter();
        let _lock = self.session_store_dir().and_then(|sessions_dir| {
            store::lock_review_document_queue_from(&sessions_dir, &self.session_id)
        })?;
        operation()
    }

    fn editors(&self, parent: &str) -> Result<Vec<Review>> {
        let Some(json) = self.tmux.get_pane_option(parent, EDITORS_OPTION) else {
            return Ok(Vec::new());
        };
        serde_json::from_str(&json).context("failed to parse the registered editor reviews")
    }

    fn set_editors(&self, parent: &str, editors: &[Review]) -> Result<()> {
        let json = (!editors.is_empty())
            .then(|| serde_json::to_string(editors))
            .transpose()
            .context("failed to serialize the registered editor reviews")?;
        set_or_unset(self.tmux.as_ref(), parent, EDITORS_OPTION, json.as_deref())?;
        let shown = self.tmux.get_pane_option(parent, SHOWN_OPTION);
        let state = if !editors.is_empty() || shown.is_some() {
            StoredReviewDocumentQueue::Managed(shown)
        } else {
            StoredReviewDocumentQueue::Unmanaged
        };
        self.persist_queue_state(&state);
        Ok(())
    }

    fn editor_alive(&self, session: &str) -> Result<bool> {
        self.tmux.editor_alive(session)
    }

    fn has_crit(&self) -> bool {
        self.crit.is_some()
    }

    fn state(&self, parent: &str) -> QueueState {
        QueueState {
            shown: self.tmux.get_pane_option(parent, SHOWN_OPTION),
            last: self.tmux.get_pane_option(parent, LAST_OPTION),
        }
    }

    fn set_state(&self, parent: &str, state: &QueueState) -> Result<()> {
        set_or_unset(
            self.tmux.as_ref(),
            parent,
            SHOWN_OPTION,
            state.shown.as_deref(),
        )?;
        set_or_unset(
            self.tmux.as_ref(),
            parent,
            LAST_OPTION,
            state.last.as_deref(),
        )?;
        let editors = self.tmux.get_pane_option(parent, EDITORS_OPTION);
        let queue_state = if editors.is_some() || state.shown.is_some() {
            StoredReviewDocumentQueue::Managed(state.shown.clone())
        } else {
            StoredReviewDocumentQueue::Unmanaged
        };
        self.persist_queue_state(&queue_state);
        Ok(())
    }

    fn is_displayed(&self, parent: &str) -> Result<bool> {
        Ok(!self.displayed_panes(parent)?.is_empty())
    }

    fn show(&self, parent: &str, review: &Review) -> Result<()> {
        if review.key == CRIT_KEY {
            for pane in self.tmux.find_editor_panes_for_parent(parent)? {
                self.tmux.kill_pane(&pane)?;
            }
            let crit = self
                .crit
                .as_ref()
                .context("No crit review is associated with this agent session")?;
            return show_review_pane(parent, Some(&crit.url), &crit.title, &LiveCritPaneRuntime);
        }

        self.hide(parent)?;
        self.tmux.focus_pane(parent)?;
        self.tmux.open_editor_pane(tmux::EditorPaneSpec {
            parent_pane_id: parent,
            title: &review.label,
            shpool_session: &review.key,
            command: None,
            force_shpool_attach: true,
        })?;
        Ok(())
    }

    fn hide(&self, parent: &str) -> Result<()> {
        for pane in self.tmux.find_crit_panes_for_parent(parent)? {
            self.tmux.close_crit_pane(&pane)?;
        }
        for pane in self.tmux.find_editor_panes_for_parent(parent)? {
            // Killing the pane only detaches the shpool session.
            self.tmux.kill_pane(&pane)?;
        }
        Ok(())
    }

    fn set_labels(&self, parent: &str, queue_text: Option<&str>, count: usize) -> Result<()> {
        match queue_text {
            Some(text) => {
                for pane in self.displayed_panes(parent)? {
                    self.tmux.set_pane_option(&pane, QUEUE_OPTION, text)?;
                }
                set_or_unset(self.tmux.as_ref(), parent, COUNT_OPTION, None)?;
            }
            None => {
                let count = (count > 0).then(|| count.to_string());
                set_or_unset(self.tmux.as_ref(), parent, COUNT_OPTION, count.as_deref())?;
            }
        }
        // The pane border format is evaluated on layout changes only.
        self.tmux
            .run_tmux(&["set-hook", "-R", "-t", parent, "window-layout-changed"])?;
        Ok(())
    }
}

impl LiveQueueRuntime {
    fn session_store_dir(&self) -> Result<PathBuf> {
        self.sessions_dir
            .clone()
            .map(Ok)
            .unwrap_or_else(store::sessions_dir)
    }

    fn persist_queue_state(&self, state: &StoredReviewDocumentQueue) {
        let result = self.session_store_dir().and_then(|sessions_dir| {
            store::set_review_document_queue_from(&sessions_dir, &self.session_id, state)
        });
        if let Err(error) = result {
            tracing::warn!(
                event = "agent.review_queue.state_persist_failed",
                session = %self.session_id,
                error = %error,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use anyhow::{Result, anyhow};
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use crate::commands::agent::review_queue::{QueueRuntime, QueueState, Review};
    use crate::commands::agent::store;
    use crate::commands::agent::test_support::deferred_stop_delegate;
    use crate::commands::agent::types::{Session, SessionStatus, TmuxInfo};
    use crate::infra::tmux;

    use super::{
        EDITORS_OPTION, LAST_OPTION, LiveQueueRuntime, ReviewDocumentQueue, ReviewQueueTmux,
        SHOWN_OPTION, StoredReviewDocumentQueue, import_review_document_queue,
        review_document_queue,
    };

    #[derive(Default)]
    struct FakeReviewQueueTmux {
        calls: AtomicUsize,
        options: Mutex<HashMap<(String, String), String>>,
        pane_alive: Mutex<Option<std::result::Result<bool, String>>>,
        editor_sessions: Mutex<HashSet<String>>,
        displayed: Mutex<HashMap<String, String>>,
    }

    impl FakeReviewQueueTmux {
        fn call_count(&self) -> usize {
            self.calls.load(Ordering::Relaxed)
        }

        fn set_option_value(&self, pane_id: &str, option: &str, value: &str) {
            self.options
                .lock()
                .expect("options should lock")
                .insert((pane_id.to_string(), option.to_string()), value.to_string());
        }

        fn set_pane_alive(&self, alive: std::result::Result<bool, String>) {
            *self.pane_alive.lock().expect("pane status should lock") = Some(alive);
        }

        fn set_editor_alive(&self, session: &str, alive: bool) {
            let mut sessions = self
                .editor_sessions
                .lock()
                .expect("editor session status should lock");
            if alive {
                sessions.insert(session.to_string());
            } else {
                sessions.remove(session);
            }
        }

        fn set_displayed(&self, parent: &str, pane: &str) {
            self.displayed
                .lock()
                .expect("displayed pane state should lock")
                .insert(parent.to_string(), pane.to_string());
        }

        fn option(&self, pane_id: &str, option: &str) -> Option<String> {
            self.options
                .lock()
                .expect("options should lock")
                .get(&(pane_id.to_string(), option.to_string()))
                .cloned()
        }

        fn record_call(&self) {
            self.calls.fetch_add(1, Ordering::Relaxed);
        }
    }

    impl super::ReviewQueueStateReader for FakeReviewQueueTmux {
        fn get_pane_option(&self, pane_id: &str, option: &str) -> Option<String> {
            self.record_call();
            self.option(pane_id, option)
        }

        fn get_pane_option_for_socket(
            &self,
            _socket_path: Option<&str>,
            pane_id: &str,
            option: &str,
        ) -> Option<String> {
            self.record_call();
            self.option(pane_id, option)
        }

        fn is_pane_alive_for_socket(
            &self,
            _socket_path: Option<&str>,
            _pane_id: &str,
        ) -> Result<bool> {
            self.record_call();
            match self
                .pane_alive
                .lock()
                .expect("pane status should lock")
                .clone()
                .unwrap_or(Ok(false))
            {
                Ok(alive) => Ok(alive),
                Err(message) => Err(anyhow!(message)),
            }
        }
    }

    impl ReviewQueueTmux for FakeReviewQueueTmux {
        fn set_pane_option(&self, pane_id: &str, option: &str, value: &str) -> Result<()> {
            self.record_call();
            self.set_option_value(pane_id, option, value);
            Ok(())
        }

        fn run_tmux(&self, args: &[&str]) -> Result<()> {
            self.record_call();
            if args.get(2) == Some(&"-u")
                && let (Some(pane_id), Some(option)) = (args.get(4), args.get(5))
            {
                self.options
                    .lock()
                    .expect("options should lock")
                    .remove(&(pane_id.to_string(), option.to_string()));
            }
            Ok(())
        }

        fn find_crit_panes_for_parent(&self, _parent: &str) -> Result<Vec<String>> {
            self.record_call();
            Ok(Vec::new())
        }

        fn find_editor_panes_for_parent(&self, parent: &str) -> Result<Vec<String>> {
            self.record_call();
            Ok(self
                .displayed
                .lock()
                .expect("displayed pane state should lock")
                .get(parent)
                .cloned()
                .into_iter()
                .collect())
        }

        fn editor_alive(&self, session: &str) -> Result<bool> {
            self.record_call();
            Ok(self
                .editor_sessions
                .lock()
                .expect("editor session status should lock")
                .contains(session))
        }

        fn close_crit_pane(&self, _pane_id: &str) -> Result<()> {
            self.record_call();
            Ok(())
        }

        fn kill_pane(&self, pane_id: &str) -> Result<()> {
            self.record_call();
            self.displayed
                .lock()
                .expect("displayed pane state should lock")
                .retain(|_, displayed| displayed != pane_id);
            Ok(())
        }

        fn focus_pane(&self, _pane_id: &str) -> Result<()> {
            self.record_call();
            Ok(())
        }

        fn open_editor_pane(&self, spec: tmux::EditorPaneSpec<'_>) -> Result<()> {
            self.record_call();
            self.set_displayed(
                spec.parent_pane_id,
                &format!("editor-{}", spec.shpool_session),
            );
            Ok(())
        }
    }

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
    #[case::managed_state_is_preserved_for_ended_sessions(
        SessionStatus::Ended,
        false,
        Some(StoredReviewDocumentQueue::Managed(Some("fixture-review".to_string()))),
        ReviewDocumentQueue::Managed(Some("fixture-review".to_string())),
    )]
    #[case::managed_state_is_preserved_for_archived_sessions(
        SessionStatus::Stopped,
        true,
        Some(StoredReviewDocumentQueue::Managed(Some("fixture-review".to_string()))),
        ReviewDocumentQueue::Managed(Some("fixture-review".to_string())),
    )]
    #[case::missing_state_keeps_unmanaged_behavior(
        SessionStatus::Stopped,
        false,
        None,
        ReviewDocumentQueue::Unmanaged
    )]
    #[case::unavailable_state_matches_its_pane_and_status(
        SessionStatus::Stopped,
        false,
        Some(StoredReviewDocumentQueue::Unavailable {
            pane_id: "%42".to_string(),
            session_status: "stopped".to_string(),
            socket_path: Some("/fixture/tmux.sock".to_string()),
        }),
        ReviewDocumentQueue::Unavailable,
    )]
    #[case::unavailable_state_from_another_server_is_ignored(
        SessionStatus::Stopped,
        false,
        Some(StoredReviewDocumentQueue::Unavailable {
            pane_id: "%42".to_string(),
            session_status: "stopped".to_string(),
            socket_path: Some("/fixture/other.sock".to_string()),
        }),
        ReviewDocumentQueue::Unmanaged,
    )]
    #[case::unavailable_state_from_another_status_is_ignored(
        SessionStatus::Running,
        false,
        Some(StoredReviewDocumentQueue::Unavailable {
            pane_id: "%42".to_string(),
            session_status: "stopped".to_string(),
            socket_path: Some("/fixture/tmux.sock".to_string()),
        }),
        ReviewDocumentQueue::Unmanaged,
    )]
    fn review_document_queue_resolves_persisted_state(
        mut deferred_stop_delegate: Session,
        tmux_info: TmuxInfo,
        #[case] current_status: SessionStatus,
        #[case] archived: bool,
        #[case] stored: Option<StoredReviewDocumentQueue>,
        #[case] expected: ReviewDocumentQueue,
    ) {
        deferred_stop_delegate.tmux_info = Some(tmux_info.clone());
        deferred_stop_delegate.status = current_status;
        if archived {
            deferred_stop_delegate.archived_at = Some(deferred_stop_delegate.updated_at);
        }

        assert_eq!(
            review_document_queue(
                &deferred_stop_delegate,
                stored,
                &FakeReviewQueueTmux::default()
            ),
            expected,
        );
    }

    #[rstest]
    #[case::live_unmanaged_pane(ImportReviewDocumentQueueCase {
        session_status: SessionStatus::Stopped,
        has_tmux_info: true,
        pane_alive: Some(Ok(true)),
        shown: None,
        expected: Some(StoredReviewDocumentQueue::Unmanaged),
        expected_calls: 3,
    })]
    #[case::managed_pane(ImportReviewDocumentQueueCase {
        session_status: SessionStatus::Stopped,
        has_tmux_info: true,
        pane_alive: Some(Ok(false)),
        shown: Some("fixture-review"),
        expected: Some(StoredReviewDocumentQueue::Managed(Some("fixture-review".to_string()))),
        expected_calls: 2,
    })]
    #[case::gone_pane(ImportReviewDocumentQueueCase {
        session_status: SessionStatus::Stopped,
        has_tmux_info: true,
        pane_alive: Some(Ok(false)),
        shown: None,
        expected: Some(StoredReviewDocumentQueue::Unavailable {
            pane_id: "%42".to_string(),
            session_status: "stopped".to_string(),
            socket_path: Some("/fixture/tmux.sock".to_string()),
        }),
        expected_calls: 3,
    })]
    #[case::ended_pane_is_unavailable_when_gone(ImportReviewDocumentQueueCase {
        session_status: SessionStatus::Ended,
        has_tmux_info: true,
        pane_alive: Some(Ok(false)),
        shown: None,
        expected: Some(StoredReviewDocumentQueue::Unavailable {
            pane_id: "%42".to_string(),
            session_status: "ended".to_string(),
            socket_path: Some("/fixture/tmux.sock".to_string()),
        }),
        expected_calls: 3,
    })]
    #[case::tmux_failure(ImportReviewDocumentQueueCase {
        session_status: SessionStatus::Stopped,
        has_tmux_info: true,
        pane_alive: Some(Err("fixture tmux failure".to_string())),
        shown: None,
        expected: None,
        expected_calls: 3,
    })]
    #[case::session_without_pane(ImportReviewDocumentQueueCase {
        session_status: SessionStatus::Stopped,
        has_tmux_info: false,
        pane_alive: None,
        shown: None,
        expected: Some(StoredReviewDocumentQueue::Unmanaged),
        expected_calls: 0,
    })]
    fn import_review_document_queue_uses_injected_tmux_state(
        mut deferred_stop_delegate: Session,
        tmux_info: TmuxInfo,
        #[case] case: ImportReviewDocumentQueueCase,
    ) {
        deferred_stop_delegate.tmux_info = case.has_tmux_info.then_some(tmux_info);
        deferred_stop_delegate.status = case.session_status;
        let tmux = FakeReviewQueueTmux::default();
        if let Some(pane_alive) = case.pane_alive {
            tmux.set_pane_alive(pane_alive);
        }
        if let Some(shown) = case.shown {
            tmux.set_option_value("%42", SHOWN_OPTION, shown);
        }

        let actual = import_review_document_queue(&deferred_stop_delegate, &tmux);

        assert_eq!(
            (actual, tmux.call_count()),
            (case.expected, case.expected_calls),
        );
    }

    struct ImportReviewDocumentQueueCase {
        session_status: SessionStatus,
        has_tmux_info: bool,
        pane_alive: Option<std::result::Result<bool, String>>,
        shown: Option<&'static str>,
        expected: Option<StoredReviewDocumentQueue>,
        expected_calls: usize,
    }

    #[fixture]
    fn sessions_dir() -> TempDir {
        TempDir::new().expect("session store should be created")
    }

    fn runtime(sessions_dir: &TempDir, tmux: Arc<FakeReviewQueueTmux>) -> LiveQueueRuntime {
        LiveQueueRuntime::with_dependencies(
            "fixture-session",
            None,
            Some(sessions_dir.path().to_path_buf()),
            tmux,
        )
    }

    fn persisted_queue(sessions_dir: &TempDir) -> Option<StoredReviewDocumentQueue> {
        store::review_document_queue_from(sessions_dir.path(), "fixture-session")
            .expect("review queue should load")
    }

    #[rstest]
    #[case::registers_managed_editor(true, Some("fixture-review"), StoredReviewDocumentQueue::Managed(Some("fixture-review".to_string())))]
    #[case::clears_queue_without_editors(false, None, StoredReviewDocumentQueue::Unmanaged)]
    fn set_editors_persists_the_queue_state(
        sessions_dir: TempDir,
        #[case] has_editor: bool,
        #[case] shown: Option<&str>,
        #[case] expected: StoredReviewDocumentQueue,
    ) {
        let tmux = Arc::new(FakeReviewQueueTmux::default());
        if let Some(shown) = shown {
            tmux.set_option_value("%42", SHOWN_OPTION, shown);
        }
        let runtime = runtime(&sessions_dir, tmux);
        let editors = if has_editor {
            vec![Review::editor("fixture-review", "Review")]
        } else {
            Vec::new()
        };

        runtime
            .set_editors("%42", &editors)
            .expect("editor state should update");

        assert_eq!(persisted_queue(&sessions_dir), Some(expected));
    }

    #[rstest]
    fn set_state_persists_the_shown_review(sessions_dir: TempDir) {
        let tmux = Arc::new(FakeReviewQueueTmux::default());
        tmux.set_option_value("%42", EDITORS_OPTION, "[]");
        let runtime = runtime(&sessions_dir, tmux);

        runtime
            .set_state(
                "%42",
                &QueueState {
                    shown: Some("fixture-review".to_string()),
                    last: Some("fixture-review".to_string()),
                },
            )
            .expect("queue state should update");

        assert_eq!(
            persisted_queue(&sessions_dir),
            Some(StoredReviewDocumentQueue::Managed(Some(
                "fixture-review".to_string(),
            ))),
        );
    }

    #[rstest]
    fn review_finished_persists_the_next_shown_review(sessions_dir: TempDir) {
        let tmux = Arc::new(FakeReviewQueueTmux::default());
        let editors = vec![
            Review::editor("fixture-finished", "Finished"),
            Review::editor("fixture-next", "Next"),
        ];
        tmux.set_option_value(
            "%42",
            EDITORS_OPTION,
            &serde_json::to_string(&editors).expect("editors should serialize"),
        );
        tmux.set_option_value("%42", SHOWN_OPTION, "fixture-finished");
        tmux.set_option_value("%42", LAST_OPTION, "fixture-finished");
        tmux.set_editor_alive("fixture-next", true);
        tmux.set_displayed("%42", "%editor");
        let runtime = runtime(&sessions_dir, Arc::clone(&tmux));

        crate::commands::agent::review_queue::review_finished(&runtime, "%42", "fixture-finished")
            .expect("finished review should advance the queue");

        assert_eq!(
            (
                persisted_queue(&sessions_dir),
                tmux.option("%42", SHOWN_OPTION)
            ),
            (
                Some(StoredReviewDocumentQueue::Managed(Some(
                    "fixture-next".to_string(),
                ))),
                Some("fixture-next".to_string()),
            ),
        );
    }

    #[rstest]
    fn set_editors_continues_after_persistence_fails(sessions_dir: TempDir) {
        let connection = rusqlite::Connection::open(sessions_dir.path().join("sessions.db"))
            .expect("session database should open");
        drop(connection);
        store::session_store_revision_from(sessions_dir.path())
            .expect("session database schema should initialize");
        let connection = rusqlite::Connection::open(sessions_dir.path().join("sessions.db"))
            .expect("session database should open");
        connection
            .execute_batch(
                "CREATE TRIGGER reject_review_queue
                 BEFORE INSERT ON agent_review_document_queue
                 BEGIN SELECT RAISE(ABORT, 'fixture persistence failure'); END;",
            )
            .expect("test trigger should be created");
        let tmux = Arc::new(FakeReviewQueueTmux::default());
        let runtime = runtime(&sessions_dir, Arc::clone(&tmux));

        let result = runtime.set_editors("%42", &[Review::editor("fixture-review", "Review")]);

        assert_eq!(
            (result.is_ok(), tmux.option("%42", EDITORS_OPTION)),
            (
                true,
                Some("[{\"key\":\"fixture-review\",\"label\":\"Review\"}]".to_string(),),
            ),
        );
    }
}
