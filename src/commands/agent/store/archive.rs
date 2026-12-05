use std::path::Path;

use anyhow::Result;

#[cfg(test)]
use crate::commands::agent::types::TmuxInfo;
use crate::commands::agent::types::{Engine, Session};
#[cfg(test)]
use chrono::{DateTime, Utc};

#[derive(Clone, Copy)]
pub(crate) enum ArchiveLogContext {
    Store,
    WorktreeCleanup,
}

/// Archives a Codex thread before deleting its session row.
/// Returns false when an incomplete todo keeps the row available or it was already absent.
pub(crate) fn delete_session_with_archive(session_id: &str) -> Result<bool> {
    let sessions_dir = super::sessions_dir()?;
    let storage_root = super::agent_file_storage_root();
    delete_session_with_archive_in(
        &sessions_dir,
        session_id,
        storage_root.as_deref(),
        crate::commands::agent::codex_steer::archive_thread,
    )
}

fn delete_session_with_archive_in(
    sessions_dir: &Path,
    session_id: &str,
    storage_root: Option<&Path>,
    mut archive_codex_thread: impl FnMut(&str) -> anyhow::Result<()>,
) -> Result<bool> {
    if !sessions_dir.exists() {
        return Ok(false);
    }

    // Keep todo state stable until deletion so the row is neither deleted unarchived nor kept after archiving.
    let _todo_resolution_lock = super::lock_agent_todo_resolution(sessions_dir, session_id)?;
    let session_lock = super::lock_session_for_update(sessions_dir, session_id)?;
    let session = session_lock.load_skipping_undecodable()?;
    let should_archive = match session.as_ref() {
        Some(session) if session.engine == Engine::Codex => !session_lock.has_incomplete_todos()?,
        _ => false,
    };
    drop(session_lock);

    if should_archive && let Some(session) = session {
        archive_codex_thread_before_delete_with(
            &session,
            &mut archive_codex_thread,
            ArchiveLogContext::Store,
        );
    }

    super::delete_session_from_with_storage(sessions_dir, session_id, storage_root)
}

pub(crate) fn archive_codex_thread_before_delete_with(
    session: &Session,
    archive_codex_thread: &mut impl FnMut(&str) -> anyhow::Result<()>,
    log_context: ArchiveLogContext,
) {
    if session.engine != Engine::Codex {
        return;
    }

    if let Err(error) = archive_codex_thread(&session.session_id) {
        match log_context {
            ArchiveLogContext::Store => tracing::warn!(
                target: "armyknife::commands::agent::store",
                event = "store.codex_archive.err",
                session = %session.session_id,
                msg = format!("failed to archive Codex thread: {error:#}"),
            ),
            ArchiveLogContext::WorktreeCleanup => tracing::warn!(
                target: "armyknife::shared::cleanup",
                event = "cleanup.codex_archive.err",
                session = %session.session_id,
                msg = format!("failed to archive Codex thread: {error:#}"),
            ),
        }
    }
}

#[cfg(test)]
struct AliveOnlyPaneState<F>(F);

#[cfg(test)]
impl<F> super::pane_liveness::SessionPaneState for AliveOnlyPaneState<F>
where
    F: Fn(&TmuxInfo) -> Option<bool>,
{
    fn is_alive(&self, info: &TmuxInfo) -> Option<bool> {
        (self.0)(info)
    }

    fn belongs_to_session(&self, _info: &TmuxInfo, _session_id: &str) -> Option<bool> {
        Some(false)
    }

    fn recheck_belongs_to_session(&self, _info: &TmuxInfo, _session_id: &str) -> Option<bool> {
        Some(false)
    }
}

#[cfg(test)]
pub(super) fn cleanup_stale_sessions_in_with_archive_at<F, G, A>(
    dir: &Path,
    is_pane_alive: F,
    cwd_exists: G,
    now: DateTime<Utc>,
    archive_codex_thread: A,
) -> Result<bool>
where
    F: Fn(&TmuxInfo) -> Option<bool>,
    G: Fn(&Path) -> bool,
    A: FnMut(&str) -> anyhow::Result<()>,
{
    let pane_state = AliveOnlyPaneState(is_pane_alive);
    super::cleanup::cleanup_stale_sessions_in_with_archive_at_storage(
        dir,
        None,
        &pane_state,
        cwd_exists,
        now,
        archive_codex_thread,
    )
}

