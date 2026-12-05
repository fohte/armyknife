use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;
use chrono::{DateTime, TimeDelta, Utc};

use crate::commands::agent::types::{Engine, Session, SessionStatus};

use super::archive::{ArchiveLogContext, archive_codex_thread_before_delete_with};
use super::pane_liveness::SessionPaneState;

pub(super) fn cleanup_stale_sessions_in_with_archive_at<F, G, A>(
    dir: &Path,
    pane_state: &impl SessionPaneState,
    cwd_exists: G,
    now: DateTime<Utc>,
    archive_codex_thread: A,
) -> Result<bool>
where
    G: Fn(&Path) -> bool,
    A: FnMut(&str) -> anyhow::Result<()>,
{
    cleanup_stale_sessions_in_with_archive_at_storage(
        dir,
        None,
        pane_state,
        cwd_exists,
        now,
        archive_codex_thread,
    )
}

pub(super) fn cleanup_stale_sessions_in_with_archive_at_storage<G, A>(
    dir: &Path,
    storage_root: Option<&Path>,
    pane_state: &impl SessionPaneState,
    cwd_exists: G,
    now: DateTime<Utc>,
    archive_codex_thread: A,
) -> Result<bool>
where
    G: Fn(&Path) -> bool,
    A: FnMut(&str) -> anyhow::Result<()>,
{
    cleanup_stale_sessions_in_with_archive_at_storage_and_crit_cleanup(
        dir,
        storage_root,
        pane_state,
        cwd_exists,
        now,
        archive_codex_thread,
        crate::commands::agent::crit::stop_expired_session_daemons,
    )
}

fn cleanup_stale_sessions_in_with_archive_at_storage_and_crit_cleanup<G, A, C>(
    dir: &Path,
    storage_root: Option<&Path>,
    pane_state: &impl SessionPaneState,
    cwd_exists: G,
    now: DateTime<Utc>,
    mut archive_codex_thread: A,
    mut stop_expired_crit_daemons: C,
) -> Result<bool>
where
    G: Fn(&Path) -> bool,
    A: FnMut(&str) -> anyhow::Result<()>,
    C: FnMut(&Session, &Path) -> anyhow::Result<()>,
{
    if !dir.exists() {
        return Ok(false);
    }

    let retention = TimeDelta::days(super::ENDED_SESSION_RETENTION_DAYS);
    let context = CleanupContext {
        now,
        retention,
        pane_state,
    };
    let sessions = super::database::all_sessions(dir)?;
    let uncollectable_session_ancestors = if sessions
        .iter()
        .any(|session| is_collectable(session, &context, PaneQuery::Cached))
    {
        uncollectable_session_ancestors(&sessions, &context)
    } else {
        HashSet::new()
    };
    let mut changed_any = false;

    for session in &sessions {
        let session_id = session.session_id.as_str();
        if is_collectable(session, &context, PaneQuery::Cached) {
            if !uncollectable_session_ancestors.contains(session_id) {
                changed_any |= collect_expired_session(
                    dir,
                    storage_root,
                    session_id,
                    &context,
                    session.status == SessionStatus::Paused,
                    &mut archive_codex_thread,
                    &mut stop_expired_crit_daemons,
                );
            }
            continue;
        }

        let stale_pane = session.status != SessionStatus::Ended
            && session
                .tmux_info
                .as_ref()
                .is_some_and(|info| pane_state.is_alive(info) == Some(false));
        let orphaned = session.status != SessionStatus::Ended && !cwd_exists(&session.cwd);

        if (stale_pane || orphaned)
            && archive_stale_session(dir, session_id, session, stale_pane, now, &cwd_exists)
        {
            changed_any = true;
            crate::shared::cleanup::withdraw_ended_session_cards(dir, session_id);
        }
    }

    Ok(changed_any)
}

fn uncollectable_session_ancestors<'a>(
    sessions: &'a [Session],
    context: &CleanupContext<'_>,
) -> HashSet<&'a str> {
    sessions
        .iter()
        .filter(|session| !is_collectable(session, context, PaneQuery::Cached))
        .flat_map(|session| session.ancestor_session_ids.iter().map(String::as_str))
        .collect()
}

