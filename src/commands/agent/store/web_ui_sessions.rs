use std::path::Path;

use anyhow::Result;

use super::{database, sort_sessions};
use crate::commands::agent::types::Session;

pub(crate) fn list_sessions_with_web_ui_registrations_from(
    sessions_dir: &Path,
) -> Result<Vec<Session>> {
    let mut sessions = database::sessions_with_web_ui_registrations(sessions_dir)?;
    sort_sessions(&mut sessions);
    Ok(sessions)
}
