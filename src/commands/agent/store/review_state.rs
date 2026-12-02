use anyhow::Result;

use super::{database, sessions_dir};

pub(crate) fn record_review_state(
    session_id: &str,
    pane_id: &str,
    managed: bool,
    shown: Option<&str>,
) -> Result<()> {
    database::record_review_state(&sessions_dir()?, session_id, pane_id, managed, shown)
}
