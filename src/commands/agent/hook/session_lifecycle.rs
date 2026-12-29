use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::ExitStatus;

use anyhow::Result;
use chrono::Utc;

use super::super::{
    store,
    types::{Engine, Session, SessionStatus},
};
use super::side_effects::SideEffects;

pub(super) fn codex_process_exited(session_id: &str, status: ExitStatus) -> Result<()> {
    let sessions_dir = store::sessions_dir()?;
    codex_process_exited_in(session_id, status, &sessions_dir, &SideEffects::all())
}

pub(super) fn end_codex_session(session_id: &str) -> Result<()> {
    let sessions_dir = store::sessions_dir()?;
    end_codex_session_in(session_id, &sessions_dir, &SideEffects::all())
}

pub(super) fn mark_session_ended_after_close(session_id: &str) -> Result<()> {
    let sessions_dir = store::sessions_dir()?;
    mark_session_ended_after_close_in(session_id, &sessions_dir, &SideEffects::all())
}

pub(super) fn mark_session_ended_after_close_if_unchanged(
    expected_session: &Session,
    recheck_pending_work: bool,
) -> Result<bool> {
    let sessions_dir = store::sessions_dir()?;
    let tasks_root = recheck_pending_work
        .then(super::super::bg_tasks::tasks_dir)
        .transpose()?;
    mark_session_ended_after_close_if_unchanged_in(
        expected_session,
        &sessions_dir,
        tasks_root.as_deref(),
        &SideEffects::all(),
    )
}

fn mark_session_ended_after_close_if_unchanged_in(
    expected_session: &Session,
    sessions_dir: &Path,
    tasks_root: Option<&Path>,
    side_effects: &SideEffects,
) -> Result<bool> {
    let (matched, ended_session) = if let Some(tasks_root) = tasks_root {
        super::super::bg_tasks::with_pending_scan_in(
            tasks_root,
            &expected_session.session_id,
            |scan| {
                if scan.stale_cleared {
                    store::touch_session_in(sessions_dir, &expected_session.session_id)?;
                }
                if scan.pending {
                    return Ok((false, None));
                }
                end_session_if_unchanged(expected_session, sessions_dir, true)
            },
        )?
    } else {
        end_session_if_unchanged(expected_session, sessions_dir, false)?
    };

    if matched {
        store::mark_session_closed_from(sessions_dir, &expected_session.session_id)?;
    }

    if let Some(session) = ended_session {
        finish_ended_session(&session.session_id, &session, sessions_dir, side_effects);
    }

    Ok(matched)
}

fn end_session_if_unchanged(
    expected_session: &Session,
    sessions_dir: &Path,
    recheck_pending_work: bool,
) -> Result<(bool, Option<Session>)> {
    let Some(current_session) =
        store::load_session_from(sessions_dir, &expected_session.session_id)?
    else {
        return Ok((false, None));
    };
    if current_session.status != expected_session.status
        || current_session.updated_at != expected_session.updated_at
    {
        return Ok((false, None));
    }
    if current_session.engine == Engine::Claude {
        store::clear_watch_web_compaction(sessions_dir, &expected_session.session_id)?;
    }

    let mut matched = false;
    let mut ended_session = None;
    store::update_session_in(sessions_dir, &expected_session.session_id, |session| {
        if session.status != expected_session.status
            || session.updated_at != expected_session.updated_at
            || (recheck_pending_work
                && (session.has_pending_bg_tasks() || session.has_pending_permission_requests()))
        {
            return false;
        }
        matched = true;
        if session.status == SessionStatus::Ended {
            return false;
        }

        session.status = SessionStatus::Ended;
        session.sweep_signaled = false;
        session.updated_at = Utc::now();
        ended_session = Some(session.clone());
        true
    })?;

    Ok((matched, ended_session))
}

pub(super) fn mark_session_ended_after_close_in(
    session_id: &str,
    sessions_dir: &Path,
    side_effects: &SideEffects,
) -> Result<()> {
    let Some(current_session) = store::load_session_from(sessions_dir, session_id)? else {
        return Ok(());
    };
    if current_session.engine == Engine::Claude {
        store::clear_watch_web_compaction(sessions_dir, session_id)?;
    }
    store::mark_session_closed_from(sessions_dir, session_id)?;

    let mut ended_session = None;
    store::update_session_in(sessions_dir, session_id, |session| {
        if session.status == SessionStatus::Ended {
            return false;
        }

        session.status = SessionStatus::Ended;
        session.sweep_signaled = false;
        session.updated_at = Utc::now();
        ended_session = Some(session.clone());
        true
    })?;

    if let Some(session) = ended_session {
        finish_ended_session(session_id, &session, sessions_dir, side_effects);
    }

    Ok(())
}

fn finish_ended_session(
    session_id: &str,
    session: &Session,
    sessions_dir: &Path,
    side_effects: &SideEffects,
) {
    crate::shared::cleanup::withdraw_ended_session_cards(sessions_dir, session_id);
    side_effects.remove_notification_group(session_id);
    side_effects.archive_tq_session(session_id);
    sync_session_tmux(session, sessions_dir, side_effects);
}

fn sync_session_tmux(session: &Session, sessions_dir: &Path, side_effects: &SideEffects) {
    side_effects.sync_tmux(
        session.tmux_info.as_ref().map(|info| info.pane_id.as_str()),
        Some(session.status),
        Some(session),
        None,
        sessions_dir,
    );
}

