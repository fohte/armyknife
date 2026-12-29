//! Records sessions whose process is gone as `Paused`, so that
//! `a agent peer notify` resumes them. A process killed with `SIGKILL` runs no
//! hook and leaves its record as it was.

use std::path::Path;

use anyhow::Result;
use chrono::{DateTime, TimeDelta, Utc};

use super::super::claude_registry;
use super::super::store;
use super::super::tmux_sync::{LiveTmuxStatusSyncer, TmuxStatusSyncer};
use super::super::types::{Engine, Session, SessionStatus, resolve_session_option};
use super::{SessionProbe, with_live_probe};
use crate::infra::tmux;

/// `a agent new` can record a session as `Running` before its process starts.
const STARTUP_GRACE: TimeDelta = TimeDelta::seconds(60);

/// What a look at one session found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Liveness {
    Running(u32),
    /// Too young to be judged until this time.
    Starting(DateTime<Utc>),
    /// Paused, or would be in a dry run.
    Paused,
    /// Its record claims no process.
    Unclaimed,
}

/// Returns how many sessions were paused, or would be in a dry run.
pub(super) fn pause_dead_sessions(sessions_dir: &Path, dry_run: bool) -> Result<usize> {
    // Read before the processes are listed, so that a session started during
    // the listing is still within its startup grace.
    let listed_at = Utc::now();
    with_live_probe(dry_run, |probe| {
        pause_dead_sessions_with(
            sessions_dir,
            listed_at,
            probe,
            claude_registry::running_pid,
            live_pane_owner,
            &LiveTmuxStatusSyncer,
            dry_run,
        )
    })
}

/// `pause_dead_sessions` for one session, also telling what to wait for.
pub(super) fn check_session<P: SessionProbe>(
    sessions_dir: &Path,
    session_id: &str,
    listed_at: DateTime<Utc>,
    probe: &P,
    dry_run: bool,
) -> Result<Liveness> {
    match store::load_session_from(sessions_dir, session_id)? {
        Some(session) if session.archived_at.is_none() => check(
            sessions_dir,
            &session,
            listed_at,
            probe,
            claude_registry::running_pid,
            live_pane_owner,
            &LiveTmuxStatusSyncer,
            dry_run,
        ),
        _ => Ok(Liveness::Unclaimed),
    }
}

/// Reads the server `LiveTmuxStatusSyncer` writes to, which is not necessarily
/// the one the session recorded.
fn live_pane_owner(pane_id: &str) -> Option<String> {
    resolve_session_option(|option| tmux::get_pane_option(pane_id, option))
}

fn pause_dead_sessions_with<P: SessionProbe, T: TmuxStatusSyncer>(
    sessions_dir: &Path,
    listed_at: DateTime<Utc>,
    probe: &P,
    registered_pid: impl Fn(&str) -> Result<Option<u32>>,
    pane_owner: impl Fn(&str) -> Option<String>,
    syncer: &T,
    dry_run: bool,
) -> Result<usize> {
    let mut paused = 0;
    for session in store::list_all_sessions_from(sessions_dir)? {
        match check(
            sessions_dir,
            &session,
            listed_at,
            probe,
            &registered_pid,
            &pane_owner,
            syncer,
            dry_run,
        ) {
            Ok(Liveness::Paused) => paused += 1,
            Ok(_) => {}
            // One session's failure must not keep the others from resuming.
            Err(error) => tracing::warn!(
                event = "agent.sweep.dead_session_check_failed",
                session = %session.session_id,
                error = %format!("{error:#}"),
            ),
        }
    }
    Ok(paused)
}

/// Whether the record says a process runs the session.
pub(super) fn claims_process(session: &Session) -> bool {
    matches!(
        session.status,
        SessionStatus::Running
            | SessionStatus::WaitingInput
            | SessionStatus::Stopped
            | SessionStatus::Failed
    ) && session.tmux_info.is_some()
}

