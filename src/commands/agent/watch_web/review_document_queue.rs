use std::path::Path;

use anyhow::Result;

use crate::commands::agent::review_queue::{
    self, ReviewDocumentQueue, ReviewQueueStateReader, SystemReviewQueueTmux,
    import_review_document_queue,
};
use crate::commands::agent::store::{self, StoredReviewDocumentQueue};
use crate::commands::agent::types::Session;

pub(super) fn snapshot_from_store(
    read_store: &store::WatchWebReadStore,
    sessions: &[Session],
) -> Result<store::ReviewDocumentQueueSnapshot> {
    let session_ids = sessions
        .iter()
        .filter(|session| super::review_document::has_review_document_marker(session))
        .map(|session| session.session_id.clone())
        .collect::<Vec<_>>();
    read_store.review_document_queue_snapshot(&session_ids)
}

pub(super) fn initialize(sessions_dir: &Path) -> Result<()> {
    initialize_with_tmux(sessions_dir, &SystemReviewQueueTmux)
}

fn initialize_with_tmux(sessions_dir: &Path, tmux: &dyn ReviewQueueStateReader) -> Result<()> {
    let sessions = store::list_all_sessions_from(sessions_dir)?;
    let candidates = sessions
        .iter()
        .filter(|session| super::review_document::has_review_document_marker(session))
        .collect::<Vec<_>>();
    let session_ids = candidates
        .iter()
        .map(|session| session.session_id.clone())
        .collect::<Vec<_>>();
    let stored = store::review_document_queues_from(sessions_dir, &session_ids)?;

    for session in candidates {
        if stored.contains_key(&session.session_id) {
            continue;
        }

        if let Err(error) = initialize_session(sessions_dir, &session.session_id, tmux) {
            tracing::warn!(
                event = "agent.watch_web.review_queue_import_failed",
                session = %session.session_id,
                error = %error,
                "failed to import review queue state"
            );
        }
    }

    Ok(())
}

fn initialize_session(
    sessions_dir: &Path,
    session_id: &str,
    tmux: &dyn ReviewQueueStateReader,
) -> Result<()> {
    let _lock = store::lock_review_document_queue_from(sessions_dir, session_id)?;
    if store::review_document_queue_from(sessions_dir, session_id)?.is_some() {
        return Ok(());
    }

    let Some(session) = store::load_session_from(sessions_dir, session_id)? else {
        return Ok(());
    };
    if session.archived_at.is_some()
        || !super::review_document::has_review_document_marker(&session)
    {
        return Ok(());
    }

    let Some(queue) = import_review_document_queue(&session, tmux) else {
        return Ok(());
    };
    store::set_review_document_queue_from(sessions_dir, session_id, &queue)
}

