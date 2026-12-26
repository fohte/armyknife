use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};

use super::super::store;
use super::super::types::SessionStatus;
use super::pause::RETRY_AFTER;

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
    let Some(session_statuses) = statuses_unless_empty(sessions_dir)? else {
        return Ok(Report::default());
    };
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
        remove_if_stale(
            &entry.path(),
            session_id,
            session_statuses.get(session_id),
            dry_run,
            &mut report,
        );
    }

    Ok(report)
}

/// Applies the same rules to the directories of `session_ids` only. Returns the
/// sessions whose directory is to be looked at again, with when: it is still too
/// young to remove, or removing it failed.
pub(super) fn remove_agent_tmpdirs_of(
    root: &Path,
    sessions_dir: &Path,
    session_ids: &[String],
    dry_run: bool,
) -> Result<Vec<(String, SystemTime)>> {
    let Some(session_statuses) = statuses_unless_empty(sessions_dir)? else {
        return Ok(Vec::new());
    };
    let mut left = Vec::new();
    for session_id in session_ids {
        // A separator would make the path name something outside `root`.
        if session_id.contains(std::path::MAIN_SEPARATOR) {
            continue;
        }
        let again_at = remove_if_stale(
            &root.join(format!("{AGENT_TMPDIR_PREFIX}{session_id}")),
            session_id,
            session_statuses.get(session_id),
            dry_run,
            &mut Report::default(),
        );
        left.extend(again_at.map(|at| (session_id.clone(), at)));
    }
    Ok(left)
}

/// `None` when the store is empty, which says nothing about which directories
/// are orphaned.
fn statuses_unless_empty(
    sessions_dir: &Path,
) -> Result<Option<HashMap<String, Option<SessionStatus>>>> {
    let session_statuses = store::all_session_statuses_from(sessions_dir)
        .context("failed to read agent session statuses")?;
    if session_statuses.is_empty() {
        tracing::warn!(
            event = "agent.sweep.agent_tmpdir_cleanup_skipped_empty_store",
            "session store is empty; preserving agent temporary directories"
        );
        return Ok(None);
    }
    Ok(Some(session_statuses))
}

/// Removes `path` if its session's state calls for it. Returns when to look
/// again, for a directory that only age still protects or that could not be
/// removed.
fn remove_if_stale(
    path: &Path,
    session_id: &str,
    status: Option<&Option<SessionStatus>>,
    dry_run: bool,
    report: &mut Report,
) -> Option<SystemTime> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::warn!(
                event = "agent.sweep.agent_tmpdir_metadata_failed",
                path = %path.display(),
                error = %error,
            );
            return SystemTime::now().checked_add(RETRY_AFTER);
        }
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return None;
    }

    if matches!(status, Some(None)) {
        tracing::info!(
            event = "agent.sweep.agent_tmpdir_kept_undecodable_session",
            session = session_id,
        );
    }
    let modified_at = if status.is_none() {
        match metadata.modified() {
            Ok(modified) => Some(modified),
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.agent_tmpdir_mtime_read_failed",
                    path = %path.display(),
                    error = %error,
                );
                None
            }
        }
    } else {
        None
    };
    let cutoff = SystemTime::now()
        .checked_sub(ORPHAN_AGE)
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let Some(reason) = removal_reason(status, modified_at, cutoff) else {
        return modified_at.and_then(|modified| modified.checked_add(ORPHAN_AGE));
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
        return None;
    }

    match fs::remove_dir_all(path) {
        Ok(()) => {
            report.removed += 1;
            None
        }
        Err(error) => {
            tracing::warn!(
                event = "agent.sweep.agent_tmpdir_remove_failed",
                path = %path.display(),
                error = %error,
            );
            SystemTime::now().checked_add(RETRY_AFTER)
        }
    }
}

