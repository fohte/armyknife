use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::super::store;
use super::super::types::{Session, SessionStatus};
use super::pause::{RETRY_AFTER, after};

// Process start timestamps may lag the wall clock after a system time correction.
const PROCESS_START_TIME_TOLERANCE_SECONDS: i64 = 60;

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

#[cfg(test)]
pub(super) fn prepare(sessions_dir: &Path, session: &Session, now: DateTime<Utc>) -> Result<Grace> {
    prepare_with_process_start_times(sessions_dir, session, now, &[])
}

pub(super) fn prepare_with_process_start_times(
    sessions_dir: &Path,
    session: &Session,
    now: DateTime<Utc>,
    process_start_times: &[DateTime<Utc>],
) -> Result<Grace> {
    let lock = store::lock_session_for_update(sessions_dir, &session.session_id)?;
    let Some(current) = lock.load()? else {
        return Ok(Grace::SessionChanged);
    };
    if current.status != SessionStatus::Paused || current.updated_at != session.updated_at {
        return Ok(Grace::SessionChanged);
    }

    let path = marker_path(sessions_dir, &session.session_id);
    match classify(read_marker(&path)?, session, now, process_start_times) {
        Grace::Armed => arm(&path, session, now),
        grace => Ok(grace),
    }
}

#[cfg(test)]
pub(super) fn inspect(sessions_dir: &Path, session: &Session, now: DateTime<Utc>) -> Result<Grace> {
    inspect_with_process_start_times(sessions_dir, session, now, &[])
}

pub(super) fn inspect_with_process_start_times(
    sessions_dir: &Path,
    session: &Session,
    now: DateTime<Utc>,
    process_start_times: &[DateTime<Utc>],
) -> Result<Grace> {
    if session.status != SessionStatus::Paused {
        return Ok(Grace::SessionChanged);
    }
    let path = marker_path(sessions_dir, &session.session_id);
    Ok(classify(
        read_marker(&path)?,
        session,
        now,
        process_start_times,
    ))
}

fn classify(
    marker: Option<Marker>,
    session: &Session,
    now: DateTime<Utc>,
    process_start_times: &[DateTime<Utc>],
) -> Grace {
    let Some(marker) = marker.filter(|marker| marker.record_updated_at == session.updated_at)
    else {
        return Grace::Armed;
    };
    let earliest_process_start =
        marker.started_at - chrono::TimeDelta::seconds(PROCESS_START_TIME_TOLERANCE_SECONDS);
    if process_start_times
        .iter()
        .any(|started_at| *started_at >= earliest_process_start)
    {
        return Grace::Armed;
    }
    let deadline = after(marker.started_at, RETRY_AFTER);
    if deadline.is_some_and(|deadline| deadline <= now) {
        Grace::Ready
    } else {
        Grace::Waiting(deadline.unwrap_or(now))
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
    #[case::started_after_marker(1)]
    #[case::timestamp_precision_overlap(-30)]
    fn restarts_grace_for_a_process_starting_after_the_marker(
        sessions_dir: TempDir,
        #[case] process_start_offset_seconds: i64,
    ) {
        let session = session();
        store::save_session_to(sessions_dir.path(), &session).expect("save paused session");
        prepare(sessions_dir.path(), &session, at(10)).expect("arm grace");

        let process_started_at = at(10) + TimeDelta::seconds(process_start_offset_seconds);
        let dry_run = inspect_with_process_start_times(
            sessions_dir.path(),
            &session,
            at(15),
            &[process_started_at],
        )
        .expect("inspect grace for newer process");
        let rearmed = prepare_with_process_start_times(
            sessions_dir.path(),
            &session,
            at(15),
            &[process_started_at],
        )
        .expect("restart grace for newer process");
        let waiting =
            inspect(sessions_dir.path(), &session, at(19)).expect("inspect restarted grace");

        assert_eq!(
            (dry_run, rearmed, waiting),
            (Grace::Armed, Grace::Armed, Grace::Waiting(at(20))),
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
        let session = session();
        store::save_session_to(sessions_dir.path(), &session).expect("save paused session");
        let grace = prepare(sessions_dir.path(), &session, at(10)).expect("arm grace");
        let entries = std::fs::read_dir(sessions_dir.path().join("paused-reap-grace"))
            .expect("read grace directory")
            .map(|entry| {
                let entry = entry.expect("grace entry is readable");
                entry
                    .file_type()
                    .expect("grace entry type is readable")
                    .is_file()
            })
            .collect::<Vec<_>>();
        let escaped_parent = marker_path(sessions_dir.path(), "../nested")
            .parent()
            .map(|path| path.to_path_buf());

        assert_eq!(
            (grace, entries, escaped_parent),
            (
                Grace::Armed,
                vec![true],
                Some(sessions_dir.path().join("paused-reap-grace")),
            ),
        );
    }
}
