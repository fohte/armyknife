//! Shared "is this agent session still active?" predicate.
//!
//! `agent sweep` uses this to decide whether to pause a Stopped session;
//! `agent clean` uses it to protect worktrees that still host live sessions
//! from being deleted. Keeping the definition in one place ensures the two
//! features cannot drift apart.
//!
//! A session is **active** unless `auto_pause::decide_pause_with_effective`
//! says it should be paused right now -- i.e. anything that is NOT a
//! clean `PauseDecision::Pause` (composer draft, pending bg task, non-Stopped
//! status) counts as active.

use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, Utc};

use crate::commands::agent::auto_pause::{PauseDecision, decide_pause_with_effective};
use crate::commands::agent::pane;
use crate::commands::agent::types::{Engine, Session, SessionStatus};
use crate::infra::process::ProcessSnapshot;

/// Source of the observation time for a session with an unsent composer draft.
///
/// Pulled out as a trait so tests can inject deterministic timestamps
/// instead of poking real tmux panes.
pub trait DraftProbe {
    fn draft_observed_at(&self, session: &Session, now: DateTime<Utc>) -> Option<DateTime<Utc>>;

    fn observe_draft(&self, session: &Session, now: DateTime<Utc>) -> DraftObservation {
        DraftObservation {
            observed_at: self.draft_observed_at(session, now),
            ..DraftObservation::default()
        }
    }