pub(super) fn codex_process_exited_in(
    session_id: &str,
    status: ExitStatus,
    sessions_dir: &Path,
    side_effects: &SideEffects,
) -> Result<()> {
    if status.signal().is_none() {
        return end_codex_session_with_policy(session_id, sessions_dir, side_effects, true);
    }

    // A signal, such as the OOM killer's, is not the user ending the session.
    if let Some(session) =
        transition_codex_session(session_id, sessions_dir, SessionStatus::Paused, true)?
    {
        sync_session_tmux(&session, sessions_dir, side_effects);
    }

    Ok(())
}

/// Records a Claude `SessionEnd`: `Paused` if armyknife requested the stop or
/// something other than the user may have stopped a session in tmux, and
/// `Ended` otherwise.
pub(super) fn claude_session_end_hook_in(
    session: &Session,
    reason: Option<&str>,
    sessions_dir: &Path,
    side_effects: &SideEffects,
) -> Result<()> {
    // Queried before the write lock is taken, so that it is not held across tmux.
    let interrupted = was_interrupted(session, reason, side_effects);

    let mut recorded = None;
    let mut ended = false;
    store::update_session_in(sessions_dir, &session.session_id, |session| {
        match preserve_sweep_pause(session) {
            SweepPauseOutcome::AlreadyPaused => {
                recorded = Some(session.clone());
                return false;
            }
            SweepPauseOutcome::Confirmed => {}
            // `a agent close` may have ended the session already.
            SweepPauseOutcome::NotRequested
                if interrupted && session.status != SessionStatus::Ended =>
            {
                session.status = SessionStatus::Paused;
                session.updated_at = Utc::now();
            }
            SweepPauseOutcome::NotRequested => {
                session.status = SessionStatus::Ended;
                session.updated_at = Utc::now();
                ended = true;
            }
        }
        session.restore_from_archive();
        recorded = Some(session.clone());
        true
    })?;

    let Some(session) = recorded else {
        return Ok(());
    };
    // Checked after the cleanup, which a failure here must not skip because
    // `SessionEnd` is not delivered again.
    let compacting_cleared = store::clear_watch_web_compaction(sessions_dir, &session.session_id);
    if ended {
        finish_ended_session(&session.session_id, &session, sessions_dir, side_effects);
    } else {
        // Pushing the status keeps the pane option from dropping `Paused`.
        sync_session_tmux(&session, sessions_dir, side_effects);
    }
    compacting_cleared?;

    Ok(())
}

/// Claude reports `other` both when the user closes its pane and when a signal
/// or a tmux server shutdown stops it. Only a running server that no longer
/// lists the pane shows the former.
fn was_interrupted(session: &Session, reason: Option<&str>, side_effects: &SideEffects) -> bool {
    if reason != Some("other") {
        return false;
    }
    let (Some(info), Some(pane_pid)) = (&session.tmux_info, side_effects.pane_pid) else {
        return false;
    };

    match pane_pid(info.socket_path.as_deref(), &info.pane_id) {
        Ok(pid) => pid.is_some(),
        Err(error) => {
            // A broken tmux also lands here and keeps a closed pane's session.
            tracing::warn!(
                event = "agent.hook.session_end.pane_query_failed",
                session = %session.session_id,
                pane_id = %info.pane_id,
                error = %error,
                "could not query the tmux pane; keeping the session resumable"
            );
            true
        }
    }
}

pub(super) fn codex_session_end_hook_in(
    session_id: &str,
    sessions_dir: &Path,
    side_effects: &SideEffects,
) -> Result<()> {
    let mut session_for_sync = None;
    store::update_session_in(sessions_dir, session_id, |session| {
        if session.engine != Engine::Codex {
            return false;
        }

        if session.status == SessionStatus::Ended {
            session_for_sync = Some(session.clone());
            return false;
        }

        match preserve_sweep_pause(session) {
            SweepPauseOutcome::AlreadyPaused => {
                session_for_sync = Some(session.clone());
                return false;
            }
            SweepPauseOutcome::Confirmed => {
                session.restore_from_archive();
                session_for_sync = Some(session.clone());
                return true;
            }
            SweepPauseOutcome::NotRequested => {}
        }

        // A turn cut off by the shutdown leaves nothing new to read.
        if session.status_behind_permission_wait() == SessionStatus::Running {
            session.read_at.get_or_insert_with(Utc::now);
        }
        session.status = SessionStatus::Stopped;
        session.updated_at = Utc::now();
        session.restore_from_archive();
        session_for_sync = Some(session.clone());
        true
    })?;

    if let Some(session) = session_for_sync {
        sync_session_tmux(&session, sessions_dir, side_effects);
    }

    Ok(())
}

pub(super) enum SweepPauseOutcome {
    AlreadyPaused,
    Confirmed,
    NotRequested,
}

pub(super) fn preserve_sweep_pause(
    session: &mut super::super::types::Session,
) -> SweepPauseOutcome {
    if session.status == SessionStatus::Paused {
        return SweepPauseOutcome::AlreadyPaused;
    }
    if !session.sweep_signaled {
        return SweepPauseOutcome::NotRequested;
    }
    session.status = SessionStatus::Paused;
    session.sweep_signaled = false;
    SweepPauseOutcome::Confirmed
}

