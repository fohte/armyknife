use std::path::Path;

use anyhow::Result;

use crate::commands::agent::review_queue::{
    self, ReviewDocumentQueue, ReviewQueueStateReader, SystemReviewQueueTmux,
    import_review_document_queue,
};
use crate::commands::agent::store::{self, StoredReviewDocumentQueue};
use crate::commands::agent::types::Session;

pub(super) fn snapshot_from_store(
    sessions_dir: &Path,
    sessions: &[Session],
) -> Result<store::ReviewDocumentQueueSnapshot> {
    let session_ids = sessions
        .iter()
        .filter(|session| super::review_document::has_review_document_marker(session))
        .map(|session| session.session_id.clone())
        .collect::<Vec<_>>();
    store::review_document_queue_snapshot_from(sessions_dir, &session_ids)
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

        let _lock = store::lock_review_document_queue_from(sessions_dir, &session.session_id)?;
        if store::review_document_queue_from(sessions_dir, &session.session_id)?.is_some() {
            continue;
        }

        let Some(session) = store::load_session_from(sessions_dir, &session.session_id)? else {
            continue;
        };
        if session.archived_at.is_some()
            || !super::review_document::has_review_document_marker(&session)
        {
            continue;
        }

        let Some(queue) = import_review_document_queue(&session, tmux) else {
            continue;
        };
        store::set_review_document_queue_from(sessions_dir, &session.session_id, &queue)?;
    }

    Ok(())
}

pub(super) fn resolve_state(
    session: &Session,
    stored: Option<&StoredReviewDocumentQueue>,
    tmux: &dyn ReviewQueueStateReader,
) -> ReviewDocumentQueue {
    review_queue::review_document_queue(session, stored.cloned(), tmux)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use anyhow::Result;
    use rstest::rstest;
    use tempfile::TempDir;

    use crate::commands::agent::review_queue::ReviewQueueStateReader;
    use crate::commands::agent::store::{self, StoredReviewDocumentQueue};
    use crate::commands::agent::test_support::deferred_stop_delegate;
    use crate::commands::agent::types::{Session, TmuxInfo};
    use crate::shared::human_in_the_loop::LockGuard;

    use super::initialize_with_tmux;

    #[derive(Default)]
    struct FakeQueueStateReader {
        calls: AtomicUsize,
        options: HashMap<(String, String), String>,
    }

    impl ReviewQueueStateReader for FakeQueueStateReader {
        fn get_pane_option(&self, _pane_id: &str, _option: &str) -> Option<String> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            None
        }

        fn get_pane_option_for_socket(
            &self,
            _socket_path: Option<&str>,
            pane_id: &str,
            option: &str,
        ) -> Option<String> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            self.options
                .get(&(pane_id.to_string(), option.to_string()))
                .cloned()
        }

        fn is_pane_alive_for_socket(
            &self,
            _socket_path: Option<&str>,
            _pane_id: &str,
        ) -> Result<bool> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            Ok(true)
        }
    }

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
        let reader = FakeQueueStateReader {
            options: HashMap::from([(
                ("%42".to_string(), "@armyknife-review-shown".to_string()),
                "fixture-review".to_string(),
            )]),
            ..FakeQueueStateReader::default()
        };

        initialize_with_tmux(sessions_dir.path(), &reader)
            .expect("review queue state should initialize");

        assert_eq!(
            (
                store::review_document_queue_from(
                    sessions_dir.path(),
                    &deferred_stop_delegate.session_id,
                )
                .expect("review queue should load"),
                reader.calls.load(Ordering::Relaxed),
            ),
            (
                Some(StoredReviewDocumentQueue::Managed(Some(
                    "fixture-review".to_string(),
                ))),
                2,
            ),
        );
    }

    #[rstest::fixture]
    fn sessions_dir() -> TempDir {
        TempDir::new().expect("session store should be created")
    }
}
