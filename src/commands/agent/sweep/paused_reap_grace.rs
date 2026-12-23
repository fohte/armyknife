use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::super::store;
use super::super::types::{Session, SessionStatus};
use super::pause::{RETRY_AFTER, after};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Grace {
    Armed,
    Waiting(DateTime<Utc>),
    Ready,
    SessionChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Marker {
    record_updated_at: DateTime<Utc>,
    started_at: DateTime<Utc>,
}

pub(super) fn prepare(sessions_dir: &Path, session: &Session, now: DateTime<Utc>) -> Result<Grace> {
    let lock = store::lock_session_for_update(sessions_dir, &session.session_id)?;
    let Some(current) = lock.load()? else {
        return Ok(Grace::SessionChanged);
    };
    if current.status != SessionStatus::Paused || current.updated_at != session.updated_at {
        return Ok(Grace::SessionChanged);
    }

    let path = marker_path(sessions_dir, &session.session_id);
    let Some(marker) = read_marker(&path)? else {
        return arm(&path, session, now);
    };

    if marker.record_updated_at != session.updated_at {
        return arm(&path, session, now);
    }
    let deadline = after(marker.started_at, RETRY_AFTER);
    if deadline.is_some_and(|deadline| deadline <= now) {
        Ok(Grace::Ready)
    } else {
        Ok(Grace::Waiting(deadline.unwrap_or(now)))
    }
}

pub(super) fn inspect(sessions_dir: &Path, session: &Session, now: DateTime<Utc>) -> Result<Grace> {
    if session.status != SessionStatus::Paused {
        return Ok(Grace::SessionChanged);
    }
    let path = marker_path(sessions_dir, &session.session_id);
    let Some(marker) = read_marker(&path)? else {
        return Ok(Grace::Armed);
    };
    if marker.record_updated_at != session.updated_at {
        return Ok(Grace::Armed);
    }
    let deadline = after(marker.started_at, RETRY_AFTER);
    if deadline.is_some_and(|deadline| deadline <= now) {
        Ok(Grace::Ready)
    } else {
        Ok(Grace::Waiting(deadline.unwrap_or(now)))
    }
}

fn read_marker(path: &Path) -> Result<Option<Marker>> {
    let contents = match std::fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("reading paused reap grace marker {}", path.display()));
        }
    };
    match serde_json::from_str::<Marker>(&contents) {
        Ok(marker) => Ok(Some(marker)),
        Err(error) => {
            tracing::warn!(
                event = "agent.sweep.paused_reap_grace_marker_invalid",
                path = %path.display(),
                error = %error,
            );
            Ok(None)
        }
    }
}

pub(super) fn clear(sessions_dir: &Path, session_id: &str) -> Result<()> {
    let path = marker_path(sessions_dir, session_id);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error)
            .with_context(|| format!("removing paused reap grace marker {}", path.display())),
    }
}

fn arm(path: &Path, session: &Session, now: DateTime<Utc>) -> Result<Grace> {
    let parent = path
        .parent()
        .context("paused reap grace marker has no parent directory")?;
    std::fs::create_dir_all(parent)
        .with_context(|| format!("creating paused reap grace directory {}", parent.display()))?;
    let marker = Marker {
        record_updated_at: session.updated_at,
        started_at: now,
    };
    let contents = serde_json::to_vec(&marker).context("serializing paused reap grace marker")?;
    let temp_path = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::write(&temp_path, contents)
        .with_context(|| format!("writing paused reap grace marker {}", temp_path.display()))?;
    std::fs::rename(&temp_path, path)
        .with_context(|| format!("installing paused reap grace marker {}", path.display()))?;
    Ok(Grace::Armed)
}