fn removal_reason(
    status: Option<&Option<SessionStatus>>,
    modified_at: Option<SystemTime>,
    cutoff: SystemTime,
) -> Option<&'static str> {
    match status {
        Some(Some(SessionStatus::Ended)) => Some("ended_session"),
        Some(_) => None,
        None => modified_at
            .filter(|modified| *modified < cutoff)
            .map(|_| "missing_session_record"),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File, FileTimes};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    use chrono::Utc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::{Report, remove_agent_tmpdirs_of, remove_stale_agent_tmpdirs};
    use crate::commands::agent::store::{self, save_session_to};
    use crate::commands::agent::types::{Engine, Session, SessionStatus};

    #[fixture]
    fn dirs() -> (TempDir, TempDir) {
        (
            TempDir::new().expect("temporary root"),
            TempDir::new().expect("temporary session store"),
        )
    }

    fn create_agent_tmpdir(root: &TempDir, session_id: &str) -> PathBuf {
        let path = root.path().join(format!("agent-{session_id}"));
        fs::create_dir(&path).expect("agent temporary directory");
        path
    }

    fn cleanup_at(root: &TempDir, sessions_dir: &Path, dry_run: bool) -> Report {
        remove_stale_agent_tmpdirs(root.path(), sessions_dir, dry_run).expect("cleanup")
    }

    fn cleanup(root: &TempDir, sessions_dir: &TempDir, dry_run: bool) -> Report {
        cleanup_at(root, sessions_dir.path(), dry_run)
    }

    fn seed_unrelated_session(sessions_dir: &TempDir) {
        // A populated store is required to exercise the age-based orphan cleanup path.
        save_session_to(
            sessions_dir.path(),
            &make_session("other-session", SessionStatus::Running),
        )
        .expect("save session");
    }

    fn age_tmpdir(path: &Path) {
        File::open(path)
            .expect("open temporary directory")
            .set_times(
                FileTimes::new()
                    .set_modified(SystemTime::now() - Duration::from_secs(48 * 60 * 60)),
            )
            .expect("set old mtime");
    }

    fn make_session(id: &str, status: SessionStatus) -> Session {
        let timestamp = Utc::now();
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: id.to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/tmp"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status,
            created_at: timestamp,
            updated_at: timestamp,
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: Default::default(),
            pending_agent_task_ids: Default::default(),
            pending_permission_agent_ids: Default::default(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            agent_status: None,
            agent_status_clear_pending: false,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[rstest]
    fn removes_tmpdir_for_ended_session(dirs: (TempDir, TempDir)) {
        let (root, sessions_dir) = dirs;
        let session_id = "session-ended";
        let tmpdir = create_agent_tmpdir(&root, session_id);
        save_session_to(
            sessions_dir.path(),
            &make_session(session_id, SessionStatus::Ended),
        )
        .expect("save session");

        assert_eq!(
            (cleanup(&root, &sessions_dir, false), tmpdir.exists()),
            (
                Report {
                    removed: 1,
                    would_remove: 0,
                },
                false,
            ),
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running)]
    #[case::waiting_input(SessionStatus::WaitingInput)]
    #[case::stopped(SessionStatus::Stopped)]
    #[case::failed(SessionStatus::Failed)]
    #[case::paused(SessionStatus::Paused)]
    fn preserves_tmpdir_for_live_session(dirs: (TempDir, TempDir), #[case] status: SessionStatus) {
        let (root, sessions_dir) = dirs;
        let tmpdir = create_agent_tmpdir(&root, "session-live");
        save_session_to(sessions_dir.path(), &make_session("session-live", status))
            .expect("save session");

        assert_eq!(
            (cleanup(&root, &sessions_dir, false), tmpdir.exists()),
            (Default::default(), true)
        );
    }

    #[rstest]
    fn preserves_tmpdir_when_session_row_cannot_be_decoded(dirs: (TempDir, TempDir)) {
        let (root, sessions_dir) = dirs;
        let session_id = "session-undecodable";
        let tmpdir = create_agent_tmpdir(&root, session_id);
        save_session_to(
            sessions_dir.path(),
            &make_session(session_id, SessionStatus::Ended),
        )
        .expect("save session");
        store::open_connection(sessions_dir.path())
            .expect("open store")
            .execute(
                "UPDATE sessions SET data = '{' WHERE session_id = ?1",
                [session_id],
            )
            .expect("corrupt stored session");

        assert_eq!(
            (cleanup(&root, &sessions_dir, false), tmpdir.exists()),
            (Default::default(), true)
        );
    }

    #[rstest]
    fn removes_old_tmpdir_without_a_session_row(dirs: (TempDir, TempDir)) {
        let (root, sessions_dir) = dirs;
        let tmpdir = create_agent_tmpdir(&root, "untracked-session");
        seed_unrelated_session(&sessions_dir);
        age_tmpdir(&tmpdir);

        assert_eq!(
            (cleanup(&root, &sessions_dir, false), tmpdir.exists()),
            (
                Report {
                    removed: 1,
                    would_remove: 0,
                },
                false,
            ),
        );
    }

    #[rstest]
    fn preserves_recent_tmpdir_without_a_session_row(dirs: (TempDir, TempDir)) {
        let (root, sessions_dir) = dirs;
        let tmpdir = create_agent_tmpdir(&root, "recent-untracked-session");
        seed_unrelated_session(&sessions_dir);

        assert_eq!(
            (cleanup(&root, &sessions_dir, false), tmpdir.exists()),
            (Default::default(), true)
        );
    }

    #[rstest]
    fn preserves_regular_file_with_agent_tmpdir_name(dirs: (TempDir, TempDir)) {
        let (root, sessions_dir) = dirs;
        let file = root.path().join("agent-regular-file");
        fs::write(&file, b"preserve").expect("regular file");
        seed_unrelated_session(&sessions_dir);

        assert_eq!(
            (cleanup(&root, &sessions_dir, false), file.is_file()),
            (Default::default(), true)
        );
    }

    #[cfg(unix)]
    #[rstest]
    fn preserves_symlink_with_agent_tmpdir_name(dirs: (TempDir, TempDir)) {
        use std::os::unix::fs::symlink;

        let (root, sessions_dir) = dirs;
        let target = root.path().join("target-directory");
        let link = root.path().join("agent-symlink");
        fs::create_dir(&target).expect("target directory");
        symlink(&target, &link).expect("symlink");
        seed_unrelated_session(&sessions_dir);

        assert_eq!(
            (
                cleanup(&root, &sessions_dir, false),
                link.is_symlink(),
                target.is_dir()
            ),
            (Default::default(), true, true),
        );
    }

    #[rstest]
    #[case::missing_store(false)]
    #[case::empty_store(true)]
    fn preserves_old_tmpdirs_when_store_has_no_rows(
        dirs: (TempDir, TempDir),
        #[case] store_exists: bool,
    ) {
        let (root, sessions_dir) = dirs;
        let tmpdir = create_agent_tmpdir(&root, "unrecorded-paused-session");
        age_tmpdir(&tmpdir);
        let store_path = if store_exists {
            sessions_dir.path().to_path_buf()
        } else {
            sessions_dir.path().join("missing-store")
        };

        assert_eq!(
            (cleanup_at(&root, &store_path, false), tmpdir.exists()),
            (Report::default(), true),
        );
    }

    #[rstest]
    fn applies_the_same_rules_to_the_named_sessions_only(dirs: (TempDir, TempDir)) {
        let (root, sessions_dir) = dirs;
        let ended = create_agent_tmpdir(&root, "session-ended");
        let unnamed = create_agent_tmpdir(&root, "session-unnamed");
        let recent = create_agent_tmpdir(&root, "session-deleted");
        for session_id in ["session-ended", "session-unnamed"] {
            save_session_to(
                sessions_dir.path(),
                &make_session(session_id, SessionStatus::Ended),
            )
            .expect("save session");
        }
        let modified = fs::metadata(&recent)
            .and_then(|metadata| metadata.modified())
            .expect("directory mtime");
        let named =
            ["session-ended", "session-deleted", "session-without-tmpdir"].map(str::to_string);

        let left = remove_agent_tmpdirs_of(root.path(), sessions_dir.path(), &named, false)
            .expect("cleanup");

        assert_eq!(
            (left, ended.exists(), unnamed.exists(), recent.exists()),
            (
                vec![(
                    "session-deleted".to_string(),
                    modified + Duration::from_secs(24 * 60 * 60),
                )],
                false,
                true,
                true,
            ),
        );
    }

    #[cfg(unix)]
    #[rstest]
    fn looks_again_at_a_tmpdir_that_could_not_be_removed(dirs: (TempDir, TempDir)) {
        use std::os::unix::fs::PermissionsExt;

        let (root, sessions_dir) = dirs;
        let tmpdir = create_agent_tmpdir(&root, "session-ended");
        save_session_to(
            sessions_dir.path(),
            &make_session("session-ended", SessionStatus::Ended),
        )
        .expect("save session");
        let set_mode = |mode| {
            fs::set_permissions(root.path(), fs::Permissions::from_mode(mode)).expect("set mode");
        };
        // Entries of a read-only directory cannot be removed.
        set_mode(0o500);
        let started = SystemTime::now();

        let left = remove_agent_tmpdirs_of(
            root.path(),
            sessions_dir.path(),
            &["session-ended".to_string()],
            false,
        );

        set_mode(0o700);
        let later: Vec<_> = left
            .expect("cleanup")
            .into_iter()
            .map(|(session_id, again_at)| (session_id, again_at > started))
            .collect();
        assert_eq!(
            (later, tmpdir.exists()),
            (vec![("session-ended".to_string(), true)], true),
        );
    }

    #[rstest]
    fn dry_run_reports_tmpdirs_without_removing_them(dirs: (TempDir, TempDir)) {
        let (root, sessions_dir) = dirs;
        let session_id = "session-dry-run";
        let tmpdir = create_agent_tmpdir(&root, session_id);
        save_session_to(
            sessions_dir.path(),
            &make_session(session_id, SessionStatus::Ended),
        )
        .expect("save session");

        assert_eq!(
            (cleanup(&root, &sessions_dir, true), tmpdir.exists()),
            (
                Report {
                    removed: 0,
                    would_remove: 1,
                },
                true,
            ),
        );
    }
}