/// Records `session` as `Paused` if the process it claims does not exist. Fails
/// when that cannot be told.
#[expect(
    clippy::too_many_arguments,
    reason = "the process, pane and tmux lookups are passed in"
)]
fn check<P: SessionProbe, T: TmuxStatusSyncer>(
    sessions_dir: &Path,
    session: &Session,
    listed_at: DateTime<Utc>,
    probe: &P,
    registered_pid: impl Fn(&str) -> Result<Option<u32>>,
    pane_owner: impl Fn(&str) -> Option<String>,
    syncer: &T,
    dry_run: bool,
) -> Result<Liveness> {
    if !claims_process(session) {
        return Ok(Liveness::Unclaimed);
    }
    if let Some(pid) = probe.resolve_pid(session)? {
        return Ok(Liveness::Running(pid));
    }
    // A Claude process outside the recorded pane may be known only to the registry.
    if session.engine == Engine::Claude
        && let Some(pid) = registered_pid(&session.session_id)?
    {
        return Ok(Liveness::Running(pid));
    }
    if listed_at.signed_duration_since(session.updated_at) < STARTUP_GRACE {
        return Ok(Liveness::Starting(session.updated_at + STARTUP_GRACE));
    }
    if dry_run {
        tracing::info!(
            event = "agent.sweep.dry_run_pause_dead_session",
            session = %session.session_id,
        );
        eprintln!(
            "[armyknife] agent sweep (dry-run): would pause {} (process is gone)",
            session.session_id,
        );
        return Ok(Liveness::Paused);
    }
    Ok(if pause(sessions_dir, session, pane_owner, syncer)? {
        Liveness::Paused
    } else {
        Liveness::Unclaimed
    })
}

