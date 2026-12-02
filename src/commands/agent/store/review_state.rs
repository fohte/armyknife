use anyhow::Result;

use super::{database, sessions_dir};

pub(crate) fn load_review_state(session_id: &str) -> Result<Option<database::ReviewState>> {
    database::load_review_state(&sessions_dir()?, session_id)
}

pub(crate) fn record_review_state(
    session_id: &str,
    pane_id: &str,
    shown: Option<&str>,
) -> Result<()> {
    database::record_review_state(&sessions_dir()?, session_id, pane_id, shown)
}

pub(crate) fn record_review_editor_state(
    session_id: &str,
    pane_id: &str,
    has_editors: bool,
) -> Result<()> {
    database::record_review_editor_state(&sessions_dir()?, session_id, pane_id, has_editors)
}
