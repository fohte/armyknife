use anyhow::{Context, Result};

use super::{CRIT_KEY, QueueRuntime, QueueState, Review, ReviewDocumentQueue};
use crate::commands::agent::crit::toggle::{LiveCritPaneRuntime, show_review_pane};
use crate::commands::agent::store;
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
}

pub(crate) fn review_document_queue(session: &Session) -> ReviewDocumentQueue {
    review_document_queue_with_state_reader(session, store::load_review_state)
}

pub(crate) fn review_document_queue_with_state_reader(
    session: &Session,
    load_review_state: impl FnOnce(&str) -> anyhow::Result<Option<store::ReviewState>>,
) -> ReviewDocumentQueue {
    let Some(tmux_info) = session.tmux_info.as_ref() else {
        return ReviewDocumentQueue::Unmanaged;
    };
    if session.archived_at.is_some() || session.status == SessionStatus::Ended {
        return ReviewDocumentQueue::Unavailable;
    }
    let review_state = match load_review_state(&session.session_id) {
        Ok(state) => state,
        Err(error) => {
            tracing::warn!(
                event = "agent.review_queue.state_load_failed",
                session = %session.session_id,
                error = %error,
            );
            return ReviewDocumentQueue::Unavailable;
        }
    };

    review_document_queue_for_state(&tmux_info.pane_id, review_state)
}

fn review_document_queue_for_state(
    current_pane_id: &str,
    review_state: Option<store::ReviewState>,
) -> ReviewDocumentQueue {
    match review_state {
        Some(state)
            if state.pane_id == current_pane_id && (state.has_editors || state.shown.is_some()) =>
        {
            ReviewDocumentQueue::Managed(state.shown)
        }
        _ => ReviewDocumentQueue::Unmanaged,
    }
}

impl LiveQueueRuntime {
    pub(crate) fn without_crit() -> Self {
        Self { crit: None }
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
        Self { crit }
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

fn record_review_state(
    pane_id: &str,
    read_option: impl Fn(&str, &str) -> Option<String>,
    record: impl FnOnce(&str, &str) -> Result<()>,
) {
    let Some(session_id) = resolve_session_option(|option| read_option(pane_id, option)) else {
        return;
    };
    if let Err(error) = record(&session_id, pane_id) {
        tracing::warn!(
            event = "agent.review_queue.state_record_failed",
            session = %session_id,
            pane = %pane_id,
            error = %error,
        );
    }
}

impl QueueRuntime for LiveQueueRuntime {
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
        record_review_state(parent, tmux::get_pane_option, |session_id, pane_id| {
            store::record_review_editor_state(session_id, pane_id, !editors.is_empty())
        });
        Ok(())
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
        record_review_state(parent, tmux::get_pane_option, |session_id, pane_id| {
            store::record_review_state(session_id, pane_id, state.shown.as_deref())
        });
        set_or_unset(parent, LAST_OPTION, state.last.as_deref())?;
        Ok(())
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

#[cfg(test)]
mod tests {
    use rstest::{fixture, rstest};

    use super::{
        ReviewDocumentQueue, record_review_state, review_document_queue_with_state_reader,
    };
    use crate::commands::agent::store::ReviewState;
    use crate::commands::agent::types::{Session, SessionStatus, TMUX_SESSION_OPTION, TmuxInfo};

    #[fixture]
    fn session() -> Session {
        crate::commands::agent::test_support::deferred_stop_delegate()
    }

    #[rstest]
    #[case::missing_session(None, None)]
    #[case::resolved_session(Some("fixture-session"), Some(("fixture-session", "%7")))]
    fn records_review_state_only_when_session_option_resolves(
        #[case] session_id: Option<&str>,
        #[case] expected: Option<(&str, &str)>,
    ) {
        let mut recorded = None;
        record_review_state(
            "%7",
            |_, option| {
                if option == TMUX_SESSION_OPTION {
                    session_id.map(str::to_string)
                } else {
                    None
                }
            },
            |session_id, pane_id| {
                recorded = Some((session_id.to_string(), pane_id.to_string()));
                Ok(())
            },
        );

        let expected =
            expected.map(|(session_id, pane_id)| (session_id.to_string(), pane_id.to_string()));
        assert_eq!(recorded, expected);
    }

    #[rstest]
    #[case::missing_state(
        None,
        SessionStatus::Running,
        false,
        true,
        ReviewDocumentQueue::Unmanaged
    )]
    #[case::different_pane(Some(("%7", true, None)), SessionStatus::Running, false, true, ReviewDocumentQueue::Unmanaged)]
    #[case::empty_state(Some(("%8", false, None)), SessionStatus::Running, false, true, ReviewDocumentQueue::Unmanaged)]
    #[case::registered_editor(Some(("%8", true, None)), SessionStatus::Running, false, true, ReviewDocumentQueue::Managed(None))]
    #[case::shown_review(Some(("%8", false, Some("fixture-review"))), SessionStatus::Running, false, true, ReviewDocumentQueue::Managed(Some("fixture-review".to_string())))]
    #[case::ended_session(Some(("%8", true, None)), SessionStatus::Ended, false, true, ReviewDocumentQueue::Unavailable)]
    #[case::archived_session(Some(("%8", true, None)), SessionStatus::Running, true, true, ReviewDocumentQueue::Unavailable)]
    #[case::missing_tmux_info(
        None,
        SessionStatus::Running,
        false,
        false,
        ReviewDocumentQueue::Unmanaged
    )]
    #[case::ended_without_tmux_info(
        None,
        SessionStatus::Ended,
        false,
        false,
        ReviewDocumentQueue::Unmanaged
    )]
    fn resolves_review_document_queue_from_session_store_state(
        mut session: Session,
        #[case] state: Option<(&str, bool, Option<&str>)>,
        #[case] status: SessionStatus,
        #[case] archived: bool,
        #[case] has_tmux_info: bool,
        #[case] expected: ReviewDocumentQueue,
    ) {
        session.status = status;
        session.archived_at = archived.then(chrono::Utc::now);
        session.tmux_info = has_tmux_info.then(|| TmuxInfo {
            session_name: "fixture-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%8".to_string(),
            socket_path: None,
        });

        let actual = review_document_queue_with_state_reader(&session, |_| {
            Ok(state.map(|(pane_id, has_editors, shown)| ReviewState {
                pane_id: pane_id.to_string(),
                has_editors,
                shown: shown.map(str::to_string),
            }))
        });

        assert_eq!(actual, expected);
    }

    #[rstest]
    fn returns_unavailable_when_review_state_cannot_be_loaded(mut session: Session) {
        session.tmux_info = Some(TmuxInfo {
            session_name: "fixture-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%8".to_string(),
            socket_path: None,
        });

        let actual = review_document_queue_with_state_reader(&session, |_| {
            Err(anyhow::anyhow!("fixture error"))
        });

        assert_eq!(actual, ReviewDocumentQueue::Unavailable);
    }
}