fn collect_expired_session<A, C>(
    dir: &Path,
    storage_root: Option<&Path>,
    session_id: &str,
    context: &CleanupContext<'_>,
    serialize_with_wake: bool,
    archive_codex_thread: &mut A,
    stop_expired_crit_daemons: &mut C,
) -> bool
where
    A: FnMut(&str) -> anyhow::Result<()>,
    C: FnMut(&Session, &Path) -> anyhow::Result<()>,
{
    let _wake_lock = if serialize_with_wake {
        match super::lock_session_for_wake(dir, session_id) {
            Ok(lock) => Some(lock),
            Err(error) => {
                warn_cleanup_entry_failure(session_id, "lock_wake", &error);
                return false;
            }
        }
    } else {
        None
    };
    // Keep todo state stable so an incomplete todo cannot keep a session after its thread is archived.
    let _todo_resolution_lock = match super::lock_agent_todo_resolution(dir, session_id) {
        Ok(lock) => lock,
        Err(error) => {
            warn_cleanup_entry_failure(session_id, "lock_todo_resolution", &error);
            return false;
        }
    };
    let Some((session_lock, current)) =
        lock_and_load_session_for_cleanup(dir, session_id, "collection")
    else {
        return false;
    };
    if !is_collectable(&current, context, PaneQuery::Fresh) {
        return false;
    }

    let session_lock = if current.engine == Engine::Codex {
        match session_lock.has_incomplete_todos() {
            Ok(true) => return false,
            Ok(false) => {}
            Err(error) => {
                warn_cleanup_entry_failure(session_id, "check_incomplete_todos", &error);
                return false;
            }
        }
        let snapshot = match super::serialize_session(&current) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                warn_cleanup_entry_failure(session_id, "snapshot_before_archive", &error);
                return false;
            }
        };
        drop(session_lock);
        archive_codex_thread_before_delete_with(
            &current,
            archive_codex_thread,
            ArchiveLogContext::Store,
        );
        let Some((session_lock, current)) =
            lock_and_load_session_for_cleanup(dir, session_id, "collection_after_archive")
        else {
            return false;
        };
        let current_snapshot = match super::serialize_session(&current) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                warn_cleanup_entry_failure(session_id, "snapshot_after_archive", &error);
                return false;
            }
        };
        if current_snapshot != snapshot || !is_collectable(&current, context, PaneQuery::Fresh) {
            return false;
        }
        session_lock
    } else {
        session_lock
    };

    let removed = match session_lock.delete() {
        Ok(removed) => removed,
        Err(error) => {
            warn_cleanup_entry_failure(session_id, "delete", &error);
            false
        }
    };
    drop(session_lock);
    if removed
        && let Some(storage_root) = storage_root
        && let Err(error) =
            crate::commands::agent::file::remove_session_storage(storage_root, session_id)
    {
        warn_cleanup_entry_failure(session_id, "delete_attachment_files", &error);
    }
    if removed {
        tracing::info!(
            target: "armyknife::commands::agent::store",
            event = "agent.store.cleanup.session_deleted",
            session = %session_id,
            reason = "retention_expired",
        );
    }
    if removed && let Err(error) = stop_expired_crit_daemons(&current, dir) {
        warn_cleanup_entry_failure(session_id, "stop_expired_crit_daemons", &error);
    }
    removed
}

fn archive_stale_session<G>(
    dir: &Path,
    session_id: &str,
    session: &Session,
    stale_pane: bool,
    now: DateTime<Utc>,
    cwd_exists: &G,
) -> bool
where
    G: Fn(&Path) -> bool,
{
    let _delivery_lock = match super::database::lock_watch_web_until_done_delivery(dir, session_id)
    {
        Ok(lock) => lock,
        Err(error) => {
            warn_cleanup_entry_failure(session_id, "lock_until_done_delivery", &error);
            return false;
        }
    };
    let Some((session_lock, mut current)) =
        lock_and_load_session_for_cleanup(dir, session_id, "archive")
    else {
        return false;
    };
    if current.archived_at.is_some()
        || current.updated_at != session.updated_at
        || (stale_pane
            && (current.status != session.status || current.tmux_info != session.tmux_info))
    {
        return false;
    }

    let still_orphaned = current.status != SessionStatus::Ended && !cwd_exists(&current.cwd);
    let reason = match (stale_pane, still_orphaned) {
        (true, true) => "pane_missing_and_cwd_missing",
        (true, false) => "pane_missing",
        (false, true) => "cwd_missing",
        (false, false) => return false,
    };
    current.archived_at = Some(now);
    if let Err(error) = session_lock.save(&current) {
        warn_cleanup_entry_failure(session_id, "save_archive_state", &error);
        return false;
    }
    tracing::info!(
        target: "armyknife::commands::agent::store",
        event = "agent.store.cleanup.session_archived",
        session = %session_id,
        reason,
    );
    if let Err(error) = super::database::clear_watch_web_until_done_wait(dir, session_id) {
        warn_cleanup_entry_failure(session_id, "clear_until_done_wait", &error);
    }
    true
}

