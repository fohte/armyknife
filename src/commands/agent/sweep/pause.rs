//! Evaluates idle sessions, auto-pausing `Stopped` records and reaping live
//! processes whose records are already `Paused`.

use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use chrono::Utc;

use super::super::graceful_quit::GracefulQuitRequester;
use super::super::signal::SignalSender;
use super::super::store;
use super::super::tmux_sync::TmuxStatusSyncer;
use super::super::types::{Engine, Session, SessionStatus};
use super::SessionProbe;

mod evaluation;

pub(super) use evaluation::{Evaluation, PauseContext, RETRY_AFTER, Wait, after, evaluate};

/// Result of the pause pass. Exposed for tests and for the CLI summary.
///
/// These counters explain why each non-ended session was or was not paused.
/// Ended sessions are not counted, matching `a agent list`'s view of the
/// store. Codex failure detections are counted separately.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SweepReport {
    /// Number of non-ended session records scanned.
    pub scanned: usize,
    /// Sessions confirmed as `Paused` (or that would have been, in
    /// --dry-run) this run. This means a prior sweep's SIGTERM (or the
    /// process exiting on its own) has actually taken effect, including a
    /// Codex process that exits within this run's graceful shutdown window.
    pub paused: usize,
    /// Sessions that received a shutdown request this run but still have a
    /// live agent pid. This includes sessions already recorded as `Paused`.
    pub signaled: usize,
    /// Stopped sessions whose timeout has not yet elapsed.
    pub waiting: usize,
    /// Sessions left running because they are active or cleanup is blocked by
    /// pending work, an unresolved process identity, a draft, Remote Control, or
    /// a server in use.
    pub active: usize,
}

#[derive(Debug, PartialEq, Eq)]
enum ShutdownOutcome {
    Exited,
    StillRunning,
    SessionChanged,
}

/// Testable core of `run`. Reads sessions under `sessions_dir`, reaps live
/// `Paused` processes, and auto-pauses `Stopped` sessions whose timeout elapsed.
pub(crate) fn sweep_impl<S, P, T>(
    sessions_dir: &Path,
    stopped_timeout: impl Into<Option<Duration>>,
    sender: &S,
    probe: &P,
    syncer: &T,
    dry_run: bool,
) -> Result<SweepReport>
where
    S: SignalSender + GracefulQuitRequester,
    P: SessionProbe,
    T: TmuxStatusSyncer,
{
    let ctx = PauseContext {
        sessions_dir,
        stopped_timeout: stopped_timeout.into(),
        sender,
        probe,
        syncer,
        dry_run,
    };
    let mut report = SweepReport::default();

    let now = Utc::now();

    for listed_session in store::list_all_sessions_from(sessions_dir)? {
        evaluate(&ctx, &listed_session.session_id, now, &mut report)?;
    }

    Ok(report)
}

/// Requests shutdown without changing the session status. Stopped sessions
/// are marked `sweep_signaled`; Paused sessions keep their existing flag.
/// A request is not proof the process has exited (see the `sweep` module
/// docs), so a Stopped session stays that way until a later sweep observes no
/// live pid.
///
/// Codex first receives Ctrl+D through tmux when its pid is still a descendant
/// of the recorded pane, so its normal exit path restores terminal modes. If it
/// remains alive after a short grace period, or the pid belongs elsewhere,
/// SIGTERM guarantees the pause can still make progress.
/// Claude Code continues to receive SIGTERM immediately.
///
/// `sweep_signaled` lets the `SessionEnd` hook (in `hook.rs`) recognize a
/// process that exits in response to this request instead of misreading the
/// still-`Stopped` status as the user manually ending the session.
fn signal_session<S: SignalSender + GracefulQuitRequester, P: SessionProbe>(
    sessions_dir: &Path,
    session: &mut Session,
    pid: u32,
    probe: &P,
    sender: &S,
) -> Result<ShutdownOutcome> {
    let first_request = !session.sweep_signaled;
    let expected_status = session.status;
    let expected_updated_at = session.updated_at;
    let expected_sweep_signaled = session.sweep_signaled;
    let mut signaled_session = None;
    store::update_session_in(sessions_dir, &session.session_id, |current| {
        if current.status != expected_status
            || current.updated_at != expected_updated_at
            || current.sweep_signaled != expected_sweep_signaled
        {
            return false;
        }
        // Writing an unchanged record would wake the daemon, which would then
        // wait for the same process again and signal it again.
        let marks = current.status == SessionStatus::Stopped && !current.sweep_signaled;
        current.sweep_signaled |= marks;
        signaled_session = Some(current.clone());
        marks
    })?;
    let Some(signaled_session) = signaled_session else {
        return Ok(ShutdownOutcome::SessionChanged);
    };
    *session = signaled_session;

    if session.engine == Engine::Codex
        && first_request
        && probe.pid_is_in_session_pane(session, pid)
        && let Some(tmux_info) = session.tmux_info.as_ref()
    {
        let pane_id = &tmux_info.pane_id;
        match sender.request_and_wait(tmux_info.socket_path.as_deref(), pane_id, pid) {
            Ok(true) => return Ok(ShutdownOutcome::Exited),
            Ok(false) => {
                tracing::info!(
                    event = "agent.sweep.ctrl_d_timeout",
                    session = %session.session_id,
                    pane_id,
                    pid,
                );
            }
            Err(e) => {
                tracing::warn!(
                    event = "agent.sweep.ctrl_d_failed",
                    session = %session.session_id,
                    pane_id,
                    error = %e,
                );
            }
        }
    }

    // Best-effort SIGTERM. ESRCH (process already gone) is not fatal --
    // resolve_pid raced with the process exiting; the next sweep will find
    // no resolvable pid and confirm the pause then.
    if let Err(e) = sender.send(pid, libc::SIGTERM)
        && e.raw_os_error() != Some(libc::ESRCH)
    {
        tracing::warn!(
            event = "agent.sweep.sigterm_failed",
            session = %session.session_id,
            pid = pid,
            error = %e,
        );
    }

    Ok(ShutdownOutcome::StillRunning)
}