fn marker_path(sessions_dir: &Path, session_id: &str) -> PathBuf {
    let digest = Sha256::digest(session_id.as_bytes());
    let file_name = format!("{digest:x}.json");
    sessions_dir.join("paused-reap-grace").join(file_name)
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, TimeZone};
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use super::*;
    use crate::commands::agent::store;

    #[fixture]
    fn sessions_dir() -> TempDir {
        TempDir::new().expect("sessions directory")
    }

    fn at(minutes: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 1, 9, 0, 0).unwrap() + TimeDelta::minutes(minutes)
    }

    fn session() -> Session {
        let mut session = crate::commands::agent::test_support::deferred_stop_delegate();
        session.status = SessionStatus::Paused;
        session.updated_at = at(0);
        session
    }

    #[rstest]
    fn persists_one_sweep_interval_of_grace(sessions_dir: TempDir) {
        let session = session();
        store::save_session_to(sessions_dir.path(), &session).expect("save paused session");

        let first = prepare(sessions_dir.path(), &session, at(10)).expect("arm grace");
        let before_deadline = prepare(sessions_dir.path(), &session, at(14)).expect("wait grace");
        let after_deadline = prepare(sessions_dir.path(), &session, at(15)).expect("finish grace");

        assert_eq!(
            (first, before_deadline, after_deadline),
            (Grace::Armed, Grace::Waiting(at(15)), Grace::Ready,),
        );
    }

    #[rstest]
    fn record_changes_restart_grace_and_clear_removes_it(sessions_dir: TempDir) {
        let session = session();
        store::save_session_to(sessions_dir.path(), &session).expect("save paused session");
        prepare(sessions_dir.path(), &session, at(10)).expect("arm grace");
        let mut changed = session.clone();
        changed.updated_at = at(11);
        store::save_session_to(sessions_dir.path(), &changed).expect("save changed session");

        let changed_grace = prepare(sessions_dir.path(), &changed, at(14)).expect("restart grace");
        clear(sessions_dir.path(), &changed.session_id).expect("clear grace");
        let cleared_grace =
            prepare(sessions_dir.path(), &changed, at(14)).expect("arm after clear");

        assert_eq!((changed_grace, cleared_grace), (Grace::Armed, Grace::Armed));
    }

    #[rstest]
    fn does_not_prepare_grace_for_a_changed_session(sessions_dir: TempDir) {
        let session = session();
        store::save_session_to(sessions_dir.path(), &session).expect("save paused session");
        let mut changed = session.clone();
        changed.status = SessionStatus::Running;
        store::save_session_to(sessions_dir.path(), &changed).expect("save resumed session");

        assert_eq!(
            prepare(sessions_dir.path(), &session, at(10)).expect("check session"),
            Grace::SessionChanged,
        );
    }

    #[rstest]
    fn inspect_reads_grace_without_arming_or_mutating_the_marker(sessions_dir: TempDir) {
        let session = session();
        store::save_session_to(sessions_dir.path(), &session).expect("save paused session");

        let before =
            inspect(sessions_dir.path(), &session, at(10)).expect("inspect missing marker");
        let armed = prepare(sessions_dir.path(), &session, at(10)).expect("arm grace");
        let waiting = inspect(sessions_dir.path(), &session, at(14)).expect("inspect grace");
        let ready = inspect(sessions_dir.path(), &session, at(15)).expect("inspect elapsed grace");

        assert_eq!(
            (before, armed, waiting, ready),
            (
                Grace::Armed,
                Grace::Armed,
                Grace::Waiting(at(15)),
                Grace::Ready,
            ),
        );
    }

    #[rstest]
    fn replaces_a_corrupt_marker_and_restarts_the_grace(sessions_dir: TempDir) {
        let session = session();
        store::save_session_to(sessions_dir.path(), &session).expect("save paused session");
        prepare(sessions_dir.path(), &session, at(10)).expect("arm grace");
        let marker_dir = sessions_dir.path().join("paused-reap-grace");
        let marker_path = std::fs::read_dir(&marker_dir)
            .expect("read grace directory")
            .next()
            .expect("marker entry")
            .expect("marker entry is readable")
            .path();
        std::fs::write(&marker_path, "not-json").expect("corrupt grace marker");

        let rearmed = prepare(sessions_dir.path(), &session, at(14)).expect("repair marker");
        let waiting =
            inspect(sessions_dir.path(), &session, at(18)).expect("inspect repaired marker");

        assert_eq!((rearmed, waiting), (Grace::Armed, Grace::Waiting(at(19))));
    }

    #[rstest]
    fn stores_markers_as_regular_files_in_the_grace_directory(sessions_dir: TempDir) {
        let mut session = session();
        session.session_id = "session-sycamore".to_string();
        store::save_session_to(sessions_dir.path(), &session).expect("save paused session");
        let grace = prepare(sessions_dir.path(), &session, at(10)).expect("arm grace");
        let entries = std::fs::read_dir(sessions_dir.path().join("paused-reap-grace"))
            .expect("read grace directory")
            .map(|entry| {
                let entry = entry.expect("grace entry is readable");
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    entry
                        .file_type()
                        .expect("grace entry type is readable")
                        .is_file(),
                )
            })
            .collect::<Vec<_>>();

        assert_eq!(
            (grace, entries),
            (
                Grace::Armed,
                vec![(
                    "4b9a20c4bb9953acfcb1d6dc2f1e75ae24632b89445dca5ffc0c76769c76446d.json"
                        .to_string(),
                    true,
                )],
            ),
        );
    }
}
