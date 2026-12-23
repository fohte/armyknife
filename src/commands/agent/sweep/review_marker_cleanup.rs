use std::path::Path;

use anyhow::Result;

use super::super::store;
use crate::shared::human_in_the_loop::is_live_review_marker;

/// A killed review process cannot remove its own marker. `only` limits which
/// sessions are looked at.
pub(super) fn clear_dead_markers(
    sessions_dir: &Path,
    dry_run: bool,
    only: Option<&[String]>,
) -> Result<usize> {
    let mut cleared = 0;

    // Archived sessions keep their markers too, so this reads every row.
    for listed_session in store::all_session_rows_from(sessions_dir)? {
        if only.is_some_and(|only| !only.contains(&listed_session.session_id)) {
            continue;
        }
        let dead_count = listed_session
            .pending_human_review_ids
            .iter()
            .filter(|id| !is_live_review_marker(id))
            .count();
        if dead_count == 0 {
            continue;
        }

        tracing::info!(
            event = "agent.sweep.dead_review_markers_found",
            session = %listed_session.session_id,
            count = dead_count,
            dry_run,
        );
        if dry_run {
            continue;
        }

        let mut removed = 0;
        store::update_session_in(sessions_dir, &listed_session.session_id, |session| {
            let previous_len = session.pending_human_review_ids.len();
            session
                .pending_human_review_ids
                .retain(|id| is_live_review_marker(id));
            removed = previous_len - session.pending_human_review_ids.len();
            removed > 0
        })?;
        cleared += removed;
    }

    Ok(cleared)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use rstest::rstest;
    use serde_json::json;
    use tempfile::TempDir;

    use super::super::super::types::Session;
    use super::*;
    use crate::infra::process::process_start_time;
    use crate::shared::human_in_the_loop::LockGuard;

    fn session(session_id: &str, archived_at: Option<&str>, markers: &[&str]) -> Session {
        serde_json::from_value(json!({
            "session_id": session_id,
            "cwd": "/tmp/fixture-worktree",
            "status": "ended",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "archived_at": archived_at,
            "pending_human_review_ids": markers,
        }))
        .expect("fixture session should deserialize")
    }

    fn stored_markers(sessions_dir: &Path, session_id: &str) -> BTreeSet<String> {
        store::load_session_from(sessions_dir, session_id)
            .expect("session should load")
            .expect("session should exist")
            .pending_human_review_ids
    }

    #[rstest]
    fn looks_only_at_the_named_sessions() {
        let temp_dir = TempDir::new().expect("temporary directory should be created");
        let sessions_dir = temp_dir.path().join("sessions");
        let closed = temp_dir.path().join("closed.md").display().to_string();
        let dead = ["dead-v2", "v2", "123", &closed, ""].join("\0");
        for session_id in ["named", "other"] {
            store::save_session_to(&sessions_dir, &session(session_id, None, &[&dead]))
                .expect("session should be saved");
        }

        let cleared = clear_dead_markers(&sessions_dir, false, Some(&["named".to_string()]))
            .expect("marker cleanup should succeed");

        assert_eq!(
            (
                cleared,
                stored_markers(&sessions_dir, "named"),
                stored_markers(&sessions_dir, "other"),
            ),
            (1, BTreeSet::new(), BTreeSet::from([dead])),
        );
    }

    #[rstest]
    #[case::removes_dead_markers(false, 3)]
    #[case::dry_run_keeps_every_marker(true, 0)]
    fn clears_only_dead_markers_from_ended_and_archived_sessions(
        #[case] dry_run: bool,
        #[case] expected_cleared: usize,
    ) {
        let temp_dir = TempDir::new().expect("temporary directory should be created");
        let sessions_dir = temp_dir.path().join("sessions");
        let open_path = temp_dir.path().join("open.md");
        let _lock = LockGuard::acquire(&open_path).expect("review lock should be acquired");
        let open = open_path.display().to_string();
        let closed = temp_dir.path().join("closed.md").display().to_string();
        let dead_v3 = ["dead-v3", "v3", "123", &closed, "", "41", "exited"].join("\0");
        let dead_v2 = ["dead-v2", "v2", "123", &closed, ""].join("\0");
        let dead_legacy = ["dead-legacy", &closed].join("\0");
        let locked = ["locked", "v2", "123", &open, ""].join("\0");
        // No lock file, so only the owner process shows that this review is open.
        let pid = std::process::id();
        let owned = [
            "owned",
            "v3",
            "123",
            &temp_dir.path().join("owned.md").display().to_string(),
            "",
            &pid.to_string(),
            &process_start_time(pid).expect("own process start time should be readable"),
        ]
        .join("\0");
        let pathless = "pr-draft-review:pathless";
        let ended = session("ended", None, &[&dead_v3, &locked, &owned, pathless]);
        let archived = session(
            "archived",
            Some("2026-01-02T00:00:00Z"),
            &[&dead_v2, &dead_legacy],
        );
        store::save_session_to(&sessions_dir, &ended).expect("ended session should be saved");
        store::save_session_to(&sessions_dir, &archived).expect("archived session should be saved");

        let cleared = clear_dead_markers(&sessions_dir, dry_run, None)
            .expect("marker cleanup should succeed");

        let expected_ended = if dry_run {
            ended.pending_human_review_ids
        } else {
            BTreeSet::from([locked, owned, pathless.to_string()])
        };
        let expected_archived = if dry_run {
            archived.pending_human_review_ids
        } else {
            BTreeSet::new()
        };
        assert_eq!(
            (
                cleared,
                stored_markers(&sessions_dir, "ended"),
                stored_markers(&sessions_dir, "archived"),
            ),
            (expected_cleared, expected_ended, expected_archived),
        );
    }
}