/// Flips the session status to Paused now that sweep can no longer resolve a
/// live `claude` process for it.
///
/// Also pushes the new status into the pane / window tmux options because the
/// (presumably already SIGTERM'd) Claude Code will not fire a follow-up hook
/// to do it.
fn confirm_paused<T: TmuxStatusSyncer>(
    sessions_dir: &Path,
    session: &mut Session,
    syncer: &T,
) -> Result<bool> {
    let expected_updated_at = session.updated_at;
    let mut paused_session = None;
    store::update_session_in(sessions_dir, &session.session_id, |current| {
        if current.status != SessionStatus::Stopped || current.updated_at != expected_updated_at {
            return false;
        }
        current.status = SessionStatus::Paused;
        current.sweep_signaled = false;
        current.updated_at = Utc::now();
        paused_session = Some(current.clone());
        true
    })?;
    let Some(paused_session) = paused_session else {
        return Ok(false);
    };
    *session = paused_session;

    syncer.sync(
        session.tmux_info.as_ref().map(|info| info.pane_id.as_str()),
        Some(session.status),
        Some(&*session),
        None,
        sessions_dir,
    );

    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};

    use chrono::{DateTime, TimeDelta, Utc};
    use rstest::{fixture, rstest};
    use tempfile::TempDir;

    use crate::commands::agent::signal::test_support::RecordingSender;
    use crate::commands::agent::store::save_session_to;
    use crate::commands::agent::tmux_sync::test_support::RecordingTmuxStatusSyncer;
    use crate::commands::agent::types::{Session, SessionStatus, TmuxInfo};
    use crate::infra::process::ProcessStartInfo;
    use crate::shared::active_session::{DraftObservation, DraftProbe};

    use super::*;

    struct TestDir {
        #[expect(dead_code, reason = "kept alive until test ends")]
        temp: TempDir,
        path: PathBuf,
    }

    #[fixture]
    fn test_dir() -> TestDir {
        let temp = TempDir::new().expect("temp dir");
        let path = temp.path().to_path_buf();
        TestDir { temp, path }
    }

    fn make_paused_reap_grace_ready(sessions_dir: &Path, session_id: &str) {
        let session = store::load_session_from(sessions_dir, session_id)
            .expect("load paused session")
            .expect("session exists");
        super::super::paused_reap_grace::clear(sessions_dir, session_id)
            .expect("clear prior reap grace");
        let now = Utc::now() - TimeDelta::seconds(RETRY_AFTER.as_secs() as i64 + 10);
        assert_eq!(
            super::super::paused_reap_grace::prepare(sessions_dir, &session, now, &[])
                .expect("arm elapsed grace"),
            super::super::paused_reap_grace::Grace::Armed,
        );
    }

    /// Test double: maps session IDs to pids and draft presence without
    /// spawning processes or touching tmux.
    #[derive(Default)]
    struct FakeProbe {
        pids: RefCell<HashMap<String, Vec<u32>>>,
        process_start_times: HashMap<u32, DateTime<Utc>>,
        drafts: RefCell<HashSet<String>>,
        codex_process_states: RefCell<HashMap<String, bool>>,
        failed_queries: RefCell<HashSet<String>>,
        failed_notification_queries: HashSet<String>,
        recent_notification_sessions: HashSet<String>,
        remote_control_pids: HashSet<u32>,
        outside_pane_pids: HashSet<u32>,
        process_start_token_mismatches: HashSet<u32>,
        /// What checking for a used server finds; `None` is a failed check.
        used_server: HashMap<String, Option<bool>>,
    }

    struct ResumingProbe {
        sessions_dir: PathBuf,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum PendingTaskProcessState {
        Missing,
        StartedBeforeRecord,
        StartedWithinGrace,
        StartedAfterRecord,
        StartTimeUnavailable,
    }

    impl FakeProbe {
        fn with_pids(pairs: &[(&str, u32)]) -> Self {
            let r = Self::default();
            for (id, pid) in pairs {
                r.pids.borrow_mut().insert((*id).to_string(), vec![*pid]);
            }
            r
        }

        fn with_multiple_pids(session_id: &str, pids: &[u32]) -> Self {
            let r = Self::default();
            r.pids
                .borrow_mut()
                .insert(session_id.to_string(), pids.to_vec());
            r
        }

        fn with_process_start_times(mut self, pairs: &[(u32, DateTime<Utc>)]) -> Self {
            self.process_start_times.extend(
                pairs
                    .iter()
                    .map(|(pid, started_at)| (*pid, started_at.to_owned())),
            );
            self
        }

        fn with_drafts(mut self, session_ids: &[&str]) -> Self {
            for session_id in session_ids {
                self.drafts.get_mut().insert((*session_id).to_string());
            }
            self
        }

        fn with_codex_process_states(mut self, states: &[(&str, bool)]) -> Self {
            for (session_id, is_running) in states {
                self.codex_process_states
                    .get_mut()
                    .insert((*session_id).to_string(), *is_running);
            }
            self
        }

        fn with_failed_queries(mut self, session_ids: &[&str]) -> Self {
            for session_id in session_ids {
                self.failed_queries
                    .get_mut()
                    .insert((*session_id).to_string());
            }
            self
        }

        fn with_remote_control(mut self, pids: &[u32]) -> Self {
            self.remote_control_pids.extend(pids);
            self
        }

        fn with_used_server(mut self, session_id: &str, found: Option<bool>) -> Self {
            self.used_server.insert(session_id.to_string(), found);
            self
        }

        fn with_recent_notifications(mut self, session_ids: &[&str]) -> Self {
            self.recent_notification_sessions.extend(
                session_ids
                    .iter()
                    .map(|session_id| (*session_id).to_string()),
            );
            self
        }

        fn with_failed_notification_queries(mut self, session_ids: &[&str]) -> Self {
            self.failed_notification_queries.extend(
                session_ids
                    .iter()
                    .map(|session_id| (*session_id).to_string()),
            );
            self
        }

        fn with_pids_outside_session_pane(mut self, pids: &[u32]) -> Self {
            self.outside_pane_pids.extend(pids);
            self
        }

        fn with_process_start_token_mismatches(mut self, pids: &[u32]) -> Self {
            self.process_start_token_mismatches.extend(pids);
            self
        }
    }

    impl DraftProbe for FakeProbe {
        fn draft_observed_at(
            &self,
            session: &Session,
            now: DateTime<Utc>,
        ) -> Option<DateTime<Utc>> {
            self.drafts
                .borrow()
                .contains(&session.session_id)
                .then_some(now)
        }

        fn observe_draft(&self, session: &Session, now: DateTime<Utc>) -> DraftObservation {
            let codex_process_running = self
                .codex_process_states
                .borrow()
                .get(&session.session_id)
                .copied();
            DraftObservation {
                observed_at: if codex_process_running == Some(false) {
                    None
                } else {
                    self.draft_observed_at(session, now)
                },
                codex_process_running,
            }
        }
    }

    impl SessionProbe for FakeProbe {
        fn has_recent_undelivered_notification(&self, session: &Session) -> Result<bool> {
            if self
                .failed_notification_queries
                .contains(&session.session_id)
            {
                return Err(anyhow::anyhow!("fixture notification query failure"));
            }
            Ok(self
                .recent_notification_sessions
                .contains(&session.session_id))
        }

        fn resolve_pid(&self, session: &Session) -> Result<Option<u32>> {
            if self.failed_queries.borrow().contains(&session.session_id) {
                return Err(anyhow::anyhow!("fixture tmux query failure"));
            }
            Ok(self
                .pids
                .borrow()
                .get(&session.session_id)
                .and_then(|pids| pids.first().copied()))
        }

        fn resolve_pids_for_paused(&self, session: &Session) -> Result<Option<Vec<u32>>> {
            if self.failed_queries.borrow().contains(&session.session_id) {
                return Err(anyhow::anyhow!("fixture process query failure"));
            }
            Ok(self.pids.borrow().get(&session.session_id).cloned())
        }

        fn process_started_at(&self, pid: u32) -> Option<DateTime<Utc>> {
            self.process_start_times.get(&pid).cloned()
        }

        fn process_start_info(&self, pid: u32) -> Option<ProcessStartInfo> {
            self.process_started_at(pid)
                .map(|started_at| ProcessStartInfo {
                    token: format!("fake:{pid}"),
                    started_at,
                })
        }

        fn process_start_info_matches(&self, pid: u32, expected_token: &str) -> bool {
            !self.process_start_token_mismatches.contains(&pid)
                && expected_token == format!("fake:{pid}")
                && self.process_start_times.contains_key(&pid)
        }

        fn has_remote_control(&self, _session: &Session, pid: u32) -> bool {
            self.remote_control_pids.contains(&pid)
        }

        fn has_used_server(
            &self,
            _sessions_dir: &Path,
            session: &Session,
            _pid: u32,
        ) -> Result<bool> {
            self.used_server
                .get(&session.session_id)
                .copied()
                .unwrap_or(Some(false))
                .ok_or_else(|| anyhow::anyhow!("fixture connection query failure"))
        }

        fn pid_is_in_session_pane(&self, session: &Session, _pid: u32) -> bool {
            session.tmux_info.is_some() && !self.outside_pane_pids.contains(&_pid)
        }
    }

    impl DraftProbe for ResumingProbe {
        fn draft_observed_at(
            &self,
            _session: &Session,
            _now: DateTime<Utc>,
        ) -> Option<DateTime<Utc>> {
            None
        }
    }

    impl SessionProbe for ResumingProbe {
        fn resolve_pid(&self, session: &Session) -> Result<Option<u32>> {
            if session.session_id == "session-first" {
                store::update_session_in(&self.sessions_dir, "session-second", |current| {
                    current.status = SessionStatus::Running;
                    current.updated_at = Utc::now();
                    true
                })?;
                return Ok(Some(4242));
            }

            Ok(None)
        }
    }

    fn make_session(id: &str, status: SessionStatus, updated_at: DateTime<Utc>) -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: id.to_string(),
            work_type: None,
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/tmp"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status,
            created_at: updated_at,
            updated_at,
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: std::collections::BTreeSet::new(),
            pending_agent_task_ids: std::collections::BTreeSet::new(),
            pending_permission_agent_ids: std::collections::BTreeSet::new(),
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

    fn make_codex_session(id: &str, updated_at: DateTime<Utc>) -> Session {
        Session {
            engine: Engine::Codex,
            tmux_info: Some(TmuxInfo {
                session_name: "example-session".to_string(),
                window_name: "example-window".to_string(),
                window_index: 1,
                pane_id: "%42".to_string(),
                socket_path: None,
            }),
            ..make_session(id, SessionStatus::Stopped, updated_at)
        }
    }

    #[rstest]
    #[case::remote_control(
        60,
        false,
        FakeProbe::with_pids(&[("fixture-session", 4242)]).with_remote_control(&[4242]),
        Some(30),
        None
    )]
    #[case::server_in_use(
        60,
        false,
        FakeProbe::with_pids(&[("fixture-session", 4242)])
            .with_used_server("fixture-session", Some(true)),
        Some(30),
        None
    )]
    #[case::failed_server_check(
        60,
        false,
        FakeProbe::with_pids(&[("fixture-session", 4242)])
            .with_used_server("fixture-session", None),
        Some(5),
        None
    )]
    #[case::failed_query(
        60,
        false,
        FakeProbe::default().with_failed_queries(&["fixture-session"]),
        Some(5),
        None
    )]
    #[case::idle_timeout_not_elapsed(10, false, FakeProbe::default(), Some(20), None)]
    #[case::unsent_draft(
        60,
        false,
        FakeProbe::default().with_drafts(&["fixture-session"]),
        Some(30),
        None
    )]
    #[case::shutdown_requested(
        60,
        false,
        FakeProbe::with_pids(&[("fixture-session", 4242)]),
        Some(5),
        Some(4242)
    )]
    #[case::pending_task_in_a_live_process(
        60,
        true,
        FakeProbe::with_pids(&[("fixture-session", 4242)]),
        None,
        Some(4242)
    )]
    fn tells_what_a_stopped_session_waits_for(
        test_dir: TestDir,
        #[case] idle_minutes: i64,
        #[case] pending_task: bool,
        #[case] probe: FakeProbe,
        #[case] minutes_until_due: Option<i64>,
        #[case] awaited_exit: Option<u32>,
    ) {
        let now = Utc::now();
        let mut session = make_session(
            "fixture-session",
            SessionStatus::Stopped,
            now - TimeDelta::minutes(idle_minutes),
        );
        if pending_task {
            session
                .pending_bg_task_ids
                .insert("fixture-task".to_string());
        }
        save_session_to(&test_dir.path, &session).expect("save session");

        let evaluation = evaluate(
            &PauseContext {
                sessions_dir: &test_dir.path,
                stopped_timeout: Some(Duration::from_secs(30 * 60)),
                sender: &RecordingSender::default(),
                probe: &probe,
                syncer: &RecordingTmuxStatusSyncer::default(),
                dry_run: false,
            },
            "fixture-session",
            now,
            &mut SweepReport::default(),
        )
        .expect("evaluate session");

        assert_eq!(
            evaluation.map(|evaluation| evaluation.wait),
            Some(Wait {
                at: minutes_until_due.map(|minutes| now + TimeDelta::minutes(minutes)),
                exit: awaited_exit,
            }),
        );
    }

    type SweepObservation = (
        SweepReport,
        Vec<(Option<String>, String)>,
        Vec<(u32, i32)>,
        SessionStatus,
        bool,
    );

    fn observe_codex_sweep(
        test_dir: &TestDir,
        sender: &RecordingSender,
        session: Session,
        dry_run: bool,
    ) -> SweepObservation {
        let session_id = session.session_id.clone();
        save_session_to(&test_dir.path, &session).expect("save");
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            sender,
            &FakeProbe::with_pids(&[(&session_id, 4242)]),
            &RecordingTmuxStatusSyncer::default(),
            dry_run,
        )
        .expect("sweep");
        let reloaded = store::load_session_from(&test_dir.path, &session_id)
            .expect("load")
            .expect("session exists");

        (
            report,
            sender.ctrl_d_calls.borrow().clone(),
            sender.calls.borrow().clone(),
            reloaded.status,
            reloaded.sweep_signaled,
        )
    }

    #[rstest]
    fn codex_graceful_exit_restores_terminal_before_pause(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let sender = RecordingSender::default();
        sender.graceful_exit_result.replace(true);
        let mut session = make_codex_session("codex", old);
        if let Some(tmux_info) = session.tmux_info.as_mut() {
            tmux_info.socket_path = Some("/tmp/armyknife-test/server.sock".to_string());
        }
        let actual = observe_codex_sweep(&test_dir, &sender, session, false);

        assert_eq!(
            actual,
            (
                SweepReport {
                    scanned: 1,
                    paused: 1,
                    signaled: 0,
                    waiting: 0,
                    active: 0,
                },
                vec![(
                    Some("/tmp/armyknife-test/server.sock".to_string()),
                    "%42".to_string(),
                )],
                Vec::new(),
                SessionStatus::Paused,
                false,
            )
        );
    }

    #[rstest]
    #[case::grace_period_elapsed(false, false, true)]
    #[case::tmux_request_failed(true, false, true)]
    #[case::already_signaled(false, true, false)]
    #[case::pane_not_recorded(false, false, false)]
    fn codex_falls_back_to_sigterm(
        test_dir: TestDir,
        #[case] ctrl_d_fails: bool,
        #[case] already_signaled: bool,
        #[case] has_tmux_info: bool,
    ) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_codex_session("codex", old);
        session.sweep_signaled = already_signaled;
        if !has_tmux_info {
            session.tmux_info = None;
        }

        let sender = RecordingSender::default();
        sender.fail_ctrl_d.replace(ctrl_d_fails);
        let actual = observe_codex_sweep(&test_dir, &sender, session, false);
        let expected_ctrl_d_calls = has_tmux_info
            .then(|| (None, "%42".to_string()))
            .filter(|_| !already_signaled)
            .into_iter()
            .collect::<Vec<_>>();

        assert_eq!(
            actual,
            (
                SweepReport {
                    scanned: 1,
                    paused: 0,
                    signaled: 1,
                    waiting: 0,
                    active: 0,
                },
                expected_ctrl_d_calls,
                vec![(4242, libc::SIGTERM)],
                SessionStatus::Stopped,
                true,
            )
        );
    }

    #[rstest]
    fn sends_codex_sigterm_without_ctrl_d_when_pid_is_outside_recorded_pane(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_codex_session("codex-session", old);
        save_session_to(&test_dir.path, &session).expect("save");
        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("codex-session", 4242)])
            .with_pids_outside_session_pane(&[4242]);

        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");
        let reloaded = store::load_session_from(&test_dir.path, "codex-session")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                sender.ctrl_d_calls.borrow().clone(),
                sender.calls.borrow().clone(),
                reloaded.status,
                reloaded.sweep_signaled,
            ),
            (
                SweepReport {
                    scanned: 1,
                    signaled: 1,
                    ..SweepReport::default()
                },
                Vec::new(),
                vec![(4242, libc::SIGTERM)],
                SessionStatus::Stopped,
                true,
            ),
        );
    }

    #[rstest]
    fn dry_run_does_not_request_codex_shutdown(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let sender = RecordingSender::default();
        let actual =
            observe_codex_sweep(&test_dir, &sender, make_codex_session("codex", old), true);

        assert_eq!(
            actual,
            (
                SweepReport {
                    scanned: 1,
                    paused: 0,
                    signaled: 1,
                    waiting: 0,
                    active: 0,
                },
                Vec::new(),
                Vec::new(),
                SessionStatus::Stopped,
                false,
            )
        );
    }

    #[rstest]
    fn signals_elapsed_stopped_session_with_live_pid(test_dir: TestDir) {
        // resolve_pid still finds a live claude process, so this run can
        // only (re-)send SIGTERM -- it cannot confirm the process has
        // actually exited yet.
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-a", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("sess-a", 4242)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(
            report,
            SweepReport {
                scanned: 1,
                paused: 0,
                signaled: 1,
                waiting: 0,
                active: 0,
            }
        );
        assert_eq!(*sender.calls.borrow(), vec![(4242, libc::SIGTERM)]);

        let reloaded = store::load_session_from(&test_dir.path, "sess-a")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Stopped);
        assert!(
            reloaded.sweep_signaled,
            "signaling should mark sweep_signaled so hook.rs's SessionEnd \
             handler can recognize this shutdown as sweep's own"
        );
    }

    #[rstest]
    fn remote_control_blocks_pause(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        for id in ["remote", "local"] {
            save_session_to(
                &test_dir.path,
                &make_session(id, SessionStatus::Stopped, old),
            )
            .expect("save");
        }

        let sender = RecordingSender::default();
        let probe =
            FakeProbe::with_pids(&[("remote", 1111), ("local", 2222)]).with_remote_control(&[1111]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        let state = |id: &str| {
            let session = store::load_session_from(&test_dir.path, id)
                .expect("load")
                .expect("session exists");
            (session.status, session.sweep_signaled)
        };
        assert_eq!(
            (
                report,
                sender.calls.borrow().clone(),
                state("remote"),
                state("local"),
            ),
            (
                SweepReport {
                    scanned: 2,
                    paused: 0,
                    signaled: 1,
                    waiting: 0,
                    active: 1,
                },
                vec![(2222, libc::SIGTERM)],
                (SessionStatus::Stopped, false),
                (SessionStatus::Stopped, true),
            ),
        );
    }

    #[rstest]
    fn reloads_each_session_before_deciding_to_pause(test_dir: TestDir) {
        let first_updated_at = Utc::now() - TimeDelta::minutes(50);
        let second_updated_at = Utc::now() - TimeDelta::hours(2);
        save_session_to(
            &test_dir.path,
            &make_session("session-first", SessionStatus::Stopped, first_updated_at),
        )
        .expect("save first session");
        save_session_to(
            &test_dir.path,
            &make_session("session-second", SessionStatus::Stopped, second_updated_at),
        )
        .expect("save second session");

        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &RecordingSender::default(),
            &ResumingProbe {
                sessions_dir: test_dir.path.clone(),
            },
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");
        let second = store::load_session_from(&test_dir.path, "session-second")
            .expect("load second session")
            .expect("second session exists");

        assert_eq!(
            (report, second.status),
            (
                SweepReport {
                    scanned: 2,
                    paused: 0,
                    signaled: 1,
                    waiting: 0,
                    active: 1,
                },
                SessionStatus::Running,
            )
        );
    }

    #[rstest]
    fn confirms_paused_once_second_sweep_finds_no_resolvable_pid(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-a", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();

        let first_pass = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &FakeProbe::with_pids(&[("sess-a", 4242)]),
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("first sweep");
        assert_eq!(
            first_pass,
            SweepReport {
                scanned: 1,
                paused: 0,
                signaled: 1,
                waiting: 0,
                active: 0,
            }
        );

        // The process has since exited -- resolve_pid no longer finds it.
        let second_pass = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &FakeProbe::default(),
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("second sweep");
        assert_eq!(
            second_pass,
            SweepReport {
                scanned: 1,
                paused: 1,
                signaled: 0,
                waiting: 0,
                active: 0,
            }
        );
        assert_eq!(*sender.calls.borrow(), vec![(4242, libc::SIGTERM)]);

        let reloaded = store::load_session_from(&test_dir.path, "sess-a")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Paused);
        assert!(
            !reloaded.sweep_signaled,
            "confirming Paused should clear sweep_signaled"
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running)]
    #[case::waiting(SessionStatus::WaitingInput)]
    #[case::already_paused(SessionStatus::Paused)]
    fn counts_active_sessions(test_dir: TestDir, #[case] status: SessionStatus) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-b", status, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(report.scanned, 1);
        assert_eq!(report.paused, 0);
        assert_eq!(report.active, 1);
        assert!(sender.calls.borrow().is_empty());

        let reloaded = store::load_session_from(&test_dir.path, "sess-b")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, status);
    }

    #[rstest]
    fn signals_multiple_live_processes_after_resume_hook_grace(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        save_session_to(
            &test_dir.path,
            &make_session("sess-paused", SessionStatus::Paused, old),
        )
        .expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_multiple_pids("sess-paused", &[4242, 5252])
            .with_process_start_times(&[
                (4242, old - TimeDelta::minutes(1)),
                (5252, old - TimeDelta::minutes(1)),
            ]);
        let first_report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("first sweep");
        let first_signals = sender.calls.borrow().clone();
        let armed = store::load_session_from(&test_dir.path, "sess-paused")
            .expect("load")
            .expect("session exists");
        make_paused_reap_grace_ready(&test_dir.path, "sess-paused");

        let second_report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("second sweep");
        let reloaded = store::load_session_from(&test_dir.path, "sess-paused")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                first_report,
                first_signals,
                (armed.status, armed.sweep_signaled),
                second_report,
                sender.calls.borrow().clone(),
                (reloaded.status, reloaded.sweep_signaled),
            ),
            (
                SweepReport {
                    scanned: 1,
                    active: 1,
                    ..SweepReport::default()
                },
                Vec::new(),
                (SessionStatus::Paused, false),
                SweepReport {
                    scanned: 1,
                    signaled: 1,
                    ..SweepReport::default()
                },
                vec![(4242, libc::SIGTERM), (5252, libc::SIGTERM)],
                (SessionStatus::Paused, true),
            ),
        );
    }

    #[rstest]
    fn signals_paused_processes_even_when_they_started_after_pause(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::minutes(11);
        save_session_to(
            &test_dir.path,
            &make_session("sess-paused-mixed", SessionStatus::Paused, old),
        )
        .expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_multiple_pids("sess-paused-mixed", &[4242, 5252])
            .with_process_start_times(&[
                (4242, old - TimeDelta::minutes(1)),
                (5252, old + TimeDelta::minutes(4)),
            ]);
        let first_report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(10 * 60),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("first sweep");
        let first_signals = sender.calls.borrow().clone();
        make_paused_reap_grace_ready(&test_dir.path, "sess-paused-mixed");

        let second_report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(10 * 60),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("second sweep");
        let reloaded = store::load_session_from(&test_dir.path, "sess-paused-mixed")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                first_report,
                first_signals,
                second_report,
                sender.calls.borrow().clone(),
                (reloaded.status, reloaded.sweep_signaled),
            ),
            (
                SweepReport {
                    scanned: 1,
                    active: 1,
                    ..SweepReport::default()
                },
                Vec::new(),
                SweepReport {
                    scanned: 1,
                    signaled: 1,
                    ..SweepReport::default()
                },
                vec![(4242, libc::SIGTERM), (5252, libc::SIGTERM)],
                (SessionStatus::Paused, true),
            ),
        );
    }

    #[rstest]
    fn skips_signal_when_pid_start_identity_changes_after_probe(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        save_session_to(
            &test_dir.path,
            &make_session("sess-paused-reused-pid", SessionStatus::Paused, old),
        )
        .expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("sess-paused-reused-pid", 4242)])
            .with_process_start_times(&[(4242, old - TimeDelta::minutes(1))])
            .with_process_start_token_mismatches(&[4242]);
        let first_report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("first sweep");
        make_paused_reap_grace_ready(&test_dir.path, "sess-paused-reused-pid");
        let second_report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("second sweep");
        let reloaded = store::load_session_from(&test_dir.path, "sess-paused-reused-pid")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                first_report,
                second_report,
                sender.calls.borrow().clone(),
                (reloaded.status, reloaded.sweep_signaled),
            ),
            (
                SweepReport {
                    scanned: 1,
                    active: 1,
                    ..SweepReport::default()
                },
                SweepReport {
                    scanned: 1,
                    active: 1,
                    ..SweepReport::default()
                },
                Vec::new(),
                (SessionStatus::Paused, false),
            ),
        );
    }

    #[derive(Debug)]
    struct PausedProtectionInput {
        remote_control: bool,
        dry_run: bool,
        process_start_unavailable: bool,
        draft_observed: bool,
        already_armed: bool,
        grace_elapsed: bool,
    }

    #[derive(Debug)]
    struct PausedProtectionExpected {
        report: SweepReport,
        sweep_signaled: bool,
    }

    #[rstest]
    #[case::remote_control_keeps_session_active(
        PausedProtectionInput {
            remote_control: true,
            dry_run: false,
            process_start_unavailable: false,
            draft_observed: false,
            already_armed: false,
            grace_elapsed: false,
        },
        PausedProtectionExpected {
            report: SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
            sweep_signaled: false,
        },
    )]
    #[case::remote_control_rearms_hook_grace(
        PausedProtectionInput {
            remote_control: true,
            dry_run: false,
            process_start_unavailable: false,
            draft_observed: false,
            already_armed: true,
            grace_elapsed: false,
        },
        PausedProtectionExpected {
            report: SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
            sweep_signaled: false,
        },
    )]
    #[case::dry_run_waits_for_resume_hook(
        PausedProtectionInput {
            remote_control: false,
            dry_run: true,
            process_start_unavailable: false,
            draft_observed: false,
            already_armed: false,
            grace_elapsed: false,
        },
        PausedProtectionExpected {
            report: SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
            sweep_signaled: false,
        },
    )]
    #[case::dry_run_reports_signal_after_grace(
        PausedProtectionInput {
            remote_control: false,
            dry_run: true,
            process_start_unavailable: false,
            draft_observed: false,
            already_armed: true,
            grace_elapsed: true,
        },
        PausedProtectionExpected {
            report: SweepReport { scanned: 1, signaled: 1, ..SweepReport::default() },
            sweep_signaled: true,
        },
    )]
    #[case::unknown_start_time_keeps_session_active(
        PausedProtectionInput {
            remote_control: false,
            dry_run: false,
            process_start_unavailable: true,
            draft_observed: false,
            already_armed: false,
            grace_elapsed: false,
        },
        PausedProtectionExpected {
            report: SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
            sweep_signaled: false,
        },
    )]
    #[case::draft_keeps_session_active(
        PausedProtectionInput {
            remote_control: false,
            dry_run: false,
            process_start_unavailable: false,
            draft_observed: true,
            already_armed: false,
            grace_elapsed: false,
        },
        PausedProtectionExpected {
            report: SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
            sweep_signaled: false,
        },
    )]
    #[case::draft_rearms_hook_grace(
        PausedProtectionInput {
            remote_control: false,
            dry_run: false,
            process_start_unavailable: false,
            draft_observed: true,
            already_armed: true,
            grace_elapsed: false,
        },
        PausedProtectionExpected {
            report: SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
            sweep_signaled: false,
        },
    )]
    fn preserves_paused_process_protections(
        test_dir: TestDir,
        #[case] input: PausedProtectionInput,
        #[case] expected: PausedProtectionExpected,
    ) {
        let updated_at = Utc::now() - TimeDelta::hours(1);
        let process_started_at = updated_at - TimeDelta::minutes(1);
        let mut session = make_session("sess-paused-protected", SessionStatus::Paused, updated_at);
        session.sweep_signaled = input.already_armed;
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let syncer = RecordingTmuxStatusSyncer::default();
        let process_start_times = if input.process_start_unavailable {
            Vec::new()
        } else {
            vec![(4242, process_started_at)]
        };
        let probe = FakeProbe::with_pids(&[("sess-paused-protected", 4242)])
            .with_process_start_times(&process_start_times)
            .with_drafts(if input.draft_observed {
                &["sess-paused-protected"]
            } else {
                &[]
            })
            .with_remote_control(if input.remote_control { &[4242] } else { &[] });
        if input.grace_elapsed {
            make_paused_reap_grace_ready(&test_dir.path, "sess-paused-protected");
        }
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &syncer,
            input.dry_run,
        )
        .expect("sweep");
        let reloaded = store::load_session_from(&test_dir.path, "sess-paused-protected")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                sender.calls.borrow().clone(),
                syncer.calls.borrow().clone(),
                (
                    reloaded.status,
                    reloaded.sweep_signaled,
                    reloaded.updated_at,
                ),
            ),
            (
                expected.report,
                Vec::new(),
                Vec::new(),
                (SessionStatus::Paused, expected.sweep_signaled, updated_at),
            ),
        );
    }

    #[rstest]
    #[case::sweep_clears_marker(false, false)]
    #[case::dry_run_keeps_marker(true, true)]
    fn clears_paused_reap_marker_when_no_process_matches(
        test_dir: TestDir,
        #[case] dry_run: bool,
        #[case] expected_marker: bool,
    ) {
        let updated_at = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("fixture-paused-empty", SessionStatus::Paused, updated_at);
        session.sweep_signaled = true;
        save_session_to(&test_dir.path, &session).expect("save");
        make_paused_reap_grace_ready(&test_dir.path, "fixture-paused-empty");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_multiple_pids("fixture-paused-empty", &[]);
        let report = sweep_impl(
            &test_dir.path,
            None,
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            dry_run,
        )
        .expect("sweep");
        let reloaded = store::load_session_from(&test_dir.path, "fixture-paused-empty")
            .expect("load")
            .expect("session exists");
        let grace_marker_count = std::fs::read_dir(test_dir.path.join("paused-reap-grace"))
            .expect("list grace markers")
            .count();

        assert_eq!(
            (
                report,
                sender.calls.borrow().clone(),
                reloaded.sweep_signaled,
                reloaded.updated_at,
                grace_marker_count,
            ),
            (
                SweepReport {
                    scanned: 1,
                    ..SweepReport::default()
                },
                Vec::new(),
                expected_marker,
                updated_at,
                usize::from(dry_run),
            ),
        );
    }

    #[rstest]
    fn pending_background_tasks_protect_a_paused_process(test_dir: TestDir) {
        let updated_at = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("fixture-paused-pending", SessionStatus::Paused, updated_at);
        session.sweep_signaled = true;
        session
            .pending_bg_task_ids
            .insert("task-fixture".to_string());
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("fixture-paused-pending", 4242)]);
        let report = sweep_impl(
            &test_dir.path,
            None,
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");
        let reloaded = store::load_session_from(&test_dir.path, "fixture-paused-pending")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                sender.calls.borrow().clone(),
                reloaded.sweep_signaled,
                reloaded.pending_bg_task_ids,
            ),
            (
                SweepReport {
                    scanned: 1,
                    active: 1,
                    ..SweepReport::default()
                },
                Vec::new(),
                false,
                ["task-fixture".to_string()]
                    .into_iter()
                    .collect::<std::collections::BTreeSet<_>>(),
            ),
        );
    }

    #[rstest]
    fn clears_stale_pending_ids_before_reaping_a_paused_process(test_dir: TestDir) {
        let now = Utc::now();
        let updated_at = now - TimeDelta::minutes(10);
        let session_id = "fixture-paused-stale-task";
        let mut session = make_session(session_id, SessionStatus::Paused, updated_at);
        session
            .pending_bg_task_ids
            .insert("stale-task-fixture".to_string());
        save_session_to(&test_dir.path, &session).expect("save");
        make_paused_reap_grace_ready(&test_dir.path, session_id);

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[(session_id, 4242)])
            .with_process_start_times(&[(4242, updated_at + TimeDelta::minutes(2))]);
        let report = sweep_impl(
            &test_dir.path,
            None,
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");
        let reloaded = store::load_session_from(&test_dir.path, session_id)
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                reloaded.pending_bg_task_ids,
                reloaded.sweep_signaled,
                sender.calls.borrow().clone(),
            ),
            (
                SweepReport {
                    scanned: 1,
                    signaled: 1,
                    ..SweepReport::default()
                },
                std::collections::BTreeSet::new(),
                true,
                vec![(4242, libc::SIGTERM)],
            ),
        );
    }

    #[rstest]
    fn reports_paused_process_hook_and_exit_waits(test_dir: TestDir) {
        let now = Utc::now();
        let updated_at = now - TimeDelta::hours(1);
        save_session_to(
            &test_dir.path,
            &make_session("fixture-paused-wait", SessionStatus::Paused, updated_at),
        )
        .expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("fixture-paused-wait", 4242)])
            .with_process_start_times(&[(4242, updated_at)]);
        let syncer = RecordingTmuxStatusSyncer::default();
        let context = PauseContext {
            sessions_dir: &test_dir.path,
            stopped_timeout: None,
            sender: &sender,
            probe: &probe,
            syncer: &syncer,
            dry_run: false,
        };
        let first_wait = evaluate(
            &context,
            "fixture-paused-wait",
            now,
            &mut SweepReport::default(),
        )
        .expect("first evaluation")
        .expect("session exists")
        .wait;
        let later = now + TimeDelta::minutes(5);
        let second_wait = evaluate(
            &context,
            "fixture-paused-wait",
            later,
            &mut SweepReport::default(),
        )
        .expect("second evaluation")
        .expect("session exists")
        .wait;

        assert_eq!(
            (first_wait, second_wait, sender.calls.borrow().clone()),
            (
                Wait {
                    at: after(now, RETRY_AFTER),
                    exit: None,
                },
                Wait {
                    at: after(later, RETRY_AFTER),
                    exit: Some(4242),
                },
                vec![(4242, libc::SIGTERM)],
            ),
        );
    }

    #[rstest]
    fn retries_unresolved_paused_processes_in_the_daemon_schedule(test_dir: TestDir) {
        let now = Utc::now();
        let session_id = "fixture-paused-unresolved";
        let session = make_session(session_id, SessionStatus::Paused, now);
        save_session_to(&test_dir.path, &session).expect("save");

        let mut schedule = super::super::schedule::Schedule::default();
        schedule.observe(session, now, None);
        assert_eq!(schedule.take_due_pause(now), vec![session_id.to_string()]);

        let sender = RecordingSender::default();
        let probe = FakeProbe::default();
        let syncer = RecordingTmuxStatusSyncer::default();
        let context = PauseContext {
            sessions_dir: &test_dir.path,
            stopped_timeout: None,
            sender: &sender,
            probe: &probe,
            syncer: &syncer,
            dry_run: false,
        };
        let evaluation = evaluate(&context, session_id, now, &mut SweepReport::default())
            .expect("evaluation")
            .expect("session exists");
        let wait = evaluation.wait;
        schedule.evaluated(session_id, Some(evaluation));

        assert_eq!(
            (
                wait,
                schedule.next_deadline(),
                schedule.take_due_pause(now + TimeDelta::minutes(4)),
                schedule.take_due_pause(now + TimeDelta::minutes(5)),
            ),
            (
                Wait {
                    at: after(now, RETRY_AFTER),
                    exit: None,
                },
                after(now, RETRY_AFTER),
                Vec::new(),
                vec![session_id.to_string()],
            ),
        );
    }

    #[rstest]
    fn clears_paused_process_grace_when_identity_is_unresolved(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session_id = "fixture-unresolved-paused";
        let mut session = make_session(session_id, SessionStatus::Paused, old);
        session.sweep_signaled = true;
        save_session_to(&test_dir.path, &session).expect("save");
        make_paused_reap_grace_ready(&test_dir.path, session_id);

        let sender = RecordingSender::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(60 * 30),
            &sender,
            &FakeProbe::default(),
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");
        let session = store::load_session_from(&test_dir.path, session_id)
            .expect("load")
            .expect("session exists");
        let marker_count = std::fs::read_dir(test_dir.path.join("paused-reap-grace"))
            .expect("read grace directory")
            .count();

        assert_eq!(
            (
                report,
                session.status,
                session.sweep_signaled,
                sender.calls.borrow().clone(),
                marker_count,
            ),
            (
                SweepReport {
                    scanned: 1,
                    active: 1,
                    ..SweepReport::default()
                },
                SessionStatus::Paused,
                false,
                Vec::new(),
                0,
            ),
        );
    }

    #[derive(Debug)]
    struct PausedReapingInput {
        dry_run: bool,
        has_recent_message: bool,
        notification_scan_failed: bool,
        initial_sweep_signaled: bool,
        grace_elapsed: bool,
    }

    #[derive(Debug)]
    struct PausedReapingExpected {
        expected_sweep_signaled: bool,
        expected_wait_exit: Option<u32>,
        expected_report: SweepReport,
        expected_signals: Vec<(u32, i32)>,
    }

    #[rstest]
    #[case::pending_notification(
        PausedReapingInput {
            dry_run: false,
            has_recent_message: true,
            notification_scan_failed: false,
            initial_sweep_signaled: true,
            grace_elapsed: false,
        },
        PausedReapingExpected {
            expected_sweep_signaled: false,
            expected_wait_exit: None,
            expected_report: SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
            expected_signals: Vec::new(),
        },
    )]
    #[case::dry_run_pending_notification(
        PausedReapingInput {
            dry_run: true,
            has_recent_message: true,
            notification_scan_failed: false,
            initial_sweep_signaled: false,
            grace_elapsed: false,
        },
        PausedReapingExpected {
            expected_sweep_signaled: false,
            expected_wait_exit: None,
            expected_report: SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
            expected_signals: Vec::new(),
        },
    )]
    #[case::no_pending_notification_pid_started_before_grace_boundary(
        PausedReapingInput {
            dry_run: false,
            has_recent_message: false,
            notification_scan_failed: false,
            initial_sweep_signaled: true,
            grace_elapsed: true,
        },
        PausedReapingExpected {
            expected_sweep_signaled: true,
            expected_wait_exit: Some(4242),
            expected_report: SweepReport { scanned: 1, signaled: 1, ..SweepReport::default() },
            expected_signals: vec![(4242, libc::SIGTERM)],
        },
    )]
    #[case::notification_scan_failed(
        PausedReapingInput {
            dry_run: false,
            has_recent_message: false,
            notification_scan_failed: true,
            initial_sweep_signaled: true,
            grace_elapsed: false,
        },
        PausedReapingExpected {
            expected_sweep_signaled: false,
            expected_wait_exit: None,
            expected_report: SweepReport { scanned: 1, active: 1, ..SweepReport::default() },
            expected_signals: Vec::new(),
        },
    )]
    #[case::dry_run_elapsed_grace(
        PausedReapingInput {
            dry_run: true,
            has_recent_message: false,
            notification_scan_failed: false,
            initial_sweep_signaled: false,
            grace_elapsed: true,
        },
        PausedReapingExpected {
            expected_sweep_signaled: false,
            expected_wait_exit: None,
            expected_report: SweepReport { scanned: 1, signaled: 1, ..SweepReport::default() },
            expected_signals: Vec::new(),
        },
    )]
    fn paused_reaping_handles_recent_notifications(
        test_dir: TestDir,
        #[case] input: PausedReapingInput,
        #[case] expected: PausedReapingExpected,
    ) {
        let now = Utc::now();
        let session_id = "fixture-paused-session";
        let mut session = make_session(session_id, SessionStatus::Paused, now);
        session.sweep_signaled = input.initial_sweep_signaled;
        save_session_to(&test_dir.path, &session).expect("save");

        let process_started_at =
            now - TimeDelta::seconds(RETRY_AFTER.as_secs() as i64) - TimeDelta::minutes(5);
        let mut probe = FakeProbe::with_pids(&[(session_id, 4242)])
            .with_process_start_times(&[(4242, process_started_at)]);
        if input.has_recent_message {
            probe = probe.with_recent_notifications(&[session_id]);
        }
        if input.notification_scan_failed {
            probe = probe.with_failed_notification_queries(&[session_id]);
        }
        if input.grace_elapsed {
            make_paused_reap_grace_ready(&test_dir.path, session_id);
        }
        let sender = RecordingSender::default();
        let syncer = RecordingTmuxStatusSyncer::default();
        let context = PauseContext {
            sessions_dir: &test_dir.path,
            stopped_timeout: None,
            sender: &sender,
            probe: &probe,
            syncer: &syncer,
            dry_run: input.dry_run,
        };
        let mut report = SweepReport::default();
        let wait = evaluate(&context, session_id, now, &mut report)
            .expect("evaluation")
            .expect("session exists")
            .wait;
        let reloaded = store::load_session_from(&test_dir.path, session_id)
            .expect("load")
            .expect("session exists");
        let expected_wait = Wait {
            at: after(now, RETRY_AFTER),
            exit: expected.expected_wait_exit,
        };

        assert_eq!(
            (
                wait,
                report,
                reloaded.status,
                reloaded.sweep_signaled,
                sender.calls.borrow().clone(),
            ),
            (
                expected_wait,
                expected.expected_report,
                SessionStatus::Paused,
                expected.expected_sweep_signaled,
                expected.expected_signals,
            ),
        );
    }

    #[rstest]
    fn accepts_notifications_during_grace_and_restarts_the_wait(test_dir: TestDir) {
        let now = Utc::now();
        let session_id = "fixture-paused-notification-grace";
        save_session_to(
            &test_dir.path,
            &make_session(session_id, SessionStatus::Paused, now),
        )
        .expect("save");

        let sender = RecordingSender::default();
        let syncer = RecordingTmuxStatusSyncer::default();
        let probe = FakeProbe::with_pids(&[(session_id, 4242)])
            .with_process_start_times(&[(4242, now - TimeDelta::minutes(1))]);
        let context = PauseContext {
            sessions_dir: &test_dir.path,
            stopped_timeout: None,
            sender: &sender,
            probe: &probe,
            syncer: &syncer,
            dry_run: false,
        };
        let first_wait = evaluate(&context, session_id, now, &mut SweepReport::default())
            .expect("first evaluation")
            .expect("session exists")
            .wait;
        let first_session = store::load_session_from(&test_dir.path, session_id)
            .expect("load")
            .expect("session exists");

        let notification_probe = FakeProbe::with_pids(&[(session_id, 4242)])
            .with_process_start_times(&[(4242, now - TimeDelta::minutes(1))])
            .with_recent_notifications(&[session_id]);
        let notification_context = PauseContext {
            sessions_dir: &test_dir.path,
            stopped_timeout: None,
            sender: &sender,
            probe: &notification_probe,
            syncer: &syncer,
            dry_run: false,
        };
        let notification_wait = evaluate(
            &notification_context,
            session_id,
            now + TimeDelta::minutes(1),
            &mut SweepReport::default(),
        )
        .expect("notification evaluation")
        .expect("session exists")
        .wait;
        let after_notification = store::load_session_from(&test_dir.path, session_id)
            .expect("load")
            .expect("session exists");

        let resumed_wait = evaluate(
            &context,
            session_id,
            now + TimeDelta::minutes(2),
            &mut SweepReport::default(),
        )
        .expect("post-notification evaluation")
        .expect("session exists")
        .wait;

        assert_eq!(
            (
                first_wait,
                first_session.sweep_signaled,
                notification_wait,
                after_notification.sweep_signaled,
                resumed_wait,
                sender.calls.borrow().clone(),
            ),
            (
                Wait {
                    at: after(now, RETRY_AFTER),
                    exit: None,
                },
                false,
                Wait {
                    at: after(now + TimeDelta::minutes(1), RETRY_AFTER),
                    exit: None,
                },
                false,
                Wait {
                    at: after(now + TimeDelta::minutes(2), RETRY_AFTER),
                    exit: None,
                },
                Vec::new(),
            ),
        );
    }

    #[rstest]
    fn dry_run_reports_signal_after_grace_without_setting_the_shutdown_flag(test_dir: TestDir) {
        let now = Utc::now();
        let session_id = "fixture-paused-dry-run-grace";
        save_session_to(
            &test_dir.path,
            &make_session(session_id, SessionStatus::Paused, now),
        )
        .expect("save");
        make_paused_reap_grace_ready(&test_dir.path, session_id);

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[(session_id, 4242)]).with_process_start_times(&[(
            4242,
            now - TimeDelta::seconds(RETRY_AFTER.as_secs() as i64 + 75),
        )]);
        let context = PauseContext {
            sessions_dir: &test_dir.path,
            stopped_timeout: None,
            sender: &sender,
            probe: &probe,
            syncer: &RecordingTmuxStatusSyncer::default(),
            dry_run: true,
        };
        let mut report = SweepReport::default();
        let wait = evaluate(&context, session_id, now, &mut report)
            .expect("evaluation")
            .expect("session exists")
            .wait;

        assert_eq!(
            (
                wait,
                report,
                store::load_session_from(&test_dir.path, session_id)
                    .expect("load")
                    .expect("session exists")
                    .sweep_signaled,
                sender.calls.borrow().clone(),
            ),
            (
                Wait {
                    at: after(now, RETRY_AFTER),
                    exit: None,
                },
                SweepReport {
                    scanned: 1,
                    signaled: 1,
                    ..SweepReport::default()
                },
                false,
                Vec::new(),
            ),
        );
    }

    #[rstest]
    #[case::missing(None, false, true, 0)]
    #[case::ended(Some(SessionStatus::Ended), false, true, 0)]
    #[case::resumed(Some(SessionStatus::Running), false, false, 0)]
    #[case::dry_run_resumed(Some(SessionStatus::Running), true, false, 1)]
    fn clears_grace_for_sessions_that_are_not_paused(
        test_dir: TestDir,
        #[case] stored_status: Option<SessionStatus>,
        #[case] dry_run: bool,
        #[case] expected_no_evaluation: bool,
        #[case] expected_markers: usize,
    ) {
        let now = Utc::now();
        let session_id = "fixture-grace-not-paused";
        let mut session = make_session(session_id, SessionStatus::Paused, now);
        save_session_to(&test_dir.path, &session).expect("save paused session");
        make_paused_reap_grace_ready(&test_dir.path, session_id);
        if let Some(status) = stored_status {
            session.status = status;
            session.updated_at = now + TimeDelta::seconds(1);
            save_session_to(&test_dir.path, &session).expect("save changed session");
        } else {
            store::delete_session_from_with_storage(&test_dir.path, session_id, None)
                .expect("delete session");
        }

        let sender = RecordingSender::default();
        let context = PauseContext {
            sessions_dir: &test_dir.path,
            stopped_timeout: None,
            sender: &sender,
            probe: &FakeProbe::default(),
            syncer: &RecordingTmuxStatusSyncer::default(),
            dry_run,
        };
        let mut report = SweepReport::default();
        let evaluation = evaluate(&context, session_id, now, &mut report).expect("evaluate");
        let actual_markers = std::fs::read_dir(test_dir.path.join("paused-reap-grace"))
            .expect("read grace markers")
            .count();

        assert_eq!(
            (evaluation.is_none(), actual_markers),
            (expected_no_evaluation, expected_markers),
        );
    }

    #[rstest]
    fn rearms_before_signaling_a_recently_resumed_paused_process(test_dir: TestDir) {
        let marker_started_at = Utc::now();
        let updated_at = marker_started_at - TimeDelta::minutes(1);
        let session_id = "fixture-paused-session";
        save_session_to(
            &test_dir.path,
            &make_session(session_id, SessionStatus::Paused, updated_at),
        )
        .expect("save");
        let session = store::load_session_from(&test_dir.path, session_id)
            .expect("load")
            .expect("session exists");
        super::super::paused_reap_grace::prepare(&test_dir.path, &session, marker_started_at, &[])
            .expect("arm initial grace");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[(session_id, 4242)])
            .with_process_start_times(&[(4242, marker_started_at + TimeDelta::seconds(1))]);
        let syncer = RecordingTmuxStatusSyncer::default();
        let context = PauseContext {
            sessions_dir: &test_dir.path,
            stopped_timeout: None,
            sender: &sender,
            probe: &probe,
            syncer: &syncer,
            dry_run: false,
        };
        let rearm_at = after(marker_started_at, RETRY_AFTER).expect("rearm deadline");
        let mut rearm_report = SweepReport::default();
        let rearm_wait = evaluate(&context, session_id, rearm_at, &mut rearm_report)
            .expect("rearm evaluation")
            .expect("session exists")
            .wait;
        let rearmed_session = store::load_session_from(&test_dir.path, session_id)
            .expect("load")
            .expect("session exists");
        let signal_at = after(rearm_at, RETRY_AFTER).expect("signal deadline");
        let mut signal_report = SweepReport::default();
        let signal_wait = evaluate(&context, session_id, signal_at, &mut signal_report)
            .expect("signal evaluation")
            .expect("session exists")
            .wait;
        let signaled_session = store::load_session_from(&test_dir.path, session_id)
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                rearm_wait,
                rearm_report,
                rearmed_session.sweep_signaled,
                signal_wait,
                signal_report,
                signaled_session.sweep_signaled,
                sender.calls.borrow().clone(),
            ),
            (
                Wait {
                    at: after(rearm_at, RETRY_AFTER),
                    exit: None,
                },
                SweepReport {
                    scanned: 1,
                    active: 1,
                    ..SweepReport::default()
                },
                false,
                Wait {
                    at: after(signal_at, RETRY_AFTER),
                    exit: Some(4242),
                },
                SweepReport {
                    scanned: 1,
                    signaled: 1,
                    ..SweepReport::default()
                },
                true,
                vec![(4242, libc::SIGTERM)],
            ),
        );
    }

    #[rstest]
    fn reaps_paused_sessions_when_auto_pause_is_disabled(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        save_session_to(
            &test_dir.path,
            &make_session("fixture-paused-session", SessionStatus::Paused, old),
        )
        .expect("save");
        save_session_to(
            &test_dir.path,
            &make_session("fixture-stopped-session", SessionStatus::Stopped, old),
        )
        .expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[
            ("fixture-paused-session", 4242),
            ("fixture-stopped-session", 5252),
        ])
        .with_process_start_times(&[
            (4242, old - TimeDelta::minutes(1)),
            (5252, old - TimeDelta::minutes(1)),
        ]);
        let syncer = RecordingTmuxStatusSyncer::default();
        let first_report =
            sweep_impl(&test_dir.path, None, &sender, &probe, &syncer, false).expect("first sweep");
        make_paused_reap_grace_ready(&test_dir.path, "fixture-paused-session");
        let second_report = sweep_impl(&test_dir.path, None, &sender, &probe, &syncer, false)
            .expect("second sweep");

        assert_eq!(
            (first_report, second_report, sender.calls.borrow().clone(),),
            (
                SweepReport {
                    scanned: 2,
                    active: 1,
                    ..SweepReport::default()
                },
                SweepReport {
                    scanned: 2,
                    signaled: 1,
                    ..SweepReport::default()
                },
                vec![(4242, libc::SIGTERM)],
            ),
        );
    }

    #[rstest]
    fn ended_sessions_are_not_scanned(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-ended", SessionStatus::Ended, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        // Ended sessions are skipped entirely so the scanned count matches
        // what `a agent list` displays.
        assert_eq!(report, SweepReport::default());
        assert!(sender.calls.borrow().is_empty());
    }

    #[rstest]
    fn replaced_sessions_are_not_sweep_targets(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut previous = make_session("rewound-session", SessionStatus::Ended, old);
        let mut replacement =
            make_session("replacement-session", SessionStatus::Stopped, Utc::now());
        previous.ancestor_session_ids = vec!["fixture-parent".to_string()];
        replacement.ancestor_session_ids = previous.ancestor_session_ids.clone();
        crate::commands::agent::store::save_rewind_sessions(
            &test_dir.path,
            &previous,
            &replacement,
        )
        .expect("replacement sessions should save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("rewound-session", 4242)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(60),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(
            report,
            SweepReport {
                scanned: 1,
                waiting: 1,
                ..SweepReport::default()
            },
        );
        assert!(sender.calls.borrow().is_empty());
    }

    #[rstest]
    fn counts_stopped_session_that_has_not_elapsed(test_dir: TestDir) {
        let recent = Utc::now();
        let session = make_session("sess-c", SessionStatus::Stopped, recent);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("sess-c", 4242)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(3600),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(report.scanned, 1);
        assert_eq!(report.paused, 0);
        assert_eq!(report.waiting, 1);
        assert!(sender.calls.borrow().is_empty());

        let reloaded = store::load_session_from(&test_dir.path, "sess-c")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Stopped);
    }

    #[rstest]
    fn confirms_paused_when_pid_no_longer_resolves(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("sess-no-pid", SessionStatus::Stopped, old);
        session.tmux_info = Some(TmuxInfo {
            session_name: "fixture-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%731".to_string(),
            socket_path: Some("/tmp/armyknife-test/private".to_string()),
        });
        save_session_to(&test_dir.path, &session).expect("save");

        // A confirmed pane without an agent process means the process exited.
        let sender = RecordingSender::default();
        let probe = FakeProbe::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(
            report,
            SweepReport {
                scanned: 1,
                paused: 1,
                signaled: 0,
                waiting: 0,
                active: 0,
            }
        );
        assert!(sender.calls.borrow().is_empty());

        let reloaded = store::load_session_from(&test_dir.path, "sess-no-pid")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Paused);
    }

    #[rstest]
    fn keeps_stopped_session_when_process_identity_is_unresolved_without_tmux_info(
        test_dir: TestDir,
    ) {
        let old = Utc::now() - TimeDelta::hours(1);
        save_session_to(
            &test_dir.path,
            &make_session("sess-no-tmux-unresolved", SessionStatus::Stopped, old),
        )
        .expect("save");

        let sender = RecordingSender::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &FakeProbe::default().with_failed_queries(&["sess-no-tmux-unresolved"]),
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep should keep unresolved sessions stopped");
        let reloaded = store::load_session_from(&test_dir.path, "sess-no-tmux-unresolved")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                reloaded.status,
                reloaded.sweep_signaled,
                sender.calls.borrow().clone(),
            ),
            (
                SweepReport {
                    scanned: 1,
                    active: 1,
                    ..SweepReport::default()
                },
                SessionStatus::Stopped,
                false,
                Vec::new(),
            ),
        );
    }

    #[rstest]
    fn keeps_stopped_session_when_tmux_server_query_fails(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("sess-server-error", SessionStatus::Stopped, old);
        session.tmux_info = Some(TmuxInfo {
            session_name: "fixture-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%731".to_string(),
            socket_path: Some("/tmp/armyknife-test/private".to_string()),
        });
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &FakeProbe::default().with_failed_queries(&["sess-server-error"]),
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep should continue after a server query failure");
        let reloaded = store::load_session_from(&test_dir.path, "sess-server-error")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                reloaded.status,
                reloaded.sweep_signaled,
                sender.calls.borrow().clone(),
            ),
            (
                SweepReport {
                    scanned: 1,
                    paused: 0,
                    signaled: 0,
                    waiting: 0,
                    active: 1,
                },
                SessionStatus::Stopped,
                false,
                Vec::new(),
            ),
        );
    }

    #[rstest]
    fn keeps_pending_task_ids_when_tmux_server_query_fails(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("sess-pending-query-error", SessionStatus::Stopped, old);
        session
            .pending_bg_task_ids
            .insert("bg-query-pending".to_string());
        session
            .pending_agent_task_ids
            .insert("agent-query-pending".to_string());
        session.tmux_info = Some(TmuxInfo {
            session_name: "fixture-session".to_string(),
            window_name: "fixture-window".to_string(),
            window_index: 0,
            pane_id: "%812347".to_string(),
            socket_path: Some("/tmp/armyknife-test/pending.sock".to_string()),
        });
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &FakeProbe::default().with_failed_queries(&["sess-pending-query-error"]),
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep should keep pending task state after a server query failure");
        let reloaded = store::load_session_from(&test_dir.path, "sess-pending-query-error")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                reloaded.status,
                reloaded.pending_bg_task_ids,
                reloaded.pending_agent_task_ids,
                reloaded.sweep_signaled,
                sender.calls.borrow().clone(),
            ),
            (
                SweepReport {
                    scanned: 1,
                    paused: 0,
                    signaled: 0,
                    waiting: 0,
                    active: 1,
                },
                SessionStatus::Stopped,
                std::collections::BTreeSet::from(["bg-query-pending".to_string()]),
                std::collections::BTreeSet::from(["agent-query-pending".to_string()]),
                false,
                Vec::new(),
            ),
        );
    }

    #[rstest]
    fn esrch_does_not_confirm_paused(test_dir: TestDir) {
        // resolve_pid still finds a pid, but the SIGTERM races with the
        // process actually exiting and comes back ESRCH. Confirmation is
        // driven by resolve_pid, not by the signal outcome, so status stays
        // Stopped until a later sweep observes resolve_pid returning None.
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-d", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        sender.fail_with_esrch.replace(true);
        let probe = FakeProbe::with_pids(&[("sess-d", 4242)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(
            report,
            SweepReport {
                scanned: 1,
                paused: 0,
                signaled: 1,
                waiting: 0,
                active: 0,
            }
        );
        assert_eq!(*sender.calls.borrow(), vec![(4242, libc::SIGTERM)]);

        let reloaded = store::load_session_from(&test_dir.path, "sess-d")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Stopped);
    }

    #[rstest]
    fn composer_draft_blocks_pause(test_dir: TestDir) {
        // Session was marked Stopped an hour ago, so the naive timeout
        // check would pause it, but its composer still contains a draft.
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("typing", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("typing", 4242)]).with_drafts(&["typing"]);

        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(60),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(report.paused, 0);
        assert_eq!(report.waiting, 1);
        assert!(
            sender.calls.borrow().is_empty(),
            "active user must not be SIGTERM'd"
        );

        let reloaded = store::load_session_from(&test_dir.path, "typing")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Stopped);
    }

    #[rstest]
    fn stale_snapshot_does_not_signal_codex_after_fresh_exit_observation(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_codex_session("codex-exited", old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("codex-exited", 4242)])
            .with_drafts(&["codex-exited"])
            .with_codex_process_states(&[("codex-exited", false)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");
        let reloaded = store::load_session_from(&test_dir.path, "codex-exited")
            .expect("load")
            .expect("session exists");

        assert_eq!(
            (
                report,
                sender.ctrl_d_calls.borrow().clone(),
                sender.calls.borrow().clone(),
                reloaded.status,
                reloaded.sweep_signaled,
            ),
            (
                SweepReport {
                    scanned: 1,
                    paused: 1,
                    signaled: 0,
                    waiting: 0,
                    active: 0,
                },
                Vec::new(),
                Vec::new(),
                SessionStatus::Paused,
                false,
            )
        );
    }

    #[rstest]
    // Stopped well past the timeout, but a background task launched earlier
    // in the turn -- a Bash bg shell or a Task-tool subagent, per the most
    // recent Stop hook's `background_tasks` (populated by `hook.rs`; sweep
    // does not probe task liveness itself) -- has not reported completion.
    // Pausing here would SIGTERM the live claude and kill the task with it
    // -- sweep must leave it alone and count it as active.
    #[case::bash_bg_task(|s: &mut Session| { s.pending_bg_task_ids.insert("bg-1".to_string()); })]
    #[case::agent_task(|s: &mut Session| {
        s.pending_agent_task_ids.insert("agent-task-1".to_string());
    })]
    fn pending_task_blocks_pause(test_dir: TestDir, #[case] populate: fn(&mut Session)) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("task-busy", SessionStatus::Stopped, old);
        populate(&mut session);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("task-busy", 4242)])
            .with_process_start_times(&[(4242, old - TimeDelta::hours(1))]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(60),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(report.paused, 0);
        assert_eq!(report.active, 1);
        assert!(
            sender.calls.borrow().is_empty(),
            "session with a pending background task must not be SIGTERM'd"
        );

        let reloaded = store::load_session_from(&test_dir.path, "task-busy")
            .expect("load")
            .expect("session exists");
        assert_eq!(reloaded.status, SessionStatus::Stopped);
    }

    #[rstest]
    #[case::bash_task_process_missing(
        |s: &mut Session| { s.pending_bg_task_ids.insert("bg-1".to_string()); },
        PendingTaskProcessState::Missing,
    )]
    #[case::agent_task_process_missing(
        |s: &mut Session| { s.pending_agent_task_ids.insert("agent-task-1".to_string()); },
        PendingTaskProcessState::Missing,
    )]
    #[case::bash_task_started_before_record(
        |s: &mut Session| { s.pending_bg_task_ids.insert("bg-1".to_string()); },
        PendingTaskProcessState::StartedBeforeRecord,
    )]
    #[case::agent_task_started_before_record(
        |s: &mut Session| { s.pending_agent_task_ids.insert("agent-task-1".to_string()); },
        PendingTaskProcessState::StartedBeforeRecord,
    )]
    #[case::bash_task_started_within_clock_grace(
        |s: &mut Session| { s.pending_bg_task_ids.insert("bg-1".to_string()); },
        PendingTaskProcessState::StartedWithinGrace,
    )]
    #[case::agent_task_started_within_clock_grace(
        |s: &mut Session| { s.pending_agent_task_ids.insert("agent-task-1".to_string()); },
        PendingTaskProcessState::StartedWithinGrace,
    )]
    #[case::bash_task_started_after_record(
        |s: &mut Session| { s.pending_bg_task_ids.insert("bg-1".to_string()); },
        PendingTaskProcessState::StartedAfterRecord,
    )]
    #[case::agent_task_started_after_record(
        |s: &mut Session| { s.pending_agent_task_ids.insert("agent-task-1".to_string()); },
        PendingTaskProcessState::StartedAfterRecord,
    )]
    #[case::bash_task_start_time_unavailable(
        |s: &mut Session| { s.pending_bg_task_ids.insert("bg-1".to_string()); },
        PendingTaskProcessState::StartTimeUnavailable,
    )]
    #[case::agent_task_start_time_unavailable(
        |s: &mut Session| { s.pending_agent_task_ids.insert("agent-task-1".to_string()); },
        PendingTaskProcessState::StartTimeUnavailable,
    )]
    fn pending_tasks_are_cleared_only_for_stale_processes(
        test_dir: TestDir,
        #[case] populate: fn(&mut Session),
        #[case] process_state: PendingTaskProcessState,
    ) {
        let updated_at = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("task-pending", SessionStatus::Stopped, updated_at);
        populate(&mut session);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = match process_state {
            PendingTaskProcessState::Missing => FakeProbe::default(),
            PendingTaskProcessState::StartedBeforeRecord => {
                FakeProbe::with_pids(&[("task-pending", 4242)])
                    .with_process_start_times(&[(4242, updated_at - TimeDelta::minutes(1))])
            }
            PendingTaskProcessState::StartedAfterRecord => {
                FakeProbe::with_pids(&[("task-pending", 4242)])
                    .with_process_start_times(&[(4242, updated_at + TimeDelta::minutes(2))])
            }
            PendingTaskProcessState::StartedWithinGrace => {
                FakeProbe::with_pids(&[("task-pending", 4242)])
                    .with_process_start_times(&[(4242, updated_at + TimeDelta::seconds(30))])
            }
            PendingTaskProcessState::StartTimeUnavailable => {
                FakeProbe::with_pids(&[("task-pending", 4242)])
            }
        };
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(60),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        let reloaded = store::load_session_from(&test_dir.path, "task-pending")
            .expect("load")
            .expect("session exists");
        let should_clear = matches!(
            process_state,
            PendingTaskProcessState::Missing | PendingTaskProcessState::StartedAfterRecord
        );
        let process_is_live = process_state != PendingTaskProcessState::Missing;
        let expected_report = match process_state {
            PendingTaskProcessState::Missing => SweepReport {
                scanned: 1,
                paused: 1,
                signaled: 0,
                waiting: 0,
                active: 0,
            },
            PendingTaskProcessState::StartedAfterRecord => SweepReport {
                scanned: 1,
                paused: 0,
                signaled: 1,
                waiting: 0,
                active: 0,
            },
            PendingTaskProcessState::StartedBeforeRecord
            | PendingTaskProcessState::StartedWithinGrace
            | PendingTaskProcessState::StartTimeUnavailable => SweepReport {
                scanned: 1,
                paused: 0,
                signaled: 0,
                waiting: 0,
                active: 1,
            },
        };
        let mut expected_session = make_session("task-pending", SessionStatus::Stopped, updated_at);
        populate(&mut expected_session);
        if should_clear {
            expected_session.pending_bg_task_ids.clear();
            expected_session.pending_agent_task_ids.clear();
        }
        assert_eq!(
            (
                report,
                sender.calls.borrow().clone(),
                reloaded.status,
                reloaded.pending_bg_task_ids,
                reloaded.pending_agent_task_ids,
                reloaded.sweep_signaled,
            ),
            (
                expected_report,
                if process_state == PendingTaskProcessState::StartedAfterRecord {
                    vec![(4242, libc::SIGTERM)]
                } else {
                    Vec::new()
                },
                if process_is_live {
                    SessionStatus::Stopped
                } else {
                    SessionStatus::Paused
                },
                expected_session.pending_bg_task_ids,
                expected_session.pending_agent_task_ids,
                process_state == PendingTaskProcessState::StartedAfterRecord,
            )
        );
    }

    #[rstest]
    fn dry_run_does_not_signal_or_save(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-dry", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("sess-dry", 4242)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            true,
        )
        .expect("sweep");

        assert_eq!(report.signaled, 1);
        assert!(
            sender.calls.borrow().is_empty(),
            "dry-run must not send signals"
        );

        let reloaded = store::load_session_from(&test_dir.path, "sess-dry")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            reloaded.status,
            SessionStatus::Stopped,
            "dry-run must not update session status"
        );
    }

    #[rstest]
    fn dry_run_does_not_confirm_paused(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-dry-confirm", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            true,
        )
        .expect("sweep");

        assert_eq!(
            report,
            SweepReport {
                scanned: 1,
                paused: 1,
                signaled: 0,
                waiting: 0,
                active: 0,
            }
        );

        let reloaded = store::load_session_from(&test_dir.path, "sess-dry-confirm")
            .expect("load")
            .expect("session exists");
        assert_eq!(
            reloaded.status,
            SessionStatus::Stopped,
            "dry-run must not update session status"
        );
    }

    #[rstest]
    fn handles_mixed_directory(test_dir: TestDir) {
        let now = Utc::now();
        let old = now - TimeDelta::hours(1);

        let pausable = make_session("pausable", SessionStatus::Stopped, old);
        let running = make_session("running", SessionStatus::Running, now);
        let recent_stop = make_session("recent", SessionStatus::Stopped, now);
        let no_pid = make_session("no-pid", SessionStatus::Stopped, old);
        let ended = make_session("ended", SessionStatus::Ended, old);

        for s in [&pausable, &running, &recent_stop, &no_pid, &ended] {
            save_session_to(&test_dir.path, s).expect("save");
        }

        let sender = RecordingSender::default();
        // Only `pausable` has a resolvable pid; `no-pid` is deliberately
        // absent from the map to simulate a session whose process has
        // already exited.
        let probe = FakeProbe::with_pids(&[("pausable", 4242), ("running", 4243)]);
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(60),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        // Ended is filtered before counting; the remaining 4 break down into
        // one signaled (pid still resolves), one confirmed paused (no
        // resolvable pid), one waiting (not elapsed), one active.
        assert_eq!(
            report,
            SweepReport {
                scanned: 4,
                paused: 1,
                signaled: 1,
                waiting: 1,
                active: 1,
            }
        );
        assert_eq!(*sender.calls.borrow(), vec![(4242, libc::SIGTERM)]);
    }

    #[rstest]
    fn pause_pushes_tmux_status_for_pane(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("sess-tmux", SessionStatus::Stopped, old);
        session.tmux_info = Some(TmuxInfo {
            session_name: "main".to_string(),
            window_name: "claude".to_string(),
            window_index: 0,
            pane_id: "%42".to_string(),
            socket_path: None,
        });
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        // No resolvable pid -- this run confirms Paused and must sync tmux.
        let probe = FakeProbe::default();
        let syncer = RecordingTmuxStatusSyncer::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &syncer,
            false,
        )
        .expect("sweep");

        assert_eq!(report.paused, 1);
        assert_eq!(
            *syncer.calls.borrow(),
            vec![(
                Some("%42".to_string()),
                Some(SessionStatus::Paused),
                Some("sess-tmux".to_string()),
                test_dir.path.clone(),
            )],
        );
    }

    #[rstest]
    fn confirm_paused_keeps_a_newer_ended_session(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut stale_session = make_session("fixture-session", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &stale_session).expect("save stale session");
        let mut rewound_session = stale_session.clone();
        rewound_session.status = SessionStatus::Ended;
        rewound_session.updated_at = old + TimeDelta::seconds(1);
        save_session_to(&test_dir.path, &rewound_session).expect("save rewound session");
        let syncer = RecordingTmuxStatusSyncer::default();

        let result =
            confirm_paused(&test_dir.path, &mut stale_session, &syncer).expect("confirm pause");
        let current_session = store::load_session_from(&test_dir.path, "fixture-session")
            .expect("load session")
            .map(|session| serde_json::to_value(session).expect("serialize session"));
        let expected_session = serde_json::to_value(rewound_session).expect("serialize session");

        assert_eq!(
            (result, current_session, syncer.calls.borrow().clone()),
            (false, Some(expected_session), Vec::new()),
        );
    }

    #[rstest]
    fn signal_session_does_not_signal_a_newer_ended_session(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut stale_session = make_session("fixture-session", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &stale_session).expect("save stale session");
        let mut rewound_session = stale_session.clone();
        rewound_session.status = SessionStatus::Ended;
        rewound_session.updated_at = old + TimeDelta::seconds(1);
        save_session_to(&test_dir.path, &rewound_session).expect("save rewound session");
        let sender = RecordingSender::default();

        let result = signal_session(
            &test_dir.path,
            &mut stale_session,
            4242,
            &FakeProbe::default(),
            &sender,
        )
        .expect("signal stale session");
        let current_session = store::load_session_from(&test_dir.path, "fixture-session")
            .expect("load session")
            .map(|session| serde_json::to_value(session).expect("serialize session"));
        let expected_session = serde_json::to_value(rewound_session).expect("serialize session");

        assert_eq!(
            (result, current_session, sender.calls.borrow().clone()),
            (
                ShutdownOutcome::SessionChanged,
                Some(expected_session),
                Vec::new()
            ),
        );
    }

    #[rstest]
    fn repeating_a_shutdown_request_leaves_the_store_untouched(test_dir: TestDir) {
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("fixture-session", SessionStatus::Stopped, old);
        session.sweep_signaled = true;
        save_session_to(&test_dir.path, &session).expect("save session");
        let revision =
            store::session_store_revision_from(&test_dir.path).expect("read revision before");
        let sender = RecordingSender::default();

        sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &FakeProbe::with_pids(&[("fixture-session", 4242)]),
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep");

        assert_eq!(
            (
                sender.calls.borrow().clone(),
                store::session_store_revision_from(&test_dir.path).expect("read revision after"),
            ),
            (vec![(4242, libc::SIGTERM)], revision),
        );
    }

    #[rstest]
    fn signal_only_does_not_push_tmux_status(test_dir: TestDir) {
        // While sweep can still resolve a live pid, it must not update the
        // pane status -- only confirming Paused does that.
        let old = Utc::now() - TimeDelta::hours(1);
        let mut session = make_session("sess-tmux-signal", SessionStatus::Stopped, old);
        session.tmux_info = Some(TmuxInfo {
            session_name: "main".to_string(),
            window_name: "claude".to_string(),
            window_index: 0,
            pane_id: "%42".to_string(),
            socket_path: None,
        });
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        let probe = FakeProbe::with_pids(&[("sess-tmux-signal", 4242)]);
        let syncer = RecordingTmuxStatusSyncer::default();
        let report = sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &syncer,
            false,
        )
        .expect("sweep");

        assert_eq!(
            report,
            SweepReport {
                scanned: 1,
                paused: 0,
                signaled: 1,
                waiting: 0,
                active: 0,
            }
        );
        assert!(syncer.calls.borrow().is_empty());
    }

    #[rstest]
    fn pause_without_tmux_info_still_calls_syncer_with_none(test_dir: TestDir) {
        // Sessions without tmux_info (claude run outside tmux) must still go
        // through the confirm-paused flow; syncer receives pane_id=None.
        let old = Utc::now() - TimeDelta::hours(1);
        let session = make_session("sess-no-tmux", SessionStatus::Stopped, old);
        save_session_to(&test_dir.path, &session).expect("save");

        let sender = RecordingSender::default();
        // No resolvable pid -- this run confirms Paused.
        let probe = FakeProbe::default();
        let syncer = RecordingTmuxStatusSyncer::default();
        sweep_impl(
            &test_dir.path,
            Duration::from_secs(1),
            &sender,
            &probe,
            &syncer,
            false,
        )
        .expect("sweep");

        assert_eq!(
            *syncer.calls.borrow(),
            vec![(
                None,
                Some(SessionStatus::Paused),
                Some("sess-no-tmux".to_string()),
                test_dir.path.clone(),
            )],
        );
    }

    #[rstest]
    fn missing_sessions_dir_is_not_an_error(test_dir: TestDir) {
        let sender = RecordingSender::default();
        let probe = FakeProbe::default();
        let nonexistent = test_dir.path.join("does-not-exist");
        let report = sweep_impl(
            &nonexistent,
            Duration::from_secs(1),
            &sender,
            &probe,
            &RecordingTmuxStatusSyncer::default(),
            false,
        )
        .expect("sweep should succeed even if dir is missing");
        assert_eq!(report, SweepReport::default());
    }
}