pub(super) fn end_codex_session_in(
    session_id: &str,
    sessions_dir: &Path,
    side_effects: &SideEffects,
) -> Result<()> {
    end_codex_session_with_policy(session_id, sessions_dir, side_effects, false)
}

fn end_codex_session_with_policy(
    session_id: &str,
    sessions_dir: &Path,
    side_effects: &SideEffects,
    preserve_sweep_pause: bool,
) -> Result<()> {
    if let Some(session) = transition_codex_session(
        session_id,
        sessions_dir,
        SessionStatus::Ended,
        preserve_sweep_pause,
    )? {
        finish_ended_session(session_id, &session, sessions_dir, side_effects);
    }

    Ok(())
}

/// Moves a Codex session that has not ended to `status`, returning the saved
/// record. `preserve_sweep_pause` also leaves alone a session that sweep paused
/// or asked to stop.
fn transition_codex_session(
    session_id: &str,
    sessions_dir: &Path,
    status: SessionStatus,
    preserve_sweep_pause: bool,
) -> Result<Option<Session>> {
    let mut transitioned = None;
    store::update_session_in(sessions_dir, session_id, |session| {
        if session.engine != Engine::Codex
            || session.status == SessionStatus::Ended
            || (preserve_sweep_pause
                && (session.status == SessionStatus::Paused || session.sweep_signaled))
        {
            return false;
        }

        session.status = status;
        session.sweep_signaled = false;
        session.updated_at = Utc::now();
        session.restore_from_archive();
        transitioned = Some(session.clone());
        true
    })?;

    Ok(transitioned)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex};

    use chrono::Utc;
    use rstest::{fixture, rstest};
    use rusqlite::OptionalExtension;
    use tempfile::TempDir;

    use super::super::side_effects::PanePidQuery;
    use super::*;
    use crate::commands::agent::test_support::expected_session_end_card_state;
    use crate::commands::agent::types::{
        Engine, HookEvent, HookInput, Session, SessionStatus, TmuxInfo,
    };
    use crate::infra::tmux;

    type RecordedIds = Arc<Mutex<Vec<String>>>;
    type RecordedSyncs = Arc<
        Mutex<
            Vec<(
                Option<String>,
                Option<SessionStatus>,
                Option<String>,
                std::path::PathBuf,
            )>,
        >,
    >;
    struct RecordingSideEffects {
        side_effects: SideEffects,
        removed: RecordedIds,
        archived: RecordedIds,
        synced: RecordedSyncs,
    }

    struct LifecycleTestContext {
        temp_dir: TempDir,
        sinks: RecordingSideEffects,
        session_end_cards: crate::commands::agent::test_support::SessionEndCardFixture,
    }

    #[fixture]
    fn lifecycle_test_context() -> LifecycleTestContext {
        LifecycleTestContext {
            temp_dir: TempDir::new().expect("temp dir"),
            sinks: recording_side_effects(),
            session_end_cards: crate::commands::agent::test_support::session_end_cards(),
        }
    }

    fn session(engine: Engine, status: SessionStatus, sweep_signaled: bool) -> Session {
        let now = Utc::now();
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: "thread-one".to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: "/tmp/test".into(),
            transcript_path: None,
            tty: None,
            tmux_info: Some(TmuxInfo {
                session_name: "main".to_string(),
                window_name: "agent".to_string(),
                window_index: 0,
                pane_id: "%42".to_string(),
                socket_path: None,
            }),
            status,
            created_at: now,
            updated_at: now,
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
            sweep_signaled,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            agent_status: None,
            agent_status_clear_pending: false,
            engine,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    fn start_compaction(sessions_dir: &Path, session: &Session) {
        let lock = store::lock_session_for_update(sessions_dir, &session.session_id)
            .expect("session lock should open");
        lock.queue_watch_web_compaction_started(Utc::now());
        lock.save(session).expect("compaction should start");
    }

    fn recording_side_effects() -> RecordingSideEffects {
        let removed = Arc::new(Mutex::new(Vec::new()));
        let archived = Arc::new(Mutex::new(Vec::new()));
        let synced = Arc::new(Mutex::new(Vec::new()));
        let mut side_effects = SideEffects::none();
        side_effects.removed_notification_groups = Some(removed.clone());
        side_effects.tq_archive = true;
        side_effects.tq_archive_calls = Some(archived.clone());
        side_effects.tmux_sync_calls = Some(synced.clone());
        RecordingSideEffects {
            side_effects,
            removed,
            archived,
            synced,
        }
    }

    fn compacting_state(sessions_dir: &Path, session_id: &str) -> Option<(bool, bool)> {
        rusqlite::Connection::open(sessions_dir.join("sessions.db"))
            .expect("open session database")
            .query_row(
                "SELECT COALESCE(is_compacting, 0), compacting_started_at IS NOT NULL
                 FROM watch_web_session_state WHERE session_id = ?1",
                [session_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .expect("load compacting state")
    }

    /// Makes every later attempt to clear the compacting state fail.
    fn fail_compacting_reset(sessions_dir: &Path) -> rusqlite::Connection {
        let connection =
            rusqlite::Connection::open(sessions_dir.join("sessions.db")).expect("open db");
        connection
            .execute_batch(
                "CREATE TRIGGER fail_compacting_reset
                 BEFORE UPDATE OF is_compacting ON watch_web_session_state
                 WHEN NEW.is_compacting = 0
                 BEGIN
                     SELECT RAISE(ABORT, 'compacting reset unavailable');
                 END;",
            )
            .expect("install compacting reset failure");
        connection
    }

    #[rstest]
    fn claude_session_end_cleans_up_when_compacting_state_cannot_be_cleared(
        lifecycle_test_context: LifecycleTestContext,
    ) {
        let LifecycleTestContext {
            temp_dir,
            sinks,
            session_end_cards,
        } = lifecycle_test_context;
        let existing = session(Engine::Claude, SessionStatus::Stopped, false);
        store::save_session_to(temp_dir.path(), &existing).expect("save session");
        session_end_cards.add_to(temp_dir.path(), "thread-one");
        start_compaction(temp_dir.path(), &existing);
        fail_compacting_reset(temp_dir.path());

        let result = claude_session_end_hook_in(
            &existing,
            Some("prompt_input_exit"),
            temp_dir.path(),
            &sinks.side_effects,
        );

        let updated = store::load_session_from(temp_dir.path(), "thread-one")
            .expect("load session")
            .expect("session exists");
        let actual = (
            result.is_err(),
            updated.status,
            sinks.removed.lock().expect("removed lock").clone(),
            sinks.archived.lock().expect("archive lock").clone(),
            sinks.synced.lock().expect("sync lock").clone(),
            crate::commands::agent::test_support::agent_card_state(temp_dir.path(), "thread-one")
                .expect("cards should load"),
        );
        assert_eq!(
            actual,
            (
                true,
                SessionStatus::Ended,
                vec!["thread-one".to_string()],
                vec!["thread-one".to_string()],
                vec![(
                    Some("%42".to_string()),
                    Some(SessionStatus::Ended),
                    Some("thread-one".to_string()),
                    temp_dir.path().to_path_buf(),
                )],
                expected_session_end_card_state(true),
            ),
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running, None, false)]
    #[case::running_behind_a_permission_wait(
        SessionStatus::WaitingInput,
        Some(SessionStatus::Running),
        false
    )]
    #[case::stopped(SessionStatus::Stopped, None, true)]
    #[case::stopped_behind_a_permission_wait(
        SessionStatus::WaitingInput,
        Some(SessionStatus::Stopped),
        true
    )]
    #[case::failed(SessionStatus::Failed, None, true)]
    fn codex_session_end_marks_a_cut_off_turn_read(
        #[case] status: SessionStatus,
        #[case] status_after_permission: Option<SessionStatus>,
        #[case] expected_unread: bool,
    ) {
        let temp_dir = TempDir::new().expect("temp dir");
        let mut existing = session(Engine::Codex, status, false);
        existing.status_after_permission = status_after_permission;
        store::save_session_to(temp_dir.path(), &existing).expect("save session");

        codex_session_end_hook_in("thread-one", temp_dir.path(), &SideEffects::none())
            .expect("Codex SessionEnd should be recorded");

        let updated = store::load_session_from(temp_dir.path(), "thread-one")
            .expect("load session")
            .expect("session exists");
        assert_eq!(
            (updated.status, updated.read_at.is_none()),
            (SessionStatus::Stopped, expected_unread),
        );
    }

    #[rstest]
    #[case::close_ends_claude_session(Engine::Claude, true)]
    #[case::codex_end_ends_codex_session(Engine::Codex, false)]
    fn ended_lifecycle_paths_withdraw_only_unanswered_cards(
        lifecycle_test_context: LifecycleTestContext,
        #[case] engine: Engine,
        #[case] is_close: bool,
    ) {
        let LifecycleTestContext {
            temp_dir,
            sinks,
            session_end_cards,
        } = lifecycle_test_context;
        store::save_session_to(
            temp_dir.path(),
            &session(engine, SessionStatus::Stopped, false),
        )
        .expect("save session");
        session_end_cards.add_to(temp_dir.path(), "thread-one");

        if is_close {
            mark_session_ended_after_close_in("thread-one", temp_dir.path(), &sinks.side_effects)
                .expect("close should end the session");
        } else {
            end_codex_session_in("thread-one", temp_dir.path(), &sinks.side_effects)
                .expect("Codex end should end the session");
        }

        let updated = store::load_session_from(temp_dir.path(), "thread-one")
            .expect("load session")
            .expect("session exists");
        let actual_cards =
            crate::commands::agent::test_support::agent_card_state(temp_dir.path(), "thread-one")
                .expect("cards should load");
        assert_eq!(
            (updated.status, actual_cards),
            (SessionStatus::Ended, expected_session_end_card_state(true)),
        );
    }

    #[rstest]
    #[case::codex_stopped(
        Engine::Codex,
        SessionStatus::Stopped,
        false,
        0,
        SessionStatus::Ended,
        true
    )]
    #[case::codex_failed(
        Engine::Codex,
        SessionStatus::Stopped,
        false,
        0x100,
        SessionStatus::Ended,
        true
    )]
    #[case::codex_killed(
        Engine::Codex,
        SessionStatus::Running,
        false,
        9,
        SessionStatus::Paused,
        false
    )]
    #[case::codex_paused(
        Engine::Codex,
        SessionStatus::Paused,
        false,
        0,
        SessionStatus::Paused,
        false
    )]
    #[case::codex_sweep_signaled(
        Engine::Codex,
        SessionStatus::Stopped,
        true,
        0,
        SessionStatus::Stopped,
        false
    )]
    #[case::codex_sweep_signaled_killed(
        Engine::Codex,
        SessionStatus::Stopped,
        true,
        15,
        SessionStatus::Stopped,
        false
    )]
    #[case::codex_ended_then_killed(
        Engine::Codex,
        SessionStatus::Ended,
        false,
        9,
        SessionStatus::Ended,
        false
    )]
    #[case::claude(
        Engine::Claude,
        SessionStatus::Stopped,
        false,
        0,
        SessionStatus::Stopped,
        false
    )]
    fn process_exit_ends_or_pauses_codex_sessions(
        lifecycle_test_context: LifecycleTestContext,
        #[case] engine: Engine,
        #[case] initial_status: SessionStatus,
        #[case] sweep_signaled: bool,
        #[case] raw_status: i32,
        #[case] expected_status: SessionStatus,
        #[case] finalized: bool,
    ) {
        let LifecycleTestContext {
            temp_dir,
            sinks,
            session_end_cards,
        } = lifecycle_test_context;
        store::save_session_to(
            temp_dir.path(),
            &session(engine, initial_status, sweep_signaled),
        )
        .expect("save session");
        session_end_cards.add_to(temp_dir.path(), "thread-one");

        codex_process_exited_in(
            "thread-one",
            ExitStatus::from_raw(raw_status),
            temp_dir.path(),
            &sinks.side_effects,
        )
        .expect("process exit should be recorded");

        let updated = store::load_session_from(temp_dir.path(), "thread-one")
            .expect("load session")
            .expect("session exists");
        let actual = (
            updated.status,
            sinks.removed.lock().expect("removed lock").clone(),
            sinks.archived.lock().expect("archive lock").clone(),
            sinks.synced.lock().expect("sync lock").clone(),
            updated.archived_at,
            crate::commands::agent::test_support::agent_card_state(temp_dir.path(), "thread-one")
                .expect("cards should load"),
        );
        let finalized_ids = if finalized {
            vec!["thread-one".to_string()]
        } else {
            Vec::new()
        };
        let expected_sync = if expected_status == initial_status {
            Vec::new()
        } else {
            vec![(
                Some("%42".to_string()),
                Some(expected_status),
                Some("thread-one".to_string()),
                temp_dir.path().to_path_buf(),
            )]
        };
        assert_eq!(
            actual,
            (
                expected_status,
                finalized_ids.clone(),
                finalized_ids,
                expected_sync,
                None,
                expected_session_end_card_state(finalized),
            ),
        );
    }

    /// Answers like a running server on which only the recorded pane is gone.
    fn recorded_pane_closed(socket_path: Option<&str>, pane_id: &str) -> tmux::Result<Option<u32>> {
        Ok((socket_path != Some("/tmp/recorded.sock") || pane_id != "%42").then_some(4242))
    }

    fn pane_open(_: Option<&str>, _: &str) -> tmux::Result<Option<u32>> {
        Ok(Some(4242))
    }

    fn server_stopped(_: Option<&str>, _: &str) -> tmux::Result<Option<u32>> {
        Err(tmux::TmuxError::Internal("no server running".to_string()))
    }

    #[rstest]
    #[case::user_closed_the_pane(
        Some("other"),
        recorded_pane_closed,
        true,
        SessionStatus::Stopped,
        SessionStatus::Ended
    )]
    #[case::signaled_with_the_pane_open(
        Some("other"),
        pane_open,
        true,
        SessionStatus::Running,
        SessionStatus::Paused
    )]
    #[case::tmux_server_stopped(
        Some("other"),
        server_stopped,
        true,
        SessionStatus::Running,
        SessionStatus::Paused
    )]
    #[case::outside_tmux(
        Some("other"),
        pane_open,
        false,
        SessionStatus::Stopped,
        SessionStatus::Ended
    )]
    #[case::user_exited(
        Some("prompt_input_exit"),
        pane_open,
        true,
        SessionStatus::Stopped,
        SessionStatus::Ended
    )]
    #[case::without_reason(None, pane_open, true, SessionStatus::Stopped, SessionStatus::Ended)]
    #[case::already_ended(
        Some("other"),
        server_stopped,
        true,
        SessionStatus::Ended,
        SessionStatus::Ended
    )]
    fn claude_session_end_pauses_only_interrupted_sessions(
        lifecycle_test_context: LifecycleTestContext,
        #[case] reason: Option<&str>,
        #[case] pane_pid: PanePidQuery,
        #[case] in_tmux: bool,
        #[case] initial_status: SessionStatus,
        #[case] expected_status: SessionStatus,
    ) {
        let LifecycleTestContext {
            temp_dir,
            mut sinks,
            session_end_cards,
        } = lifecycle_test_context;
        sinks.side_effects.pane_pid = Some(pane_pid);
        let mut existing = session(Engine::Claude, initial_status, false);
        existing.tmux_info = existing.tmux_info.filter(|_| in_tmux).map(|info| TmuxInfo {
            socket_path: Some("/tmp/recorded.sock".to_string()),
            ..info
        });
        store::save_session_to(temp_dir.path(), &existing).expect("save session");
        session_end_cards.add_to(temp_dir.path(), "thread-one");
        let input: HookInput = serde_json::from_value(serde_json::json!({
            "session_id": "thread-one",
            "cwd": "/tmp/test",
            "reason": reason,
        }))
        .expect("input should deserialize");

        super::super::process_hook_event_impl(
            HookEvent::SessionEnd,
            input,
            temp_dir.path(),
            &sinks.side_effects,
        )
        .expect("SessionEnd should succeed");

        let updated = store::load_session_from(temp_dir.path(), "thread-one")
            .expect("load session")
            .expect("session exists");
        let actual = (
            updated.status,
            sinks.removed.lock().expect("removed lock").clone(),
            sinks.archived.lock().expect("archive lock").clone(),
            sinks.synced.lock().expect("sync lock").clone(),
            crate::commands::agent::test_support::agent_card_state(temp_dir.path(), "thread-one")
                .expect("cards should load"),
        );
        let ended = expected_status == SessionStatus::Ended;
        let finalized_ids = if ended {
            vec!["thread-one".to_string()]
        } else {
            Vec::new()
        };
        assert_eq!(
            actual,
            (
                expected_status,
                finalized_ids.clone(),
                finalized_ids,
                vec![(
                    existing.tmux_info.map(|info| info.pane_id),
                    Some(expected_status),
                    Some("thread-one".to_string()),
                    temp_dir.path().to_path_buf(),
                )],
                expected_session_end_card_state(ended),
            ),
        );
    }

    #[rstest]
    fn process_exit_restores_archived_codex_session(lifecycle_test_context: LifecycleTestContext) {
        let LifecycleTestContext {
            temp_dir, sinks, ..
        } = lifecycle_test_context;
        let mut archived = session(Engine::Codex, SessionStatus::Stopped, false);
        archived.archived_at = Some(Utc::now());
        store::save_session_to(temp_dir.path(), &archived).expect("save session");

        codex_process_exited_in(
            "thread-one",
            ExitStatus::from_raw(0),
            temp_dir.path(),
            &sinks.side_effects,
        )
        .expect("process exit should be recorded");

        let updated = store::load_session_from(temp_dir.path(), "thread-one")
            .expect("load session")
            .expect("session exists");
        assert_eq!(
            (updated.status, updated.archived_at),
            (SessionStatus::Ended, None)
        );
    }

    #[rstest]
    fn explicit_close_ends_a_paused_codex_session(lifecycle_test_context: LifecycleTestContext) {
        let LifecycleTestContext {
            temp_dir, sinks, ..
        } = lifecycle_test_context;
        let mut closing_session = session(Engine::Codex, SessionStatus::Paused, false);
        closing_session.web_uis = vec![crate::commands::agent::types::WebUiRegistration {
            name: "Editor".to_owned(),
            url: "http://localhost:48761/design/sample/".to_owned(),
            exposed_url: Some("https://public.example.test/design/sample/".to_owned()),
        }];
        store::save_session_to(temp_dir.path(), &closing_session).expect("save session");

        end_codex_session_in("thread-one", temp_dir.path(), &sinks.side_effects)
            .expect("explicit close should confirm the session end");

        let updated = store::load_session_from(temp_dir.path(), "thread-one")
            .expect("load session")
            .expect("session exists");
        assert_eq!(
            (
                updated.status,
                sinks.removed.lock().expect("removed lock").clone(),
                sinks.archived.lock().expect("archive lock").clone(),
                updated.web_uis,
            ),
            (
                SessionStatus::Ended,
                vec!["thread-one".to_string()],
                vec!["thread-one".to_string()],
                closing_session.web_uis,
            ),
        );
    }

    #[rstest]
    #[case::claude_paused(Engine::Claude)]
    #[case::codex_paused(Engine::Codex)]
    fn explicit_close_ends_paused_sessions_without_archiving_them(
        lifecycle_test_context: LifecycleTestContext,
        #[case] engine: Engine,
    ) {
        let LifecycleTestContext {
            temp_dir, sinks, ..
        } = lifecycle_test_context;
        let mut paused = session(engine, SessionStatus::Paused, true);
        paused.ancestor_session_ids = vec!["fixture-parent-session".to_string()];
        store::save_session_to(temp_dir.path(), &paused).expect("save session");
        if engine == Engine::Claude {
            start_compaction(temp_dir.path(), &paused);
        }

        mark_session_ended_after_close_in("thread-one", temp_dir.path(), &sinks.side_effects)
            .expect("explicit close should end the session");

        let updated = store::load_session_from(temp_dir.path(), "thread-one")
            .expect("load session")
            .expect("session exists");
        let retained_sessions = store::list_all_sessions_from(temp_dir.path())
            .expect("list sessions")
            .into_iter()
            .map(|session| (session.session_id, session.ancestor_session_ids))
            .collect::<Vec<_>>();
        assert_eq!(
            (
                updated.status,
                updated.sweep_signaled,
                updated.archived_at,
                store::WatchWebReadStore::open(temp_dir.path())
                    .closed_session_ids()
                    .expect("load closed session ids"),
                compacting_state(temp_dir.path(), "thread-one"),
                retained_sessions,
                sinks.removed.lock().expect("removed lock").clone(),
                sinks.archived.lock().expect("archive lock").clone(),
                sinks.synced.lock().expect("sync lock").clone(),
            ),
            (
                SessionStatus::Ended,
                false,
                None,
                std::collections::HashSet::from(["thread-one".to_string()]),
                (engine == Engine::Claude).then_some((false, false)),
                vec![(
                    "thread-one".to_string(),
                    vec!["fixture-parent-session".to_string()],
                )],
                vec!["thread-one".to_string()],
                vec!["thread-one".to_string()],
                vec![(
                    Some("%42".to_string()),
                    Some(SessionStatus::Ended),
                    Some("thread-one".to_string()),
                    temp_dir.path().to_path_buf(),
                )],
            ),
        );
    }

    #[rstest]
    #[case::unchanged_snapshot(SessionStatus::Stopped, false, true)]
    #[case::newer_status(SessionStatus::Running, false, false)]
    #[case::newer_activity(SessionStatus::Stopped, true, false)]
    fn paneless_close_ends_only_the_snapshot_that_was_validated(
        lifecycle_test_context: LifecycleTestContext,
        #[case] current_status: SessionStatus,
        #[case] newer_activity: bool,
        #[case] expected_transition: bool,
    ) {
        let LifecycleTestContext {
            temp_dir, sinks, ..
        } = lifecycle_test_context;
        let expected_session = session(Engine::Claude, SessionStatus::Stopped, true);
        let mut current_session = expected_session.clone();
        current_session.status = current_status;
        if newer_activity {
            current_session.updated_at += chrono::TimeDelta::seconds(1);
        }
        store::save_session_to(temp_dir.path(), &current_session).expect("save session");

        let result = mark_session_ended_after_close_if_unchanged_in(
            &expected_session,
            temp_dir.path(),
            None,
            &sinks.side_effects,
        );
        let updated = store::load_session_from(temp_dir.path(), "thread-one")
            .expect("load session")
            .expect("session exists");
        let expected_status = if expected_transition {
            SessionStatus::Ended
        } else {
            current_status
        };
        let expected_sweep_signaled = !expected_transition;
        let expected_ids = if expected_transition {
            vec!["thread-one".to_string()]
        } else {
            vec![]
        };
        let expected_syncs = if expected_transition {
            vec![(
                Some("%42".to_string()),
                Some(SessionStatus::Ended),
                Some("thread-one".to_string()),
                temp_dir.path().to_path_buf(),
            )]
        } else {
            vec![]
        };

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                updated.status,
                updated.sweep_signaled,
                sinks.removed.lock().expect("removed lock").clone(),
                sinks.archived.lock().expect("archive lock").clone(),
                sinks.synced.lock().expect("sync lock").clone(),
            ),
            (
                Ok(expected_transition),
                expected_status,
                expected_sweep_signaled,
                expected_ids.clone(),
                expected_ids,
                expected_syncs,
            ),
        );
    }

    #[rstest]
    fn paneless_close_clears_wait_for_an_already_ended_session(
        lifecycle_test_context: LifecycleTestContext,
    ) {
        let LifecycleTestContext {
            temp_dir, sinks, ..
        } = lifecycle_test_context;
        let already_ended = session(Engine::Claude, SessionStatus::Ended, false);
        let targets = vec!["sample-target-reference".to_owned()];
        store::save_session_to(temp_dir.path(), &already_ended).expect("session should save");
        store::set_watch_web_later_after_until_done_in(
            temp_dir.path(),
            &already_ended.session_id,
            "sample-task-id",
            &targets,
            already_ended.updated_at,
            already_ended.updated_at,
        )
        .expect("until-done wait should save");
        store::set_watch_web_until_done_needs_action_from(
            temp_dir.path(),
            &already_ended.session_id,
            "sample-task-id",
            true,
        )
        .expect("needs-action state should save");

        let result = mark_session_ended_after_close_if_unchanged_in(
            &already_ended,
            temp_dir.path(),
            None,
            &sinks.side_effects,
        );

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                store::WatchWebReadStore::open(temp_dir.path())
                    .closed_session_ids()
                    .expect("closed sessions should load"),
                store::WatchWebReadStore::open(temp_dir.path())
                    .watch_web_until_done_waits()
                    .expect("until-done waits should load"),
                store::watch_web_until_done_needs_action_from(
                    temp_dir.path(),
                    std::slice::from_ref(&already_ended.session_id),
                )
                .expect("needs-action state should load"),
            ),
            (
                Ok(true),
                std::collections::HashSet::from([already_ended.session_id.clone()]),
                Vec::new(),
                Vec::new(),
            ),
        );
    }

    #[rstest]
    fn guarded_close_keeps_a_codex_session_with_a_registered_background_run(
        lifecycle_test_context: LifecycleTestContext,
    ) {
        let LifecycleTestContext {
            temp_dir, sinks, ..
        } = lifecycle_test_context;
        let mut expected_session = session(Engine::Codex, SessionStatus::Running, false);
        expected_session.tmux_info = None;
        store::save_session_to(temp_dir.path(), &expected_session).expect("save session");

        let tasks_root = temp_dir.path().join("agent-bg").join("tasks");
        let task_id = uuid::Uuid::new_v4().to_string();
        let task_directory = tasks_root.join(crate::shared::hex::encode(
            expected_session.session_id.as_bytes(),
        ));
        std::fs::create_dir_all(&task_directory).expect("task directory should be created");
        std::fs::write(
            task_directory.join(format!("{task_id}.pending")),
            serde_json::json!({
                "parent_pid": null,
                "worker_pid": null,
                "command_pid": null,
            })
            .to_string(),
        )
        .expect("pending task marker should be written");

        let result = mark_session_ended_after_close_if_unchanged_in(
            &expected_session,
            temp_dir.path(),
            Some(&tasks_root),
            &sinks.side_effects,
        );
        let updated = store::load_session_from(temp_dir.path(), &expected_session.session_id)
            .expect("load session")
            .expect("session exists");

        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                updated.status,
                sinks.removed.lock().expect("removed lock").clone(),
                sinks.archived.lock().expect("archive lock").clone(),
                sinks.synced.lock().expect("sync lock").clone(),
            ),
            (Ok(false), SessionStatus::Running, vec![], vec![], vec![]),
        );
    }

    #[rstest]
    #[case::no_pending_work(
        BTreeSet::new(),
        SessionStatus::Ended,
        true,
        vec!["thread-one".to_string()],
        vec!["thread-one".to_string()],
        Some(SessionStatus::Ended),
    )]
    #[case::permission_request_pending(
        BTreeSet::from(["fixture-agent".to_string()]),
        SessionStatus::Running,
        false,
        Vec::<String>::new(),
        Vec::<String>::new(),
        None,
    )]
    fn orphan_close_rechecks_pending_permission_requests(
        lifecycle_test_context: LifecycleTestContext,
        #[case] pending_permission_agent_ids: BTreeSet<String>,
        #[case] expected_status: SessionStatus,
        #[case] expected_ended: bool,
        #[case] expected_removed: Vec<String>,
        #[case] expected_archived: Vec<String>,
        #[case] expected_sync_status: Option<SessionStatus>,
    ) {
        let LifecycleTestContext {
            temp_dir, sinks, ..
        } = lifecycle_test_context;
        let mut expected_session = session(Engine::Codex, SessionStatus::Running, false);
        expected_session.tmux_info = None;
        expected_session.pending_permission_agent_ids = pending_permission_agent_ids;
        store::save_session_to(temp_dir.path(), &expected_session).expect("save session");

        let tasks_root = temp_dir.path().join("agent-bg").join("tasks");
        let result = mark_session_ended_after_close_if_unchanged_in(
            &expected_session,
            temp_dir.path(),
            Some(&tasks_root),
            &sinks.side_effects,
        );
        let updated = store::load_session_from(temp_dir.path(), &expected_session.session_id)
            .expect("load session")
            .expect("session exists");
        let expected_synced = expected_sync_status
            .map(|status| {
                vec![(
                    None,
                    Some(status),
                    Some(expected_session.session_id.clone()),
                    temp_dir.path().to_path_buf(),
                )]
            })
            .unwrap_or_default();
        assert_eq!(
            (
                result.map_err(|error| error.to_string()),
                updated.status,
                sinks.removed.lock().expect("removed lock").clone(),
                sinks.archived.lock().expect("archive lock").clone(),
                sinks.synced.lock().expect("sync lock").clone(),
            ),
            (
                Ok(expected_ended),
                expected_status,
                expected_removed,
                expected_archived,
                expected_synced,
            ),
        );
    }

    #[rstest]
    fn explicit_close_retries_when_compacting_state_cannot_be_cleared(
        lifecycle_test_context: LifecycleTestContext,
    ) {
        let LifecycleTestContext {
            temp_dir, sinks, ..
        } = lifecycle_test_context;
        let paused = session(Engine::Claude, SessionStatus::Paused, false);
        store::save_session_to(temp_dir.path(), &paused).expect("save paused session");
        start_compaction(temp_dir.path(), &paused);
        let connection = fail_compacting_reset(temp_dir.path());

        let failed_close =
            mark_session_ended_after_close_in("thread-one", temp_dir.path(), &sinks.side_effects);
        let after_failure = store::load_session_from(temp_dir.path(), "thread-one")
            .expect("load session after failure")
            .expect("session exists after failure");
        let compacting_after_failure = compacting_state(temp_dir.path(), "thread-one");

        connection
            .execute_batch("DROP TRIGGER fail_compacting_reset;")
            .expect("remove compacting reset failure");
        mark_session_ended_after_close_in("thread-one", temp_dir.path(), &sinks.side_effects)
            .expect("close should succeed after storage recovers");

        let after_retry = store::load_session_from(temp_dir.path(), "thread-one")
            .expect("load session")
            .expect("session exists");
        assert_eq!(
            (
                failed_close.is_err(),
                after_failure.status,
                compacting_after_failure,
                after_retry.status,
                compacting_state(temp_dir.path(), "thread-one"),
                sinks.removed.lock().expect("removed lock").clone(),
                sinks.archived.lock().expect("archive lock").clone(),
                sinks.synced.lock().expect("sync lock").clone(),
            ),
            (
                true,
                SessionStatus::Paused,
                Some((true, true)),
                SessionStatus::Ended,
                Some((false, false)),
                vec!["thread-one".to_string()],
                vec!["thread-one".to_string()],
                vec![(
                    Some("%42".to_string()),
                    Some(SessionStatus::Ended),
                    Some("thread-one".to_string()),
                    temp_dir.path().to_path_buf(),
                )],
            ),
        );
    }
}