fn lock_and_load_session_for_cleanup(
    dir: &Path,
    session_id: &str,
    operation: &str,
) -> Option<(super::SessionLock, Session)> {
    let session_lock = match super::lock_session_for_update(dir, session_id) {
        Ok(lock) => lock,
        Err(error) => {
            warn_cleanup_entry_failure(session_id, &format!("lock_for_{operation}"), &error);
            return None;
        }
    };
    let session = match session_lock.load() {
        Ok(Some(session)) => session,
        Ok(None) => return None,
        Err(error) => {
            warn_cleanup_entry_failure(session_id, &format!("reload_for_{operation}"), &error);
            return None;
        }
    };

    Some((session_lock, session))
}

fn warn_cleanup_entry_failure(session_id: &str, operation: &str, error: &impl std::fmt::Display) {
    tracing::warn!(
        target: "armyknife::commands::agent::store",
        event = "agent.store.cleanup_entry_failed",
        session = session_id,
        operation,
        error = %error,
    );
}

struct CleanupContext<'a> {
    now: DateTime<Utc>,
    retention: TimeDelta,
    pane_state: &'a dyn SessionPaneState,
}

#[derive(Clone, Copy)]
enum PaneQuery {
    Cached,
    Fresh,
}

fn is_collectable(session: &Session, context: &CleanupContext<'_>, pane_query: PaneQuery) -> bool {
    if session.status == SessionStatus::Paused
        && session.tmux_info.as_ref().is_some_and(|info| {
            let ownership = match pane_query {
                PaneQuery::Cached => context
                    .pane_state
                    .belongs_to_session(info, &session.session_id),
                PaneQuery::Fresh => context
                    .pane_state
                    .recheck_belongs_to_session(info, &session.session_id),
            };
            ownership != Some(false)
        })
    {
        return false;
    }

    if session.archived_at.is_some() {
        is_expired_archive(session, context.now, context.retention)
    } else {
        is_expired_ended(session, context.now, context.retention)
    }
}

fn is_expired_archive(session: &Session, now: DateTime<Utc>, retention: TimeDelta) -> bool {
    session
        .archived_at
        .as_ref()
        .is_some_and(|archived_at| now - *archived_at > retention)
}

