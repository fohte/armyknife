use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::commands::agent::store;
use crate::shared::env_var::EnvVars;
use crate::shared::human_in_the_loop::LockGuard;

use super::PR_DRAFT_REVIEW_MARKER;

pub(super) struct PendingReviewGuard {
    sessions_dir: PathBuf,
    session_id: String,
    review_id: String,
}

impl PendingReviewGuard {
    pub(super) fn for_current_session(
        marker: Option<&str>,
        review_path: &Path,
        queue_key: Option<&str>,
    ) -> Option<Self> {
        let session_id = EnvVars::load().own_session_id()?;
        let sessions_dir = match store::sessions_dir() {
            Ok(path) => path,
            Err(error) => {
                tracing::warn!(
                    event = "hitl.pending_review.mark_failed",
                    error = %error,
                );
                return None;
            }
        };

        match Self::for_session_with_path(
            &sessions_dir,
            &session_id,
            marker,
            review_path,
            queue_key,
            std::env::current_dir,
        ) {
            Ok(guard) => Some(guard),
            Err(error) => {
                tracing::warn!(
                    event = "hitl.pending_review.mark_failed",
                    error = %error,
                );
                None
            }
        }
    }

    #[cfg(test)]
    pub(super) fn for_session(
        sessions_dir: &Path,
        session_id: &str,
        marker: Option<&str>,
    ) -> anyhow::Result<Self> {
        Self::for_session_inner(sessions_dir, session_id, marker, None)
    }

    pub(super) fn for_session_with_path(
        sessions_dir: &Path,
        session_id: &str,
        marker: Option<&str>,
        review_path: &Path,
        queue_key: Option<&str>,
        current_dir: impl FnOnce() -> std::io::Result<PathBuf>,
    ) -> anyhow::Result<Self> {
        // Readers of the marker do not share the editor's working directory.
        let review_path = if review_path.is_absolute() {
            review_path.to_path_buf()
        } else {
            current_dir()?.join(review_path)
        };
        Self::for_session_inner(
            sessions_dir,
            session_id,
            marker,
            Some((review_path.as_path(), queue_key)),
        )
    }

