use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};
use uuid::Uuid;

use super::super::bg_storage;
use crate::shared::cache;
use crate::shared::file_lock::LockedFile;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct UndeliveredNotification {
    pub task_id: String,
    pub message: String,
    pub peer_out_message_id: Option<i64>,
}

pub(super) fn root_dir() -> Result<PathBuf> {
    let base_dir = cache::base_dir().context("Unable to determine cache directory")?;
    Ok(base_dir.join("agent-bg").join("undelivered"))
}

fn session_dir(root: &Path, session_id: &str) -> PathBuf {
    bg_storage::session_dir(root, session_id)
}

fn message_path(root: &Path, session_id: &str, task_id: &str) -> Result<PathBuf> {
    let task_id = bg_storage::task_id(task_id)?;
    Ok(session_dir(root, session_id).join(task_id.to_string()))
}

fn peer_out_message_id_path(root: &Path, session_id: &str, task_id: &str) -> Result<PathBuf> {
    Ok(message_path(root, session_id, task_id)?.with_extension("peer-out-message-id"))
}

pub(super) fn save(session_id: &str, task_id: &str, message: &str) -> Result<()> {
    save_in(&root_dir()?, session_id, task_id, message)
}

pub(super) fn save_with_peer_out_message_id_in(
    root: &Path,
    session_id: &str,
    task_id: &str,
    message: &str,
    peer_out_message_id: i64,
) -> Result<()> {
    save_in(root, session_id, task_id, message)?;
    let metadata_path = peer_out_message_id_path(root, session_id, task_id)?;
    bg_storage::write_atomic(&metadata_path, |file| {
        file.write_all(peer_out_message_id.to_string().as_bytes())?;
        Ok(())
    })
}

pub(super) fn save_in(root: &Path, session_id: &str, task_id: &str, message: &str) -> Result<()> {
    let path = message_path(root, session_id, task_id)?;
    let dir = path
        .parent()
        .context("undelivered notification path has no parent directory")?;
    bg_storage::create_dir_secure(root)?;
    bg_storage::create_dir_secure(dir).with_context(|| {
        format!(
            "failed to create undelivered notification directory: {}",
            dir.display()
        )
    })?;

    bg_storage::write_atomic(&path, |file| {
        file.write_all(message.as_bytes())?;
        Ok(())
    })
}

/// Hands the messages saved for `from` over to `to`, keeping their save times.
/// Returns whether there were any.
///
/// Does not wait for the redelivery lock: its holder can be waiting for the wake
/// lock that a rewind holds while calling this.
pub(super) fn move_all_in(root: &Path, from: &str, to: &str) -> Result<bool> {
    let task_ids = pending_ids_since_in(root, from, SystemTime::UNIX_EPOCH)?;
    if task_ids.is_empty() {
        return Ok(false);
    }
    bg_storage::create_dir_secure(&session_dir(root, to))?;
    for task_id in &task_ids {
        // The metadata goes first, so that no redelivery loads the message without it.
        rename_if_exists(
            &peer_out_message_id_path(root, from, task_id)?,
            &peer_out_message_id_path(root, to, task_id)?,
        )?;
        rename_if_exists(
            &message_path(root, from, task_id)?,
            &message_path(root, to, task_id)?,
        )?;
    }
    Ok(true)
}

fn rename_if_exists(from: &Path, to: &Path) -> Result<()> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error)
            .with_context(|| format!("failed to move {} to {}", from.display(), to.display())),
    }
}

pub(super) fn try_lock_session(session_id: &str) -> Result<Option<LockedFile>> {
    try_lock_session_in(&root_dir()?, session_id)
}

fn try_lock_session_in(root: &Path, session_id: &str) -> Result<Option<LockedFile>> {
    let dir = session_dir(root, session_id);
    if !dir.is_dir() {
        return Ok(None);
    }
    let lock_path = dir.join(".redelivery.lock");
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&lock_path)
        .with_context(|| format!("failed to open redelivery lock: {}", lock_path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(LockedFile::new(file))),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error)
            .with_context(|| format!("failed to lock redelivery session: {}", lock_path.display())),
    }
}