fn is_expired_ended(session: &Session, now: DateTime<Utc>, retention: TimeDelta) -> bool {
    matches!(session.status, SessionStatus::Ended | SessionStatus::Paused)
        && now - session.updated_at > retention
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::test_support::{agent_card_state, session_end_cards};
    use crate::commands::agent::types::{SessionStatus, TmuxInfo};
    use crate::shared::testing::capture_json_events;
    use chrono::Utc;
    use rstest::{fixture, rstest};
    use std::cell::RefCell;
    use std::fs;
    use std::path::PathBuf;
    use tempfile::TempDir;

    struct TestSessionDir {
        _temp_dir: TempDir,
        sessions_dir: PathBuf,
    }

    struct IncompleteTodoSession {
        test_session_dir: TestSessionDir,
        now: chrono::DateTime<Utc>,
        session_id: String,
        todo_seq: i64,
    }

    struct ExpiredPausedSession {
        test_session_dir: TestSessionDir,
        now: chrono::DateTime<Utc>,
        session: Session,
    }

    struct TestPaneState<A, P, R> {
        is_alive: A,
        belongs_to_session: P,
        recheck_belongs_to_session: R,
    }

    impl<A, P, R> TestPaneState<A, P, R> {
        fn new(is_alive: A, belongs_to_session: P, recheck_belongs_to_session: R) -> Self {
            Self {
                is_alive,
                belongs_to_session,
                recheck_belongs_to_session,
            }
        }
    }

    impl<A, P, R> SessionPaneState for TestPaneState<A, P, R>
    where
        A: Fn(&TmuxInfo) -> Option<bool>,
        P: Fn(&TmuxInfo, &str) -> Option<bool>,
        R: Fn(&TmuxInfo, &str) -> Option<bool>,
    {
        fn is_alive(&self, info: &TmuxInfo) -> Option<bool> {
            (self.is_alive)(info)
        }

        fn belongs_to_session(&self, info: &TmuxInfo, session_id: &str) -> Option<bool> {
            (self.belongs_to_session)(info, session_id)
        }

        fn recheck_belongs_to_session(&self, info: &TmuxInfo, session_id: &str) -> Option<bool> {
            (self.recheck_belongs_to_session)(info, session_id)
        }
    }

    #[fixture]
    fn test_session_dir() -> TestSessionDir {
        let temp_dir = TempDir::new().expect("temp directory creation should succeed");
        let sessions_dir = temp_dir.path().join("sessions");
        fs::create_dir_all(&sessions_dir).expect("sessions directory creation should succeed");
        TestSessionDir {
            _temp_dir: temp_dir,
            sessions_dir,
        }
    }

    #[fixture]
    fn expired_paused_session(test_session_dir: TestSessionDir) -> ExpiredPausedSession {
        let now = Utc::now();
        let mut session = make_session("paused-descendant", Engine::Claude);
        session.status = SessionStatus::Paused;
        session.updated_at = now - TimeDelta::days(super::super::ENDED_SESSION_RETENTION_DAYS + 1);
        super::super::save_session_to(&test_session_dir.sessions_dir, &session)
            .expect("expired paused session should save");
        ExpiredPausedSession {
            test_session_dir,
            now,
            session,
        }
    }

    fn stored_session_ids(sessions_dir: &Path) -> Vec<String> {
        super::super::database::all_sessions(sessions_dir)
            .expect("sessions should load")
            .into_iter()
            .map(|session| session.session_id)
            .collect()
    }

    #[fixture]
    fn incomplete_todo_session(test_session_dir: TestSessionDir) -> IncompleteTodoSession {
        use super::super::database::add_agent_todo;

        let now = Utc::now();
        let session_id = "session-with-todo".to_string();
        let mut session = make_session(&session_id, Engine::Codex);
        session.crit_urls = vec!["http://review.example.test:43120/review".to_string()];
        session.status = SessionStatus::Ended;
        session.updated_at = now - TimeDelta::days(super::super::ENDED_SESSION_RETENTION_DAYS + 1);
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
            now,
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

    #[derive(Debug)]
    struct CleanupLogCase {
        session_id: &'static str,
        status: SessionStatus,
        pane_is_alive: bool,
        cwd_exists: bool,
        retention_expired: bool,
        expected_event: &'static str,
        expected_reason: &'static str,
    }

    #[rstest]
    #[case::pane_missing(CleanupLogCase {
        session_id: "stale-session",
        status: SessionStatus::Stopped,
        pane_is_alive: false,
        cwd_exists: true,
        retention_expired: false,
        expected_event: "agent.store.cleanup.session_archived",
        expected_reason: "pane_missing",
    })]
    #[case::cwd_missing(CleanupLogCase {
        session_id: "stale-session",
        status: SessionStatus::Stopped,
        pane_is_alive: true,
        cwd_exists: false,
        retention_expired: false,
        expected_event: "agent.store.cleanup.session_archived",
        expected_reason: "cwd_missing",
    })]
    #[case::pane_and_cwd_missing(CleanupLogCase {
        session_id: "stale-session",
        status: SessionStatus::Stopped,
        pane_is_alive: false,
        cwd_exists: false,
        retention_expired: false,
        expected_event: "agent.store.cleanup.session_archived",
        expected_reason: "pane_missing_and_cwd_missing",
    })]
    #[case::retention_expired(CleanupLogCase {
        session_id: "expired-session",
        status: SessionStatus::Ended,
        pane_is_alive: true,
        cwd_exists: true,
        retention_expired: true,
        expected_event: "agent.store.cleanup.session_deleted",
        expected_reason: "retention_expired",
    })]
    fn cleanup_logs_session_action_and_reason(
        test_session_dir: TestSessionDir,
        #[case] case: CleanupLogCase,
    ) {
        let now = Utc::now();
        let mut session = make_session(case.session_id, Engine::Claude);
        session.status = case.status;
        session.updated_at = if case.retention_expired {
            now - TimeDelta::days(super::super::ENDED_SESSION_RETENTION_DAYS + 1)
        } else {
            now
        };
        super::super::save_session_to(&test_session_dir.sessions_dir, &session)
            .expect("session save should succeed");

        let pane_state = TestPaneState::new(
            |_| Some(case.pane_is_alive),
            |_, _| Some(false),
            |_, _| Some(false),
        );
        let (changed, events) = capture_json_events(tracing::Level::INFO, || {
            cleanup_stale_sessions_in_with_archive_at_storage_and_crit_cleanup(
                &test_session_dir.sessions_dir,
                None,
                &pane_state,
                |_| case.cwd_exists,
                now,
                |_| Ok(()),
                |_, _| Ok(()),
            )
            .expect("session cleanup should succeed")
        });

        assert_eq!(
            (changed, events),
            (
                true,
                vec![serde_json::json!({
                    "event": case.expected_event,
                    "session": case.session_id,
                    "reason": case.expected_reason,
                })],
            ),
        );
    }

    #[rstest]
    #[case::same_session_pane(Some(true), Some(true), false)]
    #[case::pane_is_missing(Some(false), Some(false), true)]
    #[case::pane_is_reused(Some(true), Some(false), true)]
    #[case::tmux_state_is_unknown(None, None, false)]
    fn expired_paused_session_is_collected_only_without_its_pane(
        expired_paused_session: ExpiredPausedSession,
        #[case] pane_is_alive: Option<bool>,
        #[case] pane_belongs_to_session: Option<bool>,
        #[case] expected_removed: bool,
    ) {
        let pane_state = TestPaneState::new(
            move |_| pane_is_alive,
            move |_, _| pane_belongs_to_session,
            move |_, _| pane_belongs_to_session,
        );
        let changed = cleanup_stale_sessions_in_with_archive_at_storage_and_crit_cleanup(
            &expired_paused_session.test_session_dir.sessions_dir,
            None,
            &pane_state,
            |_| true,
            expired_paused_session.now,
            |_| Ok(()),
            |_, _| Ok(()),
        )
        .expect("session cleanup should succeed");
        let session_ids = stored_session_ids(&expired_paused_session.test_session_dir.sessions_dir);
        assert_eq!(
            (changed, session_ids),
            (
                expected_removed,
                if expected_removed {
                    Vec::new()
                } else {
                    vec![expired_paused_session.session.session_id]
                },
            ),
        );
    }

    #[rstest]
    fn fresh_pane_ownership_recheck_preserves_a_session_resumed_during_cleanup(
        expired_paused_session: ExpiredPausedSession,
    ) {
        let pane_state = TestPaneState::new(|_| Some(false), |_, _| Some(false), |_, _| Some(true));
        let changed = cleanup_stale_sessions_in_with_archive_at_storage_and_crit_cleanup(
            &expired_paused_session.test_session_dir.sessions_dir,
            None,
            &pane_state,
            |_| true,
            expired_paused_session.now,
            |_| Ok(()),
            |_, _| Ok(()),
        )
        .expect("session cleanup should succeed");
        let session_ids = stored_session_ids(&expired_paused_session.test_session_dir.sessions_dir);

        assert_eq!(
            (changed, session_ids),
            (false, vec![expired_paused_session.session.session_id])
        );
    }

    #[rstest]
    fn expired_ancestor_remains_while_paused_descendant_has_its_pane(
        expired_paused_session: ExpiredPausedSession,
    ) {
        let sessions_dir = &expired_paused_session.test_session_dir.sessions_dir;
        let now = expired_paused_session.now;
        let mut ancestor = make_session("expired-ancestor", Engine::Claude);
        ancestor.status = SessionStatus::Ended;
        ancestor.updated_at = now - TimeDelta::days(super::super::ENDED_SESSION_RETENTION_DAYS + 1);
        super::super::save_session_to(sessions_dir, &ancestor).expect("ancestor should save");

        let mut descendant = expired_paused_session.session;
        descendant.ancestor_session_ids = vec![ancestor.session_id.clone()];
        super::super::save_session_to(sessions_dir, &descendant).expect("descendant should save");

        let descendant_id = descendant.session_id.clone();
        let pane_state = TestPaneState::new(
            |_| Some(true),
            move |_, session_id| Some(session_id == descendant_id.as_str()),
            move |_, session_id| Some(session_id == "paused-descendant"),
        );
        let changed = cleanup_stale_sessions_in_with_archive_at_storage_and_crit_cleanup(
            sessions_dir,
            None,
            &pane_state,
            |_| true,
            now,
            |_| Ok(()),
            |_, _| Ok(()),
        )
        .expect("session cleanup should succeed");
        let session_ids = stored_session_ids(sessions_dir);

        assert_eq!(
            (changed, session_ids),
            (false, vec![ancestor.session_id, descendant.session_id],),
        );
    }

    #[rstest]
    fn expired_ended_session_is_collected_even_when_its_pane_matches(
        test_session_dir: TestSessionDir,
    ) {
        let now = Utc::now();
        let session_id = "ended-session";
        let mut session = make_session(session_id, Engine::Claude);
        session.status = SessionStatus::Ended;
        session.updated_at = now - TimeDelta::days(super::super::ENDED_SESSION_RETENTION_DAYS + 1);
        super::super::save_session_to(&test_session_dir.sessions_dir, &session)
            .expect("session save should succeed");

        let pane_state = TestPaneState::new(|_| Some(true), |_, _| Some(true), |_, _| Some(true));
        let changed = cleanup_stale_sessions_in_with_archive_at_storage_and_crit_cleanup(
            &test_session_dir.sessions_dir,
            None,
            &pane_state,
            |_| true,
            now,
            |_| Ok(()),
            |_, _| Ok(()),
        )
        .expect("session cleanup should succeed");
        let session_ids = stored_session_ids(&test_session_dir.sessions_dir);

        assert_eq!((changed, session_ids), (true, Vec::<String>::new()));
    }

    #[rstest]
    #[case::pane_gone(false, true, true)]
    #[case::cwd_gone(true, false, true)]
    #[case::live_session(true, true, false)]
    fn stale_session_cleanup_withdraws_unanswered_cards(
        test_session_dir: TestSessionDir,
        #[case] pane_is_alive: bool,
        #[case] cwd_exists: bool,
        #[case] is_archived: bool,
    ) {
        let TestSessionDir { sessions_dir, .. } = test_session_dir;
        let now = Utc::now();
        let session_id = "session-with-cards";
        let mut session = make_session(session_id, Engine::Claude);
        session.updated_at = now;
        super::super::save_session_to(&sessions_dir, &session)
            .expect("session save should succeed");
        session_end_cards().add_to(&sessions_dir, session_id);

        let pane_state = TestPaneState::new(
            |_| Some(pane_is_alive),
            |_, _| Some(false),
            |_, _| Some(false),
        );
        cleanup_stale_sessions_in_with_archive_at(
            &sessions_dir,
            &pane_state,
            |_| cwd_exists,
            now,
            |_| Ok(()),
        )
        .expect("stale session cleanup should succeed");

        let archived_at = super::super::load_session_from(&sessions_dir, session_id)
            .expect("session lookup should succeed")
            .expect("session should remain stored")
            .archived_at;
        let withdrawn_comment =
            is_archived.then_some("Withdrawn because the session ended.".to_string());
        let withdrawal_reason = is_archived.then_some(super::super::WithdrawalReason::SessionEnded);
        assert_eq!(
            (
                archived_at,
                agent_card_state(&sessions_dir, session_id).expect("agent cards should load"),
            ),
            (
                is_archived.then_some(now),
                (
                    vec![
                        (1, Some(super::super::TodoResolution::Completed), None, None),
                        (
                            2,
                            is_archived.then_some(super::super::TodoResolution::Withdrawn),
                            withdrawal_reason,
                            withdrawn_comment.clone(),
                        ),
                    ],
                    vec![
                        (1, None, true, None, None),
                        (
                            2,
                            is_archived.then_some(super::super::ProposalResolution::Withdrawn),
                            is_archived,
                            withdrawal_reason,
                            withdrawn_comment,
                        ),
                    ],
                ),
            ),
        );
    }

    #[rstest]
    fn archiving_a_stale_session_clears_its_until_done_state(test_session_dir: TestSessionDir) {
        let now = Utc::now();
        let session_id = "session-with-until-done-wait";
        let mut session = make_session(session_id, Engine::Claude);
        session.updated_at = now;
        super::super::save_session_to(&test_session_dir.sessions_dir, &session)
            .expect("session save should succeed");
        let targets = vec!["https://github.com/sample-org/sample-repo/pull/23".to_owned()];
        super::super::database::set_watch_web_later_after_until_done(
            &test_session_dir.sessions_dir,
            session_id,
            "sample-task",
            &targets,
            session.updated_at,
        )
        .expect("until-done wait should save");
        super::super::database::set_watch_web_until_done_needs_action(
            &test_session_dir.sessions_dir,
            session_id,
            "sample-task",
            true,
        )
        .expect("needs-action state should save");

        let archived = archive_stale_session(
            &test_session_dir.sessions_dir,
            session_id,
            &session,
            false,
            now,
            &|_| false,
        );

        assert_eq!(
            (
                archived,
                super::super::load_session_from(&test_session_dir.sessions_dir, session_id)
                    .expect("session lookup should succeed")
                    .and_then(|session| session.archived_at),
                super::super::WatchWebReadStore::open(&test_session_dir.sessions_dir)
                    .watch_web_until_done_waits()
                    .expect("waits should load"),
                super::super::database::watch_web_until_done_needs_action(
                    &test_session_dir.sessions_dir,
                    &[session_id.to_owned()],
                )
                .expect("needs-action state should load"),
            ),
            (true, Some(now), Vec::new(), Vec::new()),
        );
    }

    #[rstest]
    fn cleanup_skips_archive_until_incomplete_todos_are_resolved(
        incomplete_todo_session: IncompleteTodoSession,
    ) {
        use super::super::database::{TodoResolution, resolve_agent_todo};

        let IncompleteTodoSession {
            test_session_dir,
            now,
            session_id,
            todo_seq,
        } = incomplete_todo_session;
        let session_id = session_id.as_str();
        let archive_calls = RefCell::new(Vec::new());
        let crit_cleanup_calls = RefCell::new(Vec::new());
        let mut archive_codex_thread = |id: &str| {
            archive_calls.borrow_mut().push(id.to_string());
            Ok(())
        };
        let mut stop_expired_crit_daemons = |session: &Session, _dir: &Path| {
            crit_cleanup_calls
                .borrow_mut()
                .push(session.session_id.clone());
            Ok(())
        };
        let pane_state = TestPaneState::new(|_| None, |_, _| Some(false), |_, _| Some(false));
        let mut cleanup = || {
            cleanup_stale_sessions_in_with_archive_at_storage_and_crit_cleanup(
                &test_session_dir.sessions_dir,
                None,
                &pane_state,
                |_| true,
                now,
                &mut archive_codex_thread,
                &mut stop_expired_crit_daemons,
            )
            .expect("session cleanup should succeed")
        };

        let kept_results = vec![cleanup(), cleanup()];
        resolve_agent_todo(
            &test_session_dir.sessions_dir,
            session_id,
            todo_seq,
            TodoResolution::Completed,
            Some("Done"),
        )
        .expect("todo should be resolved");
        let removed = cleanup();
        let is_stored = super::super::load_session_from(&test_session_dir.sessions_dir, session_id)
            .expect("session lookup should succeed")
            .is_some();

        assert_eq!(
            (
                kept_results,
                removed,
                archive_calls.into_inner(),
                crit_cleanup_calls.into_inner(),
                is_stored,
            ),
            (
                vec![false, false],
                true,
                vec![session_id.to_string()],
                vec![session_id.to_string()],
                false,
            ),
        );
    }
}
