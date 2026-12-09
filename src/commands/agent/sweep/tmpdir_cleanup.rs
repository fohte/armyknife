use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};

use super::super::store;
use super::super::types::SessionStatus;

const AGENT_TMPDIR_PREFIX: &str = "agent-";
const ORPHAN_AGE: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Report {
    pub removed: usize,
    pub would_remove: usize,
}

pub(super) fn remove_stale_agent_tmpdirs(
    root: &Path,
    sessions_dir: &Path,
    dry_run: bool,
) -> Result<Report> {
    let session_statuses = store::all_session_statuses_from(sessions_dir)
        .context("failed to read agent session statuses")?;
    let cutoff = SystemTime::now()
        .checked_sub(ORPHAN_AGE)
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let mut report = Report::default();

    for entry in fs::read_dir(root).with_context(|| {
        format!(
            "failed to scan agent temporary directory root `{}`",
            root.display()
        )
    })? {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.agent_tmpdir_entry_read_failed",
                    error = %error,
                );
                continue;
            }
        };
        let file_name = entry.file_name();
        let Some(session_id) = file_name
            .to_str()
            .and_then(|name| name.strip_prefix(AGENT_TMPDIR_PREFIX))
            .filter(|session_id| !session_id.is_empty())
        else {
            continue;
        };
        let path = entry.path();
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.agent_tmpdir_metadata_failed",
                    path = %path.display(),
                    error = %error,
                );
                continue;
            }
        };
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            continue;
        }

        let reason = match session_statuses.get(session_id) {
            Some(Some(SessionStatus::Ended)) => Some("ended_session"),
            Some(Some(_)) => None,
            Some(None) => {
                tracing::info!(
                    event = "agent.sweep.agent_tmpdir_kept_undecodable_session",
                    session = session_id,
                );
                None
            }
            None => match metadata.modified() {
                Ok(modified) if modified < cutoff => Some("missing_session_record"),
                Ok(_) => None,
                Err(error) => {
                    tracing::warn!(
                        event = "agent.sweep.agent_tmpdir_mtime_read_failed",
                        path = %path.display(),
                        error = %error,
                    );
                    None
                }
            },
        };
        let Some(reason) = reason else {
            continue;
        };

        tracing::info!(
            event = "agent.sweep.agent_tmpdir_cleanup_candidate",
            session = session_id,
            path = %path.display(),
            reason,
            dry_run,
        );
        if dry_run {
            eprintln!(
                "[armyknife] agent sweep: would remove {} ({reason})",
                path.display(),
            );
            report.would_remove += 1;
            continue;
        }

        match fs::remove_dir_all(&path) {
            Ok(()) => report.removed += 1,
            Err(error) => tracing::warn!(
                event = "agent.sweep.agent_tmpdir_remove_failed",
                path = %path.display(),
                error = %error,
            ),
        }
    }

    Ok(report)
}