    fn observe_draft_with_process_snapshot(
        &self,
        session: &Session,
        now: DateTime<Utc>,
        _process_snapshot: Option<&ProcessSnapshot>,
    ) -> DraftObservation {
        self.observe_draft(session, now)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct DraftObservation {
    pub observed_at: Option<DateTime<Utc>>,
    /// Fresh liveness for a composer draft, when checked for Codex.
    pub codex_process_running: Option<bool>,
}

/// Probe that reports no observed composer draft. Useful when tmux is not
/// available or when the caller does not want composer state to influence the
/// decision (e.g., a non-interactive sweep over disk only).
pub struct NoDraftProbe;

impl DraftProbe for NoDraftProbe {
    fn draft_observed_at(&self, _: &Session, _: DateTime<Utc>) -> Option<DateTime<Utc>> {
        None
    }
}

/// Production probe that checks whether the live composer contains a draft.
/// A Codex composer is ignored when its process is known to have left the pane.
pub struct TmuxDraftProbe {
    runtime: Box<dyn TmuxDraftRuntime>,
}

trait TmuxDraftRuntime {
    fn codex_process_is_running(
        &self,
        socket_path: Option<&str>,
        pane_id: &str,
        process_snapshot: Option<&ProcessSnapshot>,
    ) -> Option<bool>;

    fn pane_has_draft(
        &self,
        socket_path: Option<&str>,
        pane_id: &str,
        engine: Engine,
    ) -> Option<bool>;
}

struct LiveTmuxDraftRuntime;

impl TmuxDraftRuntime for LiveTmuxDraftRuntime {
    fn codex_process_is_running(
        &self,
        socket_path: Option<&str>,
        pane_id: &str,
        process_snapshot: Option<&ProcessSnapshot>,
    ) -> Option<bool> {
        let pane_pid = crate::infra::tmux::get_pane_pid_for_socket(socket_path, pane_id).ok()??;
        let owned_snapshot;
        let snapshot = match process_snapshot {
            Some(snapshot) => snapshot,
            None => {
                owned_snapshot = ProcessSnapshot::capture()?;
                &owned_snapshot
            }
        };
        Some(pane::process::pane_has_live_agent_process(
            pane_pid,
            Engine::Codex,
            Some(snapshot),
        ))
    }

    fn pane_has_draft(
        &self,
        socket_path: Option<&str>,
        pane_id: &str,
        engine: Engine,
    ) -> Option<bool> {
        pane::input::pane_has_draft_for_socket(socket_path, pane_id, engine)
    }
}

impl Default for TmuxDraftProbe {
    fn default() -> Self {
        Self {
            runtime: Box::new(LiveTmuxDraftRuntime),
        }
    }
}

impl TmuxDraftProbe {
    #[cfg(test)]
    fn with_runtime(runtime: impl TmuxDraftRuntime + 'static) -> Self {
        Self {
            runtime: Box::new(runtime),
        }
    }
}

impl DraftProbe for TmuxDraftProbe {
    fn draft_observed_at(&self, session: &Session, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.observe_draft(session, now).observed_at
    }

    fn observe_draft(&self, session: &Session, now: DateTime<Utc>) -> DraftObservation {
        self.observe_draft_with_process_snapshot(session, now, None)
    }

    fn observe_draft_with_process_snapshot(
        &self,
        session: &Session,
        now: DateTime<Utc>,
        process_snapshot: Option<&ProcessSnapshot>,
    ) -> DraftObservation {
        let Some(tmux_info) = session.tmux_info.as_ref() else {
            return DraftObservation::default();
        };
        let socket_path = tmux_info.socket_path.as_deref();
        let pane_id = &tmux_info.pane_id;
        let composer_has_draft = self
            .runtime
            .pane_has_draft(socket_path, pane_id, session.engine);
        let codex_process_running =
            if session.engine == Engine::Codex && composer_has_draft == Some(true) {
                self.runtime
                    .codex_process_is_running(socket_path, pane_id, process_snapshot)
            } else {
                None
            };
        let observed_at = match composer_has_draft {
            Some(true) if codex_process_running == Some(false) => None,
            Some(true) => {
                tracing::debug!(
                    event = "agent.composer.draft_protected",
                    session = %session.session_id,
                    engine = session.engine.process_name(),
                );
                Some(now)
            }
            Some(false) => None,
            None => {
                tracing::debug!(
                    event = "agent.composer.unrecognized",
                    session = %session.session_id,
                    engine = session.engine.process_name(),
                );
                None
            }
        };
        DraftObservation {
            observed_at,
            codex_process_running,
        }
    }
}

/// Returns the later of `session.updated_at` and the time a composer draft
/// was observed. Falls back to `session.updated_at` when no draft is known.
pub fn effective_updated_at<P: DraftProbe>(
    session: &Session,
    probe: &P,
    now: DateTime<Utc>,
) -> DateTime<Utc> {
    effective_updated_at_from_observation(session, &probe.observe_draft(session, now))
}

pub(crate) fn effective_updated_at_from_observation(
    session: &Session,
    observation: &DraftObservation,
) -> DateTime<Utc> {
    match observation.observed_at {
        Some(activity_at) if activity_at > session.updated_at => activity_at,
        _ => session.updated_at,
    }
}

/// Whether a session is still "active" by the auto-pause definition.
///
/// Active means: NOT in a state where sweep would pause it. Ended sessions
/// are never active. Paused sessions stay paused -- they don't currently
/// host a live agent process, so treat them as inactive for the purposes
/// of worktree protection.
pub fn is_session_active<P: DraftProbe>(
    session: &Session,
    probe: &P,
    now: DateTime<Utc>,
    timeout: Duration,
) -> bool {
    if matches!(session.status, SessionStatus::Ended | SessionStatus::Paused) {
        return false;
    }
    let effective = effective_updated_at(session, probe, now);
    !matches!(
        decide_pause_with_effective(session, now, timeout, effective),
        PauseDecision::Pause
    )
}

/// Whether any session in `sessions` is active and lives inside
/// `worktree_path` (i.e. its cwd is the worktree or a descendant).
pub fn contains_active_session<P: DraftProbe>(
    worktree_path: &Path,
    sessions: &[Session],
    probe: &P,
    now: DateTime<Utc>,
    timeout: Duration,
) -> bool {
    // Canonicalize both sides: on macOS `/tmp` and `/var` are symlinks to
    // `/private/tmp` and `/private/var`, so a session whose cwd was captured
    // pre-resolution would not match a worktree path read from git which
    // resolves them. Fall back to the raw path on failure so a missing
    // directory just behaves like the previous prefix check.
    let canonical_worktree = worktree_path
        .canonicalize()
        .unwrap_or_else(|_| worktree_path.to_path_buf());
    sessions
        .iter()
        .filter(|s| {
            let canonical_cwd = s.cwd.canonicalize().unwrap_or_else(|_| s.cwd.clone());
            canonical_cwd.starts_with(&canonical_worktree)
        })
        .any(|s| is_session_active(s, probe, now, timeout))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{BTreeSet, HashSet};
    use std::path::PathBuf;
    use std::rc::Rc;

    use chrono::TimeDelta;
    use rstest::{fixture, rstest};

    use super::*;
    use crate::commands::agent::types::TmuxInfo;

    #[derive(Default)]
    pub(crate) struct FakeDraftProbe {
        drafts: RefCell<HashSet<String>>,
    }

    impl FakeDraftProbe {
        pub(crate) fn with_drafts(session_ids: &[&str]) -> Self {
            let p = Self::default();
            for session_id in session_ids {
                p.drafts.borrow_mut().insert((*session_id).to_string());
            }
            p
        }
    }

    impl DraftProbe for FakeDraftProbe {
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
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct TmuxDraftProbeCalls {
        process_checks: Vec<(Option<String>, String)>,
        composer_checks: Vec<(Option<String>, String, Engine)>,
    }

    struct FakeTmuxDraftRuntime {
        process_is_running: Option<bool>,
        composer_has_draft: Option<bool>,
        calls: Rc<RefCell<TmuxDraftProbeCalls>>,
    }

    impl TmuxDraftRuntime for FakeTmuxDraftRuntime {
        fn codex_process_is_running(
            &self,
            socket_path: Option<&str>,
            pane_id: &str,
            _process_snapshot: Option<&ProcessSnapshot>,
        ) -> Option<bool> {
            self.calls
                .borrow_mut()
                .process_checks
                .push((socket_path.map(str::to_string), pane_id.to_string()));
            self.process_is_running
        }

        fn pane_has_draft(
            &self,
            socket_path: Option<&str>,
            pane_id: &str,
            engine: Engine,
        ) -> Option<bool> {
            self.calls.borrow_mut().composer_checks.push((
                socket_path.map(str::to_string),
                pane_id.to_string(),
                engine,
            ));
            self.composer_has_draft
        }
    }

    fn tmux_draft_probe(
        process_is_running: Option<bool>,
        composer_has_draft: Option<bool>,
    ) -> (TmuxDraftProbe, Rc<RefCell<TmuxDraftProbeCalls>>) {
        let calls = Rc::default();
        (
            TmuxDraftProbe::with_runtime(FakeTmuxDraftRuntime {
                process_is_running,
                composer_has_draft,
                calls: Rc::clone(&calls),
            }),
            calls,
        )
    }

    fn make_session(id: &str, status: SessionStatus, updated_at: DateTime<Utc>) -> Session {
        make_session_at(id, status, updated_at, PathBuf::from("/tmp/wt"))
    }

    fn make_session_at(
        id: &str,
        status: SessionStatus,
        updated_at: DateTime<Utc>,
        cwd: PathBuf,
    ) -> Session {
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
            cwd,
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

    #[fixture]
    fn stopped_codex_session() -> Session {
        let now = Utc::now();
        let mut session = make_session("s", SessionStatus::Stopped, now);
        session.engine = Engine::Codex;
        session.tmux_info = Some(TmuxInfo {
            session_name: "main".to_string(),
            window_name: "editor".to_string(),
            window_index: 0,
            pane_id: "%23".to_string(),
            socket_path: None,
        });
        session
    }

    #[test]
    fn tmux_draft_probe_uses_session_socket() {
        let now = Utc::now();
        let mut session = make_session("s", SessionStatus::Stopped, now);
        session.tmux_info = Some(TmuxInfo {
            session_name: "main".to_string(),
            window_name: "editor".to_string(),
            window_index: 0,
            pane_id: "%23".to_string(),
            socket_path: Some("/tmp/armyknife-test/server.sock".to_string()),
        });
        let (probe, calls) = tmux_draft_probe(None, Some(true));
        let observed_at = probe.draft_observed_at(&session, now);

        assert_eq!(
            (observed_at, calls.borrow().clone()),
            (
                Some(now),
                TmuxDraftProbeCalls {
                    process_checks: Vec::new(),
                    composer_checks: vec![(
                        Some("/tmp/armyknife-test/server.sock".to_string()),
                        "%23".to_string(),
                        Engine::Claude,
                    )],
                },
            )
        );
    }

    #[rstest]
    #[case::process_exited(
        Some(false),
        Some(true),
        false,
        Some(false),
        vec![(None, "%23".to_string())],
        vec![(None, "%23".to_string(), Engine::Codex)]
    )]
    #[case::process_running(
        Some(true),
        Some(true),
        true,
        Some(true),
        vec![(None, "%23".to_string())],
        vec![(None, "%23".to_string(), Engine::Codex)]
    )]
    #[case::process_state_unknown(
        None,
        Some(true),
        true,
        None,
        vec![(None, "%23".to_string())],
        vec![(None, "%23".to_string(), Engine::Codex)]
    )]
    #[case::composer_has_no_draft(
        Some(false),
        Some(false),
        false,
        None,
        Vec::new(),
        vec![(None, "%23".to_string(), Engine::Codex)]
    )]
    #[case::composer_state_unknown(
        Some(false),
        None,
        false,
        None,
        Vec::new(),
        vec![(None, "%23".to_string(), Engine::Codex)]
    )]
    fn codex_composer_protection_checks_process_only_for_drafts(
        stopped_codex_session: Session,
        #[case] process_is_running: Option<bool>,
        #[case] composer_has_draft: Option<bool>,
        #[case] expected_protected: bool,
        #[case] expected_codex_process_running: Option<bool>,
        #[case] expected_process_checks: Vec<(Option<String>, String)>,
        #[case] expected_composer_checks: Vec<(Option<String>, String, Engine)>,
    ) {
        let now = stopped_codex_session.updated_at;
        let (probe, calls) = tmux_draft_probe(process_is_running, composer_has_draft);
        let observation = probe.observe_draft(&stopped_codex_session, now);

        assert_eq!(
            (observation, calls.borrow().clone()),
            (
                DraftObservation {
                    observed_at: expected_protected.then_some(now),
                    codex_process_running: expected_codex_process_running,
                },
                TmuxDraftProbeCalls {
                    process_checks: expected_process_checks,
                    composer_checks: expected_composer_checks,
                },
            )
        );
    }

    #[rstest]
    #[case::running(SessionStatus::Running, true)]
    #[case::waiting(SessionStatus::WaitingInput, true)]
    #[case::stopped_recent(SessionStatus::Stopped, true)]
    fn active_when_status_or_recent(#[case] status: SessionStatus, #[case] expected: bool) {
        let now = Utc::now();
        let session = make_session("s", status, now);
        let probe = NoDraftProbe;
        assert_eq!(
            is_session_active(&session, &probe, now, Duration::from_secs(60)),
            expected
        );
    }

    #[rstest]
    #[case::paused(SessionStatus::Paused)]
    #[case::ended(SessionStatus::Ended)]
    fn paused_and_ended_are_not_active(#[case] status: SessionStatus) {
        let now = Utc::now();
        let session = make_session("s", status, now - TimeDelta::hours(1));
        let probe = NoDraftProbe;
        assert!(!is_session_active(
            &session,
            &probe,
            now,
            Duration::from_secs(60)
        ));
    }

    #[rstest]
    fn stopped_past_timeout_is_inactive() {
        let now = Utc::now();
        let session = make_session("s", SessionStatus::Stopped, now - TimeDelta::hours(1));
        let probe = NoDraftProbe;
        assert!(!is_session_active(
            &session,
            &probe,
            now,
            Duration::from_secs(60)
        ));
    }

    #[rstest]
    fn stopped_with_pending_bg_task_is_active() {
        let now = Utc::now();
        let mut session = make_session("s", SessionStatus::Stopped, now - TimeDelta::hours(1));
        session.pending_bg_task_ids.insert("bg".to_string());
        let probe = NoDraftProbe;
        assert!(is_session_active(
            &session,
            &probe,
            now,
            Duration::from_secs(60)
        ));
    }

    #[rstest]
    fn recent_draft_observation_keeps_stopped_active() {
        let now = Utc::now();
        let session = make_session("s", SessionStatus::Stopped, now - TimeDelta::hours(1));
        let probe = FakeDraftProbe::with_drafts(&["s"]);
        assert!(is_session_active(
            &session,
            &probe,
            now,
            Duration::from_secs(60)
        ));
    }

    #[rstest]
    fn contains_active_session_matches_by_cwd_prefix() {
        let now = Utc::now();
        let wt = PathBuf::from("/tmp/wt-a");

        // Active session inside the worktree.
        let s_active = make_session_at("a", SessionStatus::Running, now, wt.join("src"));
        // Active session in a different worktree -- must not match.
        let s_other = make_session_at("b", SessionStatus::Running, now, PathBuf::from("/tmp/wt-b"));
        // Inactive session inside the worktree -- must not block deletion.
        let s_ended = make_session_at("c", SessionStatus::Ended, now, wt.clone());

        let probe = NoDraftProbe;
        let timeout = Duration::from_secs(60);

        assert!(contains_active_session(
            &wt,
            &[s_active.clone(), s_other.clone(), s_ended.clone()],
            &probe,
            now,
            timeout
        ));
        assert!(!contains_active_session(
            &wt,
            &[s_other, s_ended],
            &probe,
            now,
            timeout
        ));
    }
}