#[cfg(not(test))]
pub(super) fn has_pending(session_id: &str) -> Result<bool> {
    has_pending_in(&root_dir()?, session_id)
}

pub(super) fn has_task(session_id: &str, task_id: &str) -> Result<bool> {
    has_task_in(&root_dir()?, session_id, task_id)
}

fn has_task_in(root: &Path, session_id: &str, task_id: &str) -> Result<bool> {
    let path = message_path(root, session_id, task_id)?;
    match fs::metadata(&path) {
        Ok(metadata) => Ok(metadata.is_file()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| {
            format!(
                "failed to stat undelivered notification: {}",
                path.display()
            )
        }),
    }
}

fn has_pending_in(root: &Path, session_id: &str) -> Result<bool> {
    Ok(!pending_ids_since_in(root, session_id, SystemTime::UNIX_EPOCH)?.is_empty())
}

/// The task IDs of the messages saved at or after `since`.
pub(super) fn pending_ids_since_in(
    root: &Path,
    session_id: &str,
    since: SystemTime,
) -> Result<BTreeSet<String>> {
    let dir = session_dir(root, session_id);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read {}", dir.display()));
        }
    };

    let mut ids = BTreeSet::new();
    for entry in entries {
        let entry =
            entry.with_context(|| format!("failed to read an entry in {}", dir.display()))?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if Uuid::parse_str(&name).is_err() {
            continue;
        }
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            // A redelivery can remove a message during the scan.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("failed to stat {}", entry.path().display()));
            }
        };
        if metadata.is_file() && metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH) >= since {
            ids.insert(name);
        }
    }
    Ok(ids)
}

pub(super) fn load_all(session_id: &str) -> Result<Vec<UndeliveredNotification>> {
    load_all_in(&root_dir()?, session_id)
}

fn load_all_in(root: &Path, session_id: &str) -> Result<Vec<UndeliveredNotification>> {
    let dir = session_dir(root, session_id);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read {}", dir.display()));
        }
    };

    let mut notifications = Vec::new();
    for entry in entries {
        let entry =
            entry.with_context(|| format!("failed to read an entry in {}", dir.display()))?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let Some(task_id) = entry
            .file_name()
            .to_str()
            .and_then(|name| Uuid::parse_str(name).ok())
            .map(|id| id.to_string())
        else {
            continue;
        };
        let path = entry.path();
        let modified = entry
            .metadata()?
            .modified()
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let message = fs::read_to_string(&path).with_context(|| {
            format!(
                "failed to read undelivered notification: {}",
                path.display()
            )
        })?;
        notifications.push((
            modified,
            UndeliveredNotification {
                peer_out_message_id: read_peer_out_message_id(root, session_id, &task_id)?,
                task_id,
                message,
            },
        ));
    }
    notifications.sort_by(|(left_modified, left), (right_modified, right)| {
        left_modified
            .cmp(right_modified)
            .then_with(|| left.task_id.cmp(&right.task_id))
    });
    Ok(notifications
        .into_iter()
        .map(|(_, notification)| notification)
        .collect())
}

pub(super) fn remove(session_id: &str, task_id: &str) -> Result<()> {
    remove_in(&root_dir()?, session_id, task_id)
}

fn remove_in(root: &Path, session_id: &str, task_id: &str) -> Result<()> {
    let path = message_path(root, session_id, task_id)?;
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| {
            format!(
                "failed to remove undelivered notification: {}",
                path.display()
            )
        }),
    }?;
    let metadata_path = peer_out_message_id_path(root, session_id, task_id)?;
    match fs::remove_file(&metadata_path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| {
            format!(
                "failed to remove peer message metadata: {}",
                metadata_path.display()
            )
        }),
    }
}

