use anyhow::{Context, Result};

use super::{CRIT_KEY, QueueRuntime, QueueState, Review, ReviewDocumentQueue};
use crate::commands::agent::crit::toggle::{LiveCritPaneRuntime, show_review_pane};
use crate::commands::agent::store;
use crate::commands::agent::types::{Session, resolve_session_option};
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
    let Some(tmux_info) = session.tmux_info.as_ref() else {
        return ReviewDocumentQueue::Unmanaged;
    };
    let socket_path = tmux_info.socket_path.as_deref();
    let editors = tmux::get_pane_option_for_socket(socket_path, &tmux_info.pane_id, EDITORS_OPTION);
    let shown = tmux::get_pane_option_for_socket(socket_path, &tmux_info.pane_id, SHOWN_OPTION);

    if editors.is_some() || shown.is_some() {
        return ReviewDocumentQueue::Managed(shown);
    }

    if tmux::is_pane_alive_for_socket(socket_path, &tmux_info.pane_id).unwrap_or(false) {
        ReviewDocumentQueue::Unmanaged
    } else {
        ReviewDocumentQueue::Unavailable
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

fn record_review_state(pane_id: &str, shown: Option<&str>) {
    let session_id = resolve_session_option(|option| tmux::get_pane_option(pane_id, option));
    let _ = persist_review_state(
        session_id.as_deref(),
        pane_id,
        shown,
        store::record_review_state,
    );
}

fn record_review_editor_state(pane_id: &str, has_editors: bool) {
    let Some(session_id) = resolve_session_option(|option| tmux::get_pane_option(pane_id, option))
    else {
        return;
    };
    if let Err(error) = store::record_review_editor_state(&session_id, pane_id, has_editors) {
        tracing::warn!(
            event = "agent.review_queue.state_record_failed",
            session = %session_id,
            pane = %pane_id,
            error = %error,
        );
    }
}

fn persist_review_state(
    session_id: Option<&str>,
    pane_id: &str,
    shown: Option<&str>,
    record: impl FnOnce(&str, &str, Option<&str>) -> Result<()>,
) -> Option<()> {
    let session_id = session_id?;
    if let Err(error) = record(session_id, pane_id, shown) {
        tracing::warn!(
            event = "agent.review_queue.state_record_failed",
            session = %session_id,
            pane = %pane_id,
            error = %error,
        );
    }
    Some(())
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
        record_review_editor_state(parent, !editors.is_empty());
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
        record_review_state(parent, state.shown.as_deref());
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
    use rstest::rstest;

    use super::persist_review_state;

    #[rstest]
    #[case::missing_session(None, None, None)]
    #[case::resolved_session(
        Some("fixture-session"),
        Some("fixture-review"),
        Some(("fixture-session", "%7", Some("fixture-review"))),
    )]
    fn persists_review_state_for_session_option(
        #[case] session_id: Option<&str>,
        #[case] shown: Option<&str>,
        #[case] expected: Option<(&str, &str, Option<&str>)>,
    ) {
        let mut recorded = None;
        let persisted =
            persist_review_state(session_id, "%7", shown, |session_id, pane_id, shown| {
                recorded = Some((
                    session_id.to_string(),
                    pane_id.to_string(),
                    shown.map(str::to_string),
                ));
                Ok(())
            });

        let expected_persisted = expected.map(|_| ());
        let expected_recorded = expected.map(|(session_id, pane_id, shown)| {
            (
                session_id.to_string(),
                pane_id.to_string(),
                shown.map(str::to_string),
            )
        });
        assert_eq!(
            (persisted, recorded),
            (expected_persisted, expected_recorded),
        );
    }
}