    fn for_session_inner(
        sessions_dir: &Path,
        session_id: &str,
        marker: Option<&str>,
        review: Option<(&Path, Option<&str>)>,
    ) -> anyhow::Result<Self> {
        let id = uuid::Uuid::new_v4().to_string();
        let marker_id = match marker {
            Some(marker) => format!("{marker}{id}"),
            None => id,
        };
        let review_id = match review {
            Some((path, queue_key)) => {
                let started_at = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let path = path.to_string_lossy();
                // Older binaries still running against the same session DB read the queue key.
                let queue_key = queue_key.unwrap_or_default();
                match crate::infra::process::process_start_time(std::process::id()) {
                    Some(process_started_at) => format!(
                        "{marker_id}\0v3\0{started_at}\0{path}\0{queue_key}\0{}\0{process_started_at}",
                        std::process::id(),
                    ),
                    None => format!("{marker_id}\0v2\0{started_at}\0{path}\0{queue_key}"),
                }
            }
            None => marker_id,
        };
        store::update_session_in(sessions_dir, session_id, |session| {
            session.pending_human_review_ids.insert(review_id.clone());
            true
        })?;

        Ok(Self {
            sessions_dir: sessions_dir.to_path_buf(),
            session_id: session_id.to_string(),
            review_id,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReviewDocumentMarker {
    pub(crate) id: String,
    pub(crate) path: PathBuf,
    pub(crate) started_at: u128,
}

impl ReviewDocumentMarker {
    /// Only a lookup that finds nothing counts, so that an unreadable path does
    /// not hide an open review.
    pub(crate) fn is_document_missing(&self) -> bool {
        matches!(self.path.try_exists(), Ok(false))
    }
}

/// Returns document metadata for a recognized review marker, including legacy formats.
pub(crate) fn review_document_marker(review_id: &str) -> Option<ReviewDocumentMarker> {
    review_document_marker_with(review_id, crate::infra::process::process_start_time_matches)
}

fn review_document_marker_with(
    review_id: &str,
    process_start_time_matches: impl Fn(u32, &str) -> bool,
) -> Option<ReviewDocumentMarker> {
    let (marker, owner) = parse_review_marker(review_id)?;
    let owner_runs =
        owner.is_some_and(|(pid, started_at)| process_start_time_matches(pid, started_at));
    (owner_runs || LockGuard::is_locked(&marker.path)).then_some(marker)
}

/// Reads a marker that names a document, whether or not its review is still
/// going. A `v3` one also names the process that left it, by pid and start time.
fn parse_review_marker(review_id: &str) -> Option<(ReviewDocumentMarker, Option<(u32, &str)>)> {
    let (id, metadata) = review_id.split_once('\0')?;
    let mut fields = metadata.split('\0');
    let first = fields.next()?;
    let (started_at, path, owner) = if first == "v3" {
        let started_at = fields.next().and_then(|value| value.parse::<u128>().ok())?;
        let path = fields.next()?;
        let _queue_key = fields.next()?;
        let pid = fields.next().and_then(|value| value.parse::<u32>().ok())?;
        (started_at, path, Some((pid, fields.next()?)))
    } else if first == "v2" {
        let started_at = fields.next().and_then(|value| value.parse::<u128>().ok())?;
        let path = fields.next()?;
        (started_at, path, None)
    } else {
        (0, first, None)
    };
    if path.is_empty() {
        return None;
    }
    let marker = ReviewDocumentMarker {
        id: id.to_string(),
        path: PathBuf::from(path),
        started_at,
    };
    Some((marker, owner))
}

/// Running processes whose exit can end the review behind a marker: the one that
/// left it, and those holding its document lock.
pub(crate) fn review_marker_holders(review_id: &str) -> Vec<u32> {
    let Some((marker, owner)) = parse_review_marker(review_id) else {
        return Vec::new();
    };
    owner
        .filter(|&(pid, started_at)| {
            crate::infra::process::process_start_time_matches(pid, started_at)
        })
        .map(|(pid, _)| pid)
        .into_iter()
        .chain(LockGuard::live_holders(&marker.path))
        .collect()
}

/// False only for a marker whose review is known to be over. A marker without a
/// path has nothing to check and counts as live.
pub(crate) fn is_live_review_marker(review_id: &str) -> bool {
    !review_id.contains('\0') || review_document_marker(review_id).is_some()
}

/// `is_live_review_marker` for what the user sees, which also leaves out a
/// review whose document is gone. Cleanup must not use this: an editor can move
/// the file aside while saving it, and a removed marker does not come back.
pub(crate) fn is_displayable_review_marker(review_id: &str) -> bool {
    match review_document_marker(review_id) {
        Some(marker) => !marker.is_document_missing(),
        None => !review_id.contains('\0'),
    }
}

pub(crate) fn is_active_pr_draft_review_marker(review_id: &str) -> bool {
    review_id.starts_with(PR_DRAFT_REVIEW_MARKER) && is_live_review_marker(review_id)
}

/// Returns the document path stored in a recognized review marker.
pub(crate) fn review_document_path(review_id: &str) -> Option<PathBuf> {
    review_document_marker(review_id).map(|marker| marker.path)
}

impl Drop for PendingReviewGuard {
    fn drop(&mut self) {
        if let Err(error) =
            store::update_session_in(&self.sessions_dir, &self.session_id, |session| {
                session.pending_human_review_ids.remove(&self.review_id)
            })
        {
            tracing::warn!(
                event = "hitl.pending_review.clear_failed",
                session = %self.session_id,
                error = %error,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use chrono::Utc;
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use crate::commands::agent::store;
    use crate::commands::agent::types::{Engine, Session, SessionStatus};
    use crate::shared::human_in_the_loop::{LockGuard, ReviewDocumentOperationLock};

    use super::{
        PendingReviewGuard, ReviewDocumentMarker, is_displayable_review_marker,
        review_document_marker, review_document_marker_with, review_marker_holders,
    };
    use crate::infra::process::process_start_time;

    fn session(session_id: &str) -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: session_id.to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: BTreeSet::new(),
            cwd: PathBuf::from("/tmp/test"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status: SessionStatus::Stopped,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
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

    struct ReviewMarkerFixture {
        _temp_dir: TempDir,
        draft_path: PathBuf,
        marker: String,
        expected_marker: super::ReviewDocumentMarker,
    }

    #[fixture]
    fn review_marker_fixture() -> ReviewMarkerFixture {
        let temp_dir = TempDir::new().expect("temp dir creation should succeed");
        let draft_path = temp_dir.path().join("fixture-draft.md");
        let marker = [
            "review-id",
            "v3",
            "123",
            draft_path.to_str().expect("fixture path should be UTF-8"),
            "queue",
            "41",
            "linux:987",
        ]
        .join("\0");

        ReviewMarkerFixture {
            _temp_dir: temp_dir,
            draft_path: draft_path.clone(),
            marker,
            expected_marker: super::ReviewDocumentMarker {
                id: "review-id".to_string(),
                path: draft_path,
                started_at: 123,
            },
        }
    }

    #[test]
    fn review_wait_markers_are_removed_independently() {
        let temp_dir = TempDir::new().expect("temp dir creation should succeed");
        let sessions_dir = temp_dir.path().join("sessions");
        store::save_session_to(&sessions_dir, &session("session-a"))
            .expect("session should be saved");

        let marker = crate::shared::human_in_the_loop::PR_DRAFT_REVIEW_MARKER;
        let (remaining_after_first_finishes, remaining_after_all_finish) = {
            let first = PendingReviewGuard::for_session(&sessions_dir, "session-a", None)
                .expect("first marker should be added");
            let second = PendingReviewGuard::for_session(&sessions_dir, "session-a", Some(marker))
                .expect("second marker should be added");

            drop(first);
            let remaining_after_first_finishes =
                store::load_session_from(&sessions_dir, "session-a")
                    .expect("session should load")
                    .expect("session should exist")
                    .pending_human_review_ids;

            drop(second);
            let remaining_after_all_finish = store::load_session_from(&sessions_dir, "session-a")
                .expect("session should load")
                .expect("session should exist")
                .pending_human_review_ids;

            (remaining_after_first_finishes, remaining_after_all_finish)
        };

        let normalize_ids = |ids: BTreeSet<String>| {
            ids.into_iter()
                .map(|id| {
                    if id.starts_with(marker) {
                        format!("{marker}<generated>")
                    } else {
                        "<generated>".to_string()
                    }
                })
                .collect::<BTreeSet<_>>()
        };

        assert_eq!(
            (
                normalize_ids(remaining_after_first_finishes),
                normalize_ids(remaining_after_all_finish)
            ),
            (
                BTreeSet::from([format!("{marker}<generated>")]),
                BTreeSet::new()
            )
        );
    }

    #[rstest]
    fn a_relative_review_path_is_recorded_as_absolute() {
        let temp_dir = TempDir::new().expect("temp dir creation should succeed");
        let sessions_dir = temp_dir.path().join("sessions");
        store::save_session_to(&sessions_dir, &session("session-a"))
            .expect("session should be saved");

        let _guard = PendingReviewGuard::for_session_with_path(
            &sessions_dir,
            "session-a",
            None,
            Path::new("fixture-draft.md"),
            None,
            || Ok(PathBuf::from("/editor-directory")),
        )
        .expect("review document marker should be added");
        let recorded = store::load_session_from(&sessions_dir, "session-a")
            .expect("session should load")
            .expect("session should exist")
            .pending_human_review_ids
            .iter()
            .filter_map(|review_id| review_document_marker(review_id))
            .map(|marker| marker.path)
            .collect::<Vec<_>>();

        assert_eq!(
            recorded,
            vec![PathBuf::from("/editor-directory/fixture-draft.md")]
        );
    }

    #[test]
    fn review_document_metadata_is_stored_and_removed_with_its_marker() {
        let temp_dir = TempDir::new().expect("temp dir creation should succeed");
        let sessions_dir = temp_dir.path().join("sessions");
        let draft_path = temp_dir.path().join("fixture-draft.md");
        store::save_session_to(&sessions_dir, &session("session-a"))
            .expect("session should be saved");

        let guard = PendingReviewGuard::for_session_with_path(
            &sessions_dir,
            "session-a",
            None,
            &draft_path,
            Some("fixture-review-session"),
            std::env::current_dir,
        )
        .expect("review document marker should be added");
        let stored_markers = store::load_session_from(&sessions_dir, "session-a")
            .expect("session should load")
            .expect("session should exist")
            .pending_human_review_ids;
        let stored_marker = stored_markers
            .iter()
            .find_map(|review_id| review_document_marker(review_id));
        // The ID (field 0) and the start time (field 2) differ on every run.
        let stored_fields = stored_markers
            .iter()
            .flat_map(|review_id| review_id.split('\0').enumerate())
            .filter(|(index, _)| !matches!(index, 0 | 2))
            .map(|(_, field)| field.to_string())
            .collect::<Vec<_>>();

        drop(guard);
        let remaining_markers = store::load_session_from(&sessions_dir, "session-a")
            .expect("session should load")
            .expect("session should exist")
            .pending_human_review_ids;

        assert_eq!(
            (
                stored_marker
                    .map(|marker| { (marker.id.is_empty(), marker.path, marker.started_at > 0) }),
                stored_fields,
                remaining_markers,
            ),
            (
                Some((false, draft_path.clone(), true)),
                vec![
                    "v3".to_string(),
                    draft_path.display().to_string(),
                    "fixture-review-session".to_string(),
                    std::process::id().to_string(),
                    process_start_time(std::process::id())
                        .expect("own process start time should be readable"),
                ],
                BTreeSet::new()
            )
        );
    }

    #[test]
    fn review_document_marker_is_ignored_when_the_owner_process_has_exited() {
        let marker = [
            "review-id",
            "v3",
            "123",
            "/fixture/draft.md",
            "queue",
            "41",
            "linux:987",
        ]
        .join("\0");

        assert_eq!(review_document_marker_with(&marker, |_, _| false), None);
    }

    #[rstest]
    fn review_document_marker_stays_active_while_an_editor_holds_the_lock(
        review_marker_fixture: ReviewMarkerFixture,
    ) {
        let lock = LockGuard::acquire(&review_marker_fixture.draft_path)
            .expect("editor review lock should be active");

        assert_eq!(
            review_document_marker_with(&review_marker_fixture.marker, |_, _| false),
            Some(review_marker_fixture.expected_marker.clone())
        );
        drop(lock);
        assert_eq!(
            review_document_marker_with(&review_marker_fixture.marker, |_, _| false),
            None
        );
    }

    #[rstest]
    fn review_document_marker_does_not_block_while_document_operation_lock_is_held(
        review_marker_fixture: ReviewMarkerFixture,
    ) {
        use std::sync::mpsc;
        use std::time::Duration;

        let _review_guard = LockGuard::acquire(&review_marker_fixture.draft_path)
            .expect("review lock should be active");
        let operation_lock =
            ReviewDocumentOperationLock::acquire(&review_marker_fixture.draft_path)
                .expect("review document operation lock should be acquired");
        let (started_sender, started_receiver) = mpsc::channel();
        let (result_sender, result_receiver) = mpsc::channel();
        let marker = review_marker_fixture.marker;
        let expected_marker = Some(review_marker_fixture.expected_marker);
        let worker = std::thread::spawn(move || {
            started_sender.send(()).expect("worker should report start");
            let result = review_document_marker_with(&marker, |_, _| false);
            result_sender
                .send(result)
                .expect("worker should send marker result");
        });

        started_receiver
            .recv()
            .expect("worker should report start before checking the marker");
        let immediate_result = result_receiver.recv_timeout(Duration::from_secs(1));
        let completed_while_locked = immediate_result.is_ok();
        drop(operation_lock);
        let final_result = match immediate_result {
            Ok(result) => Some(result),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                result_receiver.recv_timeout(Duration::from_secs(1)).ok()
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => None,
        }
        .flatten();
        worker.join().expect("marker check worker should finish");

        assert_eq!(
            (completed_while_locked, final_result),
            (true, expected_marker)
        );
    }

    #[rstest]
    #[case::owner_is_running("v3", false, true)]
    #[case::lock_is_held("v2", true, true)]
    #[case::review_is_over("v2", false, false)]
    #[case::no_document("pathless", false, false)]
    fn names_the_processes_that_can_end_a_review(
        #[case] format: &str,
        #[case] lock_active: bool,
        #[case] expected: bool,
        review_marker_fixture: ReviewMarkerFixture,
    ) {
        let _lock = lock_active.then(|| {
            LockGuard::acquire(&review_marker_fixture.draft_path)
                .expect("review lock should be active")
        });
        let path = review_marker_fixture.draft_path.display().to_string();
        let pid = std::process::id();
        let started_at =
            process_start_time(pid).expect("own process start time should be readable");
        let review_id = match format {
            "v3" => ["id", "v3", "123", &path, "", &pid.to_string(), &started_at].join("\0"),
            "v2" => ["id", "v2", "123", &path, ""].join("\0"),
            _ => "pr-draft-review:fixture".to_string(),
        };

        assert_eq!(
            review_marker_holders(&review_id),
            expected.then_some(pid).into_iter().collect::<Vec<_>>(),
        );
    }

    enum Draft {
        Written,
        Deleted,
        UnderAFile,
    }

    #[rstest]
    #[case::written(Draft::Written, true)]
    #[case::deleted(Draft::Deleted, false)]
    // The lookup fails with ENOTDIR, which does not show that the draft is gone.
    #[case::lookup_failed(Draft::UnderAFile, true)]
    fn only_a_missing_document_hides_a_live_review(#[case] draft: Draft, #[case] expected: bool) {
        let temp_dir = TempDir::new().expect("temp dir creation should succeed");
        let file_path = temp_dir.path().join("fixture-draft.md");
        std::fs::write(&file_path, "Fixture draft.").expect("draft should be written");
        let draft_path = match draft {
            Draft::Written => file_path,
            Draft::Deleted => temp_dir.path().join("deleted-draft.md"),
            Draft::UnderAFile => file_path.join("draft.md"),
        };
        let pid = std::process::id();
        let marker = [
            "review-id",
            "v3",
            "123",
            &draft_path.display().to_string(),
            "",
            &pid.to_string(),
            &process_start_time(pid).expect("own process start time should be readable"),
        ]
        .join("\0");

        assert_eq!(is_displayable_review_marker(&marker), expected);
    }

    #[rstest]
    #[case::v2_without_lock("v2", false)]
    #[case::v2_with_lock("v2", true)]
    #[case::legacy_without_lock("legacy", false)]
    #[case::legacy_with_lock("legacy", true)]
    fn older_review_document_markers_require_a_lock(
        #[case] format: &str,
        #[case] lock_active: bool,
        review_marker_fixture: ReviewMarkerFixture,
    ) {
        let _lock = lock_active.then(|| {
            LockGuard::acquire(&review_marker_fixture.draft_path)
                .expect("review lock should be active")
        });
        let review_id = match format {
            "v2" => [
                "legacy-id".to_string(),
                "v2".to_string(),
                "123".to_string(),
                review_marker_fixture.draft_path.display().to_string(),
                "queue".to_string(),
            ]
            .join("\0"),
            "legacy" => format!("legacy-id\0{}", review_marker_fixture.draft_path.display()),
            _ => unreachable!("test case uses a known marker format"),
        };
        let expected = lock_active.then(|| ReviewDocumentMarker {
            id: "legacy-id".to_string(),
            path: review_marker_fixture.draft_path,
            started_at: if format == "v2" { 123 } else { 0 },
        });

        assert_eq!(review_document_marker(&review_id), expected);
    }
}