fn read_peer_out_message_id(root: &Path, session_id: &str, task_id: &str) -> Result<Option<i64>> {
    let path = peer_out_message_id_path(root, session_id, task_id)?;
    match fs::read_to_string(&path) {
        Ok(id) => {
            id.trim().parse().map(Some).with_context(|| {
                format!("failed to parse peer message metadata: {}", path.display())
            })
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error)
            .with_context(|| format!("failed to read peer message metadata: {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;
    use rstest::{fixture, rstest};
    use std::time::Duration;
    use tempfile::TempDir;

    const SESSION_ID: &str = "fixture-session";
    const TASK_ID: &str = "a1b2c3d4-e5f6-4789-8abc-def012345678";

    #[fixture]
    fn root() -> (TempDir, PathBuf) {
        let temp_dir = TempDir::new().expect("temporary directory should be created");
        let root = temp_dir.path().join("agent-bg").join("undelivered");
        (temp_dir, root)
    }

    #[rstest]
    #[case::saved_before_the_cutoff(99, false)]
    #[case::saved_at_the_cutoff(100, true)]
    #[case::saved_after_the_cutoff(101, true)]
    fn has_pending_since_compares_save_time_with_the_cutoff(
        #[case] saved_at_secs: u64,
        #[case] expected: bool,
    ) {
        let (_temp_dir, root) = root();
        save_in(&root, SESSION_ID, TASK_ID, "fixture message")
            .expect("notification should be saved");
        File::options()
            .write(true)
            .open(message_path(&root, SESSION_ID, TASK_ID).expect("path should be valid"))
            .expect("notification should open")
            .set_times(
                std::fs::FileTimes::new()
                    .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(saved_at_secs)),
            )
            .expect("timestamp should be set");

        let expected = if expected {
            BTreeSet::from([TASK_ID.to_string()])
        } else {
            BTreeSet::new()
        };
        assert_eq!(
            pending_ids_since_in(
                &root,
                SESSION_ID,
                SystemTime::UNIX_EPOCH + Duration::from_secs(100),
            )
            .expect("pending scan should succeed"),
            expected,
        );
    }

    #[test]
    fn saves_notification_under_session_scoped_task_id() {
        let (_temp_dir, root) = root();
        let message = "<background-task-complete>fixture</background-task-complete>";

        save_in(&root, SESSION_ID, TASK_ID, message).expect("notification should be saved");

        let saved_path = message_path(&root, SESSION_ID, TASK_ID).expect("path should be valid");
        let actual = (
            saved_path.clone(),
            fs::read_to_string(saved_path).expect("notification should be readable"),
            has_pending_in(&root, SESSION_ID).expect("pending scan should succeed"),
            load_all_in(&root, SESSION_ID).expect("notifications should be loadable"),
        );
        assert_eq!(
            actual,
            (
                root.join(crate::shared::hex::encode(SESSION_ID.as_bytes()))
                    .join(TASK_ID),
                message.to_string(),
                true,
                vec![UndeliveredNotification {
                    task_id: TASK_ID.to_string(),
                    message: message.to_string(),
                    peer_out_message_id: None,
                }],
            ),
        );
    }

    #[test]
    fn saves_peer_out_message_id_for_successful_redelivery() {
        let (_temp_dir, root) = root();
        save_with_peer_out_message_id_in(&root, SESSION_ID, TASK_ID, "fixture peer message", 42)
            .expect("peer message metadata should be saved");

        assert_eq!(
            load_all_in(&root, SESSION_ID).expect("notification should load"),
            vec![UndeliveredNotification {
                task_id: TASK_ID.to_string(),
                message: "fixture peer message".to_string(),
                peer_out_message_id: Some(42),
            }],
        );

        remove_in(&root, SESSION_ID, TASK_ID).expect("notification should be removed");

        assert_eq!(
            (
                load_all_in(&root, SESSION_ID).expect("notification should load"),
                peer_out_message_id_path(&root, SESSION_ID, TASK_ID)
                    .expect("metadata path should be valid")
                    .exists(),
            ),
            (Vec::new(), false),
        );
    }

    #[test]
    fn moved_notifications_keep_their_save_time_and_metadata() {
        let (_temp_dir, root) = root();
        save_with_peer_out_message_id_in(&root, SESSION_ID, TASK_ID, "fixture peer message", 42)
            .expect("notification should be saved");
        let saved_at = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
        File::options()
            .write(true)
            .open(message_path(&root, SESSION_ID, TASK_ID).expect("path should be valid"))
            .expect("notification should open")
            .set_times(std::fs::FileTimes::new().set_modified(saved_at))
            .expect("timestamp should be set");

        let moved = move_all_in(&root, SESSION_ID, "fixture-replacement")
            .expect("notification should move");

        assert_eq!(
            (
                moved,
                load_all_in(&root, SESSION_ID).expect("notifications should load"),
                load_all_in(&root, "fixture-replacement").expect("notifications should load"),
                fs::metadata(
                    message_path(&root, "fixture-replacement", TASK_ID)
                        .expect("path should be valid")
                )
                .and_then(|metadata| metadata.modified())
                .expect("moved notification should have a save time"),
            ),
            (
                true,
                Vec::new(),
                vec![UndeliveredNotification {
                    task_id: TASK_ID.to_string(),
                    message: "fixture peer message".to_string(),
                    peer_out_message_id: Some(42),
                }],
                saved_at,
            ),
        );
    }

    #[test]
    fn loads_notifications_in_save_order() {
        let (_temp_dir, root) = root();
        let earlier_task_id = "a1b2c3d4-e5f6-4789-8abc-def012345678";
        let later_task_id = "b2c3d4e5-f607-489a-bcde-f0123456789a";
        save_in(&root, SESSION_ID, later_task_id, "later message")
            .expect("later notification should be saved");
        save_in(&root, SESSION_ID, earlier_task_id, "earlier message")
            .expect("earlier notification should be saved");
        let directory = session_dir(&root, SESSION_ID);
        File::options()
            .write(true)
            .open(directory.join(later_task_id))
            .expect("later notification should open")
            .set_times(
                std::fs::FileTimes::new()
                    .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(2)),
            )
            .expect("later timestamp should be set");
        File::options()
            .write(true)
            .open(directory.join(earlier_task_id))
            .expect("earlier notification should open")
            .set_times(
                std::fs::FileTimes::new()
                    .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1)),
            )
            .expect("earlier timestamp should be set");

        let actual = load_all_in(&root, SESSION_ID)
            .expect("notifications should be loadable")
            .into_iter()
            .map(|notification| (notification.task_id, notification.message))
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            vec![
                (earlier_task_id.to_string(), "earlier message".to_string()),
                (later_task_id.to_string(), "later message".to_string()),
            ],
        );
    }

    #[test]
    fn holds_only_one_redelivery_lock_per_session() {
        let (_temp_dir, root) = root();
        save_in(&root, SESSION_ID, TASK_ID, "fixture message")
            .expect("notification should be saved");

        let first_lock = try_lock_session_in(&root, SESSION_ID)
            .expect("first lock should be acquired")
            .expect("first lock should be available");
        let cloned_file = first_lock.try_clone().expect("lock file should clone");
        let second_lock = try_lock_session_in(&root, SESSION_ID)
            .expect("second lock attempt should succeed")
            .is_some();
        drop(first_lock);
        let lock_after_release = try_lock_session_in(&root, SESSION_ID)
            .expect("lock after release should succeed")
            .is_some();

        assert_eq!((second_lock, lock_after_release), (false, true));
        drop(cloned_file);
    }

    #[test]
    fn removes_notification_after_delivery() {
        let (_temp_dir, root) = root();
        save_in(&root, SESSION_ID, TASK_ID, "fixture message")
            .expect("notification should be saved");

        remove_in(&root, SESSION_ID, TASK_ID).expect("notification should be removed");

        assert_eq!(
            (
                load_all_in(&root, SESSION_ID)
                    .expect("pending scan should succeed")
                    .len(),
                has_pending_in(&root, SESSION_ID).expect("pending scan should succeed"),
            ),
            (0, false),
        );
    }
}