#[cfg(test)]
pub(super) fn cleanup_stale_sessions_in_with_archive_at_and_storage<F, G, A>(
    dir: &Path,
    storage_root: Option<&Path>,
    is_pane_alive: F,
    cwd_exists: G,
    now: DateTime<Utc>,
    archive_codex_thread: A,
) -> Result<bool>
where
    F: Fn(&TmuxInfo) -> Option<bool>,
    G: Fn(&Path) -> bool,
    A: FnMut(&str) -> anyhow::Result<()>,
{
    let pane_state = AliveOnlyPaneState(is_pane_alive);
    super::cleanup::cleanup_stale_sessions_in_with_archive_at_storage(
        dir,
        storage_root,
        &pane_state,
        cwd_exists,
        now,
        archive_codex_thread,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::{SessionStatus, TmuxInfo};
    use chrono::Utc;
    use rstest::{fixture, rstest};
    use sha2::Digest;
    use std::cell::RefCell;
    use std::fs;
    use std::path::PathBuf;
    use tempfile::TempDir;

    struct TestSessionDir {
        temp_dir: TempDir,
        sessions_dir: PathBuf,
    }

    struct IncompleteTodoSession {
        test_session_dir: TestSessionDir,
        session_id: String,
        todo_seq: i64,
    }

    #[fixture]
    fn test_session_dir() -> TestSessionDir {
        let temp_dir = TempDir::new().expect("temp directory creation should succeed");
        let sessions_dir = temp_dir.path().join("sessions");
        fs::create_dir_all(&sessions_dir).expect("sessions directory creation should succeed");
        TestSessionDir {
            temp_dir,
            sessions_dir,
        }
    }

    #[fixture]
    fn incomplete_todo_session(test_session_dir: TestSessionDir) -> IncompleteTodoSession {
        use super::super::database::add_agent_todo;

        let session_id = "session-with-todo".to_string();
        let mut session = make_session(&session_id, Engine::Codex);
        session.status = SessionStatus::Ended;
        super::super::save_session_to(&test_session_dir.sessions_dir, &session)
            .expect("session save should succeed");
        let todo_seq = add_agent_todo(
            &test_session_dir.sessions_dir,
            &session_id,
            "Finish task",
            None,
            false,
        )
        .expect("todo should be created");

        IncompleteTodoSession {
            test_session_dir,
            session_id,
            todo_seq,
        }
    }

    fn make_session(session_id: &str, engine: Engine) -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: session_id.to_string(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/tmp/example-worktree"),
            transcript_path: None,
            tty: None,
            tmux_info: Some(TmuxInfo {
                session_name: "example".to_string(),
                window_name: "example".to_string(),
                window_index: 0,
                pane_id: "%1".to_string(),
                socket_path: None,
            }),
            status: SessionStatus::Stopped,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: Default::default(),
            pending_agent_task_ids: Default::default(),
            pending_permission_agent_ids: Default::default(),
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            agent_status: None,
            agent_status_clear_pending: false,
            engine,
            model: None,
            effort: None,
        }
    }

    #[rstest]
    #[case::claude(Engine::Claude, Vec::new())]
    #[case::codex(Engine::Codex, vec![("session-to-delete".to_string(), true)])]
    fn archives_codex_before_deleting_session(
        test_session_dir: TestSessionDir,
        #[case] engine: Engine,
        #[case] expected_archive_calls: Vec<(String, bool)>,
    ) {
        let session = make_session("session-to-delete", engine);
        super::super::save_session_to(&test_session_dir.sessions_dir, &session)
            .expect("session save should succeed");
        let is_stored = || {
            super::super::load_session_from(&test_session_dir.sessions_dir, "session-to-delete")
                .expect("session lookup should succeed")
                .is_some()
        };
        let archive_calls = RefCell::new(Vec::new());
        let storage_root = test_session_dir.temp_dir.path().join("attachments");

        delete_session_with_archive_in(
            &test_session_dir.sessions_dir,
            &session.session_id,
            Some(&storage_root),
            |session_id| {
                archive_calls
                    .borrow_mut()
                    .push((session_id.to_string(), is_stored()));
                Ok(())
            },
        )
        .expect("session deletion should succeed");

        assert_eq!(
            (archive_calls.into_inner(), is_stored()),
            (expected_archive_calls, false),
        );
    }

    #[rstest]
    fn continues_deleting_when_archive_fails(test_session_dir: TestSessionDir) {
        let session = make_session("session-to-delete", Engine::Codex);
        super::super::save_session_to(&test_session_dir.sessions_dir, &session)
            .expect("session save should succeed");
        let is_stored = || {
            super::super::load_session_from(&test_session_dir.sessions_dir, "session-to-delete")
                .expect("session lookup should succeed")
                .is_some()
        };
        let archive_calls = RefCell::new(Vec::new());
        let storage_root = test_session_dir.temp_dir.path().join("attachments");

        let result = delete_session_with_archive_in(
            &test_session_dir.sessions_dir,
            &session.session_id,
            Some(&storage_root),
            |session_id| {
                archive_calls
                    .borrow_mut()
                    .push((session_id.to_string(), is_stored()));
                Err(anyhow::anyhow!("fixture archive failure"))
            },
        );

        assert_eq!(
            (result.is_ok(), archive_calls.into_inner(), is_stored(),),
            (true, vec![("session-to-delete".to_string(), true)], false,),
        );
    }

    #[rstest]
    fn explicit_delete_skips_archive_while_incomplete_todos_remain(
        incomplete_todo_session: IncompleteTodoSession,
    ) {
        use super::super::database::{TodoResolution, resolve_agent_todo};

        let IncompleteTodoSession {
            test_session_dir,
            session_id,
            todo_seq,
        } = incomplete_todo_session;
        let session_id = session_id.as_str();
        let archive_calls = RefCell::new(Vec::new());
        let mut archive_codex_thread = |id: &str| {
            archive_calls.borrow_mut().push((
                id.to_string(),
                super::super::load_session_from(&test_session_dir.sessions_dir, id)
                    .expect("session lookup should succeed")
                    .is_some(),
            ));
            Ok(())
        };

        let kept = delete_session_with_archive_in(
            &test_session_dir.sessions_dir,
            session_id,
            None,
            &mut archive_codex_thread,
        )
        .expect("delete should keep a session with incomplete todos");
        resolve_agent_todo(
            &test_session_dir.sessions_dir,
            session_id,
            todo_seq,
            TodoResolution::Completed,
            Some("Done"),
        )
        .expect("todo should be resolved");
        let removed = delete_session_with_archive_in(
            &test_session_dir.sessions_dir,
            session_id,
            None,
            &mut archive_codex_thread,
        )
        .expect("delete should succeed after todos are resolved");
        let absent = delete_session_with_archive_in(
            &test_session_dir.sessions_dir,
            session_id,
            None,
            &mut archive_codex_thread,
        )
        .expect("deleting an absent session should be harmless");

        assert_eq!(
            (kept, removed, absent, archive_calls.into_inner(),),
            (false, true, false, vec![(session_id.to_string(), true)],),
        );
    }

    #[rstest]
    fn explicit_delete_removes_undecodable_session_without_archiving(
        test_session_dir: TestSessionDir,
    ) {
        let session_id = "session-with-invalid-data";
        let session = make_session(session_id, Engine::Codex);
        super::super::save_session_to(&test_session_dir.sessions_dir, &session)
            .expect("session save should succeed");
        super::super::database::open_connection(&test_session_dir.sessions_dir)
            .expect("database should open")
            .execute(
                "UPDATE sessions SET data = ?1 WHERE session_id = ?2",
                ["{", session_id],
            )
            .expect("session data should become undecodable");
        let archive_calls = RefCell::new(Vec::new());

        let removed = delete_session_with_archive_in(
            &test_session_dir.sessions_dir,
            session_id,
            None,
            |id| {
                archive_calls.borrow_mut().push(id.to_string());
                Ok(())
            },
        )
        .expect("undecodable session should still be deletable");
        let row_exists = super::super::database::open_connection(&test_session_dir.sessions_dir)
            .expect("database should open")
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sessions WHERE session_id = ?1)",
                [session_id],
                |row| row.get::<_, bool>(0),
            )
            .expect("session row should be queried");

        assert_eq!(
            (removed, archive_calls.into_inner(), row_exists),
            (true, Vec::<String>::new(), false),
        );
    }

    #[rstest]
    fn explicit_delete_does_not_create_a_missing_sessions_directory(
        test_session_dir: TestSessionDir,
    ) {
        let sessions_dir = test_session_dir.temp_dir.path().join("missing-sessions");
        let archive_calls = RefCell::new(Vec::new());

        let removed =
            delete_session_with_archive_in(&sessions_dir, "session-not-found", None, |id| {
                archive_calls.borrow_mut().push(id.to_string());
                Ok(())
            })
            .expect("deleting from a missing directory should be harmless");

        assert_eq!(
            (removed, sessions_dir.exists(), archive_calls.into_inner()),
            (false, false, Vec::<String>::new()),
        );
    }

    #[rstest]
    fn deletes_session_attachments_when_archived_session_is_removed(
        test_session_dir: TestSessionDir,
    ) {
        let session_id = "session-with-files";
        let session = make_session(session_id, Engine::Claude);
        super::super::save_session_to(&test_session_dir.sessions_dir, &session)
            .expect("session save should succeed");
        let storage_root = test_session_dir.temp_dir.path().join("attachments");
        let digest = crate::shared::hex::encode(&sha2::Sha256::digest(session_id.as_bytes()));
        let session_storage = storage_root.join(digest);
        fs::create_dir_all(&session_storage).expect("attachment directory should be created");
        fs::write(session_storage.join("stored-file"), b"fixture bytes")
            .expect("attachment should be written");

        let removed = delete_session_with_archive_in(
            &test_session_dir.sessions_dir,
            session_id,
            Some(&storage_root),
            |_| Ok(()),
        )
        .expect("session deletion should succeed");

        assert_eq!((removed, session_storage.exists()), (true, false));
    }
}