/// Records `session` as `Paused` unless it changed since it was judged dead.
fn pause<T: TmuxStatusSyncer>(
    sessions_dir: &Path,
    session: &Session,
    pane_owner: impl Fn(&str) -> Option<String>,
    syncer: &T,
) -> Result<bool> {
    let mut paused = None;
    store::update_session_in(sessions_dir, &session.session_id, |current| {
        if current.status != session.status || current.updated_at != session.updated_at {
            return false;
        }
        current.status = SessionStatus::Paused;
        // Nothing but the dead process could have resolved these.
        current.pending_bg_task_ids.clear();
        current.pending_agent_task_ids.clear();
        current.drop_dead_permission_requests();
        current.sweep_signaled = false;
        current.updated_at = Utc::now();
        paused = Some(current.clone());
        true
    })?;
    let Some(paused) = paused else {
        return Ok(false);
    };
    tracing::info!(
        event = "agent.sweep.dead_session_paused",
        session = %paused.session_id,
        previous_status = ?session.status,
    );

    // Another session may run in a pane that reuses the recorded ID.
    if let Some(tmux_info) = &paused.tmux_info
        && pane_owner(&tmux_info.pane_id).as_deref() == Some(paused.session_id.as_str())
    {
        syncer.sync(
            Some(&tmux_info.pane_id),
            Some(paused.status),
            Some(&paused),
            None,
            sessions_dir,
        );
    }
    if paused.engine == Engine::Claude
        && let Err(error) = store::clear_watch_web_compaction(sessions_dir, &paused.session_id)
    {
        tracing::warn!(
            event = "agent.sweep.compacting_clear_failed",
            session = %paused.session_id,
            error = %format!("{error:#}"),
        );
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use chrono::{DateTime, Utc};
    use rstest::rstest;
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::super::super::tmux_sync::test_support::{RecordingTmuxStatusSyncer, SyncCall};
    use super::*;
    use crate::shared::active_session::DraftProbe;

    const RECORDED_AT: &str = "2026-01-01T00:00:00Z";
    const LISTED_AT: &str = "2026-01-01T01:00:00Z";
    const PANE_ID: &str = "%7";
    const SESSION_ID: &str = "session-a";

    struct FakeProbe<F: Fn(&Session) -> Result<Option<u32>>>(F);

    impl<F: Fn(&Session) -> Result<Option<u32>>> DraftProbe for FakeProbe<F> {
        fn draft_observed_at(&self, _: &Session, _: DateTime<Utc>) -> Option<DateTime<Utc>> {
            None
        }
    }

    impl<F: Fn(&Session) -> Result<Option<u32>>> SessionProbe for FakeProbe<F> {
        fn resolve_pid(&self, session: &Session) -> Result<Option<u32>> {
            (self.0)(session)
        }
    }

    fn at(timestamp: &str) -> DateTime<Utc> {
        timestamp.parse().expect("fixture timestamp")
    }

    fn session(session_id: &str, engine: Engine, status: SessionStatus) -> Session {
        serde_json::from_value(json!({
            "session_id": session_id,
            "engine": engine,
            "status": status,
            "cwd": "/tmp/fixture-worktree",
            "tmux_info": {
                "session_name": "example",
                "window_name": "editor",
                "window_index": 0,
                "pane_id": PANE_ID,
            },
            "created_at": RECORDED_AT,
            "updated_at": RECORDED_AT,
            "pending_bg_task_ids": ["bg-task"],
            "pending_agent_task_ids": ["agent-task"],
            "pending_permission_agent_ids": ["main"],
            "pending_permission_request_ids": {"main": "request"},
            "sweep_signaled": true,
        }))
        .expect("fixture session should deserialize")
    }

    fn save(sessions_dir: &Path, session: &Session) {
        store::save_session_to(sessions_dir, session).expect("save session");
    }

    fn start_compaction(sessions_dir: &Path, session: &Session) {
        let lock = store::lock_session_for_update(sessions_dir, &session.session_id)
            .expect("session lock should open");
        lock.queue_watch_web_compaction_started(chrono::Utc::now());
        lock.save(session).expect("compaction should start");
    }

    fn stored(sessions_dir: &Path, session_id: &str) -> Value {
        let session = store::load_session_from(sessions_dir, session_id)
            .expect("load session")
            .expect("session should exist");
        serde_json::to_value(session).expect("serialize session")
    }

    /// `stored`, with an `updated_at` that differs from `before` replaced.
    fn stored_after(sessions_dir: &Path, session_id: &str, before: &Value) -> Value {
        let mut after = stored(sessions_dir, session_id);
        if after["updated_at"] != before["updated_at"] {
            after["updated_at"] = json!("rewritten");
        }
        after
    }

    /// What `stored_after` returns for `before` once it is paused.
    fn paused_from(before: &Value) -> Value {
        let mut expected = before.clone();
        expected["status"] = json!("paused");
        expected["updated_at"] = json!("rewritten");
        expected["pending_bg_task_ids"] = json!([]);
        expected["pending_agent_task_ids"] = json!([]);
        expected["pending_permission_agent_ids"] = json!([]);
        expected["sweep_signaled"] = json!(false);
        expected
            .as_object_mut()
            .expect("session object")
            .remove("pending_permission_request_ids");
        expected
    }

    #[rstest]
    fn dead_session_is_paused(
        #[values(
            SessionStatus::Running,
            SessionStatus::WaitingInput,
            SessionStatus::Stopped,
            SessionStatus::Failed
        )]
        status: SessionStatus,
        #[values(Engine::Claude, Engine::Codex)] engine: Engine,
    ) {
        let dir = TempDir::new().expect("temp dir");
        let session = session(SESSION_ID, engine, status);
        save(dir.path(), &session);
        start_compaction(dir.path(), &session);
        let before = stored(dir.path(), SESSION_ID);
        let syncer = RecordingTmuxStatusSyncer::default();

        let count = pause_dead_sessions_with(
            dir.path(),
            at(LISTED_AT),
            &FakeProbe(|_: &Session| Ok(None)),
            // The Claude registry has no say over a Codex session.
            |_| Ok((engine == Engine::Codex).then_some(42)),
            |_| Some(SESSION_ID.to_string()),
            &syncer,
            false,
        )
        .expect("pause dead sessions");

        let expected_sync: SyncCall = (
            Some(PANE_ID.to_string()),
            Some(SessionStatus::Paused),
            Some(SESSION_ID.to_string()),
            dir.path().to_path_buf(),
        );
        assert_eq!(
            (
                count,
                stored_after(dir.path(), SESSION_ID, &before),
                // `true` when the marker was still set.
                store::clear_watch_web_compaction(dir.path(), SESSION_ID)
                    .expect("clear compacting"),
                syncer.calls.into_inner(),
            ),
            (
                1,
                paused_from(&before),
                engine == Engine::Codex,
                vec![expected_sync],
            ),
        );
    }

    #[rstest]
    #[case::reused_by_another_session(Some("session-b"))]
    #[case::closed_or_unbound(None)]
    fn pane_the_session_no_longer_owns_is_not_written_to(#[case] owner: Option<&str>) {
        let dir = TempDir::new().expect("temp dir");
        save(
            dir.path(),
            &session(SESSION_ID, Engine::Claude, SessionStatus::Running),
        );
        let before = stored(dir.path(), SESSION_ID);
        let syncer = RecordingTmuxStatusSyncer::default();

        let count = pause_dead_sessions_with(
            dir.path(),
            at(LISTED_AT),
            &FakeProbe(|_: &Session| Ok(None)),
            |_| Ok(None),
            |_| owner.map(str::to_string),
            &syncer,
            false,
        )
        .expect("pause dead sessions");

        assert_eq!(
            (
                count,
                stored_after(dir.path(), SESSION_ID, &before),
                syncer.calls.into_inner(),
            ),
            (1, paused_from(&before), vec![]),
        );
    }

    #[rstest]
    #[case::process_is_running(|_: &mut Session| {}, Ok(Some(42)), Ok(None))]
    #[case::process_lookup_failed(|_: &mut Session| {}, Err("tmux query failed"), Ok(None))]
    #[case::registered_by_a_running_process(|_: &mut Session| {}, Ok(None), Ok(Some(42)))]
    #[case::registry_unreadable(|_: &mut Session| {}, Ok(None), Err("permission denied"))]
    #[case::updated_less_than_a_minute_before_the_listing(
        |session: &mut Session| session.updated_at = at("2026-01-01T00:59:01Z"),
        Ok(None),
        Ok(None)
    )]
    #[case::paused(
        |session: &mut Session| session.status = SessionStatus::Paused,
        Ok(None),
        Ok(None)
    )]
    #[case::ended(
        |session: &mut Session| session.status = SessionStatus::Ended,
        Ok(None),
        Ok(None)
    )]
    #[case::no_tmux_pane(|session: &mut Session| session.tmux_info = None, Ok(None), Ok(None))]
    fn session_not_confirmed_dead_is_left_alone(
        #[case] prepare: fn(&mut Session),
        #[case] pid: std::result::Result<Option<u32>, &'static str>,
        #[case] registered: std::result::Result<Option<u32>, &'static str>,
    ) {
        let dir = TempDir::new().expect("temp dir");
        let mut recorded = session(SESSION_ID, Engine::Claude, SessionStatus::Running);
        prepare(&mut recorded);
        save(dir.path(), &recorded);
        let before = stored(dir.path(), SESSION_ID);
        let syncer = RecordingTmuxStatusSyncer::default();

        let count = pause_dead_sessions_with(
            dir.path(),
            at(LISTED_AT),
            &FakeProbe(|_: &Session| pid.map_err(anyhow::Error::msg)),
            |_| registered.map_err(anyhow::Error::msg),
            |_| Some(SESSION_ID.to_string()),
            &syncer,
            false,
        )
        .expect("pause dead sessions");

        assert_eq!(
            (
                count,
                stored(dir.path(), SESSION_ID),
                syncer.calls.into_inner(),
            ),
            (0, before, vec![]),
        );
    }

    #[rstest]
    #[case::process_found(Some(42), RECORDED_AT, Liveness::Running(42))]
    #[case::too_young_to_judge(
        None,
        "2026-01-01T00:59:30Z",
        Liveness::Starting(at("2026-01-01T01:00:30Z"))
    )]
    #[case::process_gone(None, RECORDED_AT, Liveness::Paused)]
    fn check_tells_what_to_wait_for(
        #[case] pid: Option<u32>,
        #[case] updated_at: &str,
        #[case] expected: Liveness,
    ) {
        let dir = TempDir::new().expect("temp dir");
        let mut recorded = session(SESSION_ID, Engine::Codex, SessionStatus::Running);
        recorded.updated_at = at(updated_at);
        save(dir.path(), &recorded);

        let found = check(
            dir.path(),
            &recorded,
            at(LISTED_AT),
            &FakeProbe(|_: &Session| Ok(pid)),
            |_| Ok(None),
            |_| None,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("check session");

        assert_eq!(found, expected);
    }

    #[rstest]
    #[case::updated(|session: &mut Session| session.updated_at = at("2026-01-01T00:30:00Z"))]
    #[case::status_changed(|session: &mut Session| session.status = SessionStatus::Stopped)]
    fn record_changed_since_it_was_judged_is_left_alone(#[case] change: fn(&mut Session)) {
        let dir = TempDir::new().expect("temp dir");
        save(
            dir.path(),
            &session(SESSION_ID, Engine::Claude, SessionStatus::Running),
        );
        let syncer = RecordingTmuxStatusSyncer::default();
        let changed = RefCell::new(Value::Null);

        let count = pause_dead_sessions_with(
            dir.path(),
            at(LISTED_AT),
            &FakeProbe(|session: &Session| {
                store::update_session_in(dir.path(), &session.session_id, |current| {
                    change(current);
                    true
                })?;
                *changed.borrow_mut() = stored(dir.path(), &session.session_id);
                Ok(None)
            }),
            |_| Ok(None),
            |_| Some(SESSION_ID.to_string()),
            &syncer,
            false,
        )
        .expect("pause dead sessions");

        assert_eq!(
            (
                count,
                stored(dir.path(), SESSION_ID),
                syncer.calls.into_inner(),
            ),
            (0, changed.into_inner(), vec![]),
        );
    }

    #[test]
    fn dry_run_counts_without_writing() {
        let dir = TempDir::new().expect("temp dir");
        save(
            dir.path(),
            &session(SESSION_ID, Engine::Claude, SessionStatus::Running),
        );
        let before = stored(dir.path(), SESSION_ID);
        let syncer = RecordingTmuxStatusSyncer::default();

        let count = pause_dead_sessions_with(
            dir.path(),
            at(LISTED_AT),
            &FakeProbe(|_: &Session| Ok(None)),
            |_| Ok(None),
            |_| Some(SESSION_ID.to_string()),
            &syncer,
            true,
        )
        .expect("pause dead sessions");

        assert_eq!(
            (
                count,
                stored(dir.path(), SESSION_ID),
                syncer.calls.into_inner(),
            ),
            (1, before, vec![]),
        );
    }

    #[test]
    fn failure_on_one_session_does_not_stop_the_others() {
        let dir = TempDir::new().expect("temp dir");
        for session_id in ["session-a", "session-b"] {
            save(
                dir.path(),
                &session(session_id, Engine::Claude, SessionStatus::Running),
            );
        }
        let failing = stored(dir.path(), "session-a");
        let dead = stored(dir.path(), "session-b");

        let count = pause_dead_sessions_with(
            dir.path(),
            at(LISTED_AT),
            &FakeProbe(|session: &Session| {
                if session.session_id == "session-a" {
                    anyhow::bail!("tmux query failed");
                }
                Ok(None)
            }),
            |_| Ok(None),
            |_| None,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("pause dead sessions");

        assert_eq!(
            (
                count,
                stored(dir.path(), "session-a"),
                stored_after(dir.path(), "session-b", &dead),
            ),
            (1, failing, paused_from(&dead)),
        );
    }
}