pub(super) fn resolve_state(
    session: &Session,
    stored: Option<&StoredReviewDocumentQueue>,
) -> ReviewDocumentQueue {
    review_queue::review_document_queue(session, stored.cloned())
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use rstest::rstest;
    use tempfile::TempDir;

    use crate::commands::agent::store::{self, StoredReviewDocumentQueue};
    use crate::commands::agent::test_support::{FakeReviewQueueTmux, deferred_stop_delegate};
    use crate::commands::agent::types::{Session, TmuxInfo};
    use crate::shared::human_in_the_loop::LockGuard;

    use super::initialize_with_tmux;

    #[rstest]
    fn initialize_imports_the_existing_tmux_queue_state(
        mut deferred_stop_delegate: Session,
        sessions_dir: TempDir,
    ) {
        deferred_stop_delegate.tmux_info = Some(TmuxInfo {
            session_name: "fixture-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%42".to_string(),
            socket_path: Some("/fixture/tmux.sock".to_string()),
        });
        let review_document_path = sessions_dir.path().join("fixture-review.md");
        std::fs::write(&review_document_path, "fixture")
            .expect("review document should be created");
        let _review_lock = LockGuard::acquire(&review_document_path)
            .expect("review document lock should be acquired");
        deferred_stop_delegate
            .pending_human_review_ids
            .insert(format!(
                "fixture-review\0v2\0{}\0{}\0fixture-review",
                100,
                review_document_path.display(),
            ));
        store::save_session_to(sessions_dir.path(), &deferred_stop_delegate)
            .expect("session should be stored");
        let reader = FakeReviewQueueTmux::default();
        reader.set_option_value("%42", "@armyknife-review-shown", "fixture-review");

        initialize_with_tmux(sessions_dir.path(), &reader)
            .expect("review queue state should initialize");

        assert_eq!(
            (
                store::review_document_queue_from(
                    sessions_dir.path(),
                    &deferred_stop_delegate.session_id,
                )
                .expect("review queue should load"),
                reader.call_count(),
            ),
            (
                Some(StoredReviewDocumentQueue::Managed(Some(
                    "fixture-review".to_string(),
                ))),
                2,
            ),
        );
    }

    #[rstest]
    fn initialize_continues_after_one_session_fails_to_persist(
        deferred_stop_delegate: Session,
        sessions_dir: TempDir,
    ) {
        let failing_document_path = sessions_dir.path().join("failing-review.md");
        std::fs::write(&failing_document_path, "fixture")
            .expect("failing review document should be created");
        let _failing_review_lock = LockGuard::acquire(&failing_document_path)
            .expect("failing review lock should be acquired");
        let succeeding_document_path = sessions_dir.path().join("succeeding-review.md");
        std::fs::write(&succeeding_document_path, "fixture")
            .expect("succeeding review document should be created");
        let _succeeding_review_lock = LockGuard::acquire(&succeeding_document_path)
            .expect("succeeding review lock should be acquired");

        let mut failing_session = deferred_stop_delegate.clone();
        failing_session.session_id = "fixture-session-failing".to_string();
        failing_session.updated_at += TimeDelta::minutes(1);
        failing_session.tmux_info = Some(TmuxInfo {
            session_name: "fixture-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%42".to_string(),
            socket_path: Some("/fixture/tmux.sock".to_string()),
        });
        failing_session.pending_human_review_ids.insert(format!(
            "fixture-review\0v2\0{}\0{}\0fixture-review",
            100,
            failing_document_path.display(),
        ));

        let mut succeeding_session = deferred_stop_delegate;
        succeeding_session.session_id = "fixture-session-succeeding".to_string();
        succeeding_session.tmux_info = Some(TmuxInfo {
            session_name: "fixture-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%43".to_string(),
            socket_path: Some("/fixture/tmux.sock".to_string()),
        });
        succeeding_session.pending_human_review_ids.insert(format!(
            "fixture-review\0v2\0{}\0{}\0fixture-review",
            100,
            succeeding_document_path.display(),
        ));

        store::save_session_to(sessions_dir.path(), &failing_session)
            .expect("failing session should be stored");
        store::save_session_to(sessions_dir.path(), &succeeding_session)
            .expect("succeeding session should be stored");
        let connection = rusqlite::Connection::open(sessions_dir.path().join("sessions.db"))
            .expect("session database should open");
        connection
            .execute_batch(
                "CREATE TRIGGER reject_failing_review_queue
                 BEFORE INSERT ON agent_review_document_queue
                 WHEN NEW.session_id = 'fixture-session-failing'
                 BEGIN SELECT RAISE(ABORT, 'fixture persistence failure'); END;",
            )
            .expect("test trigger should be created");
        let tmux = FakeReviewQueueTmux::default();
        tmux.set_option_value("%43", "@armyknife-review-shown", "fixture-review");

        initialize_with_tmux(sessions_dir.path(), &tmux)
            .expect("one session failure should not stop initialization");

        assert_eq!(
            (
                store::review_document_queue_from(
                    sessions_dir.path(),
                    &failing_session.session_id,
                )
                .expect("failing queue should load"),
                store::review_document_queue_from(
                    sessions_dir.path(),
                    &succeeding_session.session_id,
                )
                .expect("succeeding queue should load"),
            ),
            (
                None,
                Some(StoredReviewDocumentQueue::Managed(Some(
                    "fixture-review".to_string(),
                ))),
            ),
        );
    }

    #[rstest::fixture]
    fn sessions_dir() -> TempDir {
        TempDir::new().expect("session store should be created")
    }
}
