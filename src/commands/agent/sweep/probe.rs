use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};

use super::super::types::{
    Engine, Session, TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY, TmuxInfo,
};
use crate::commands::agent::bg_tasks;
use crate::infra::process::{ProcessSnapshot, ProcessStartInfo};
use crate::shared::active_session::{DraftObservation, DraftProbe, TmuxDraftProbe};

/// Runs `f` with a probe over the current process table and tmux panes.
pub(super) fn with_live_probe<R>(
    dry_run: bool,
    f: impl FnOnce(&TmuxSessionProbe<'_, TmuxDraftProbe>) -> Result<R>,
) -> Result<R> {
    let tasks_dir = bg_tasks::tasks_dir()?;
    let snapshot = ProcessSnapshot::capture_with_command_lines();
    f(&TmuxSessionProbe {
        snapshot: snapshot.as_ref(),
        drafts: TmuxDraftProbe::default(),
        pane_snapshots: RefCell::default(),
        remote_control_observations: RefCell::default(),
        tasks_dir,
        dry_run,
    })
}

/// Adds sweep-only process signaling and background-run checks to the shared
/// `DraftProbe`.
pub(crate) trait SessionProbe: DraftProbe {
    /// Returns the pid of the live process hosting `session` (per
    /// `session.engine`), using its tmux pane or matching resume command line.
    fn resolve_pid(&self, session: &Session) -> Result<Option<u32>>;

    /// Resolves every process that explicitly resumes `session`.
    fn resolve_pids_for_paused(&self, session: &Session) -> Result<Option<Vec<u32>>> {
        Ok(self.resolve_pid(session)?.map(|pid| vec![pid]))
    }

    /// Returns whether `pid` belongs to the tmux pane recorded for `session`.
    fn pid_is_in_session_pane(&self, _session: &Session, _pid: u32) -> bool {
        false
    }

    /// Returns when the resolved agent process started, when the OS exposes it.
    fn process_started_at(&self, _pid: u32) -> Option<DateTime<Utc>> {
        None
    }

    /// Returns a process start timestamp and PID-reuse token from one OS read.
    fn process_start_info(&self, _pid: u32) -> Option<ProcessStartInfo> {
        None
    }

    /// Revalidates the process identity immediately before signaling.
    fn process_start_info_matches(&self, pid: u32, expected_token: &str) -> bool {
        self.process_start_info(pid)
            .is_some_and(|info| info.token == expected_token)
    }

    /// A fresh negative result takes precedence over a snapshot that may retain a dead child.
    fn resolve_pid_for_pause(
        &self,
        session: &Session,
        draft_observation: &DraftObservation,
    ) -> Result<Option<u32>> {
        if draft_observation.codex_process_running == Some(false) && session.tmux_info.is_some() {
            return Ok(None);
        }
        self.resolve_pid(session)
    }

    /// Returns whether armyknife is tracking a detached background command
    /// for this session.
    fn has_pending_bg_run(&self, _session: &Session) -> bool {
        false
    }

    /// Returns whether a recent notification is waiting to be delivered.
    fn has_recent_undelivered_notification(&self, _session: &Session) -> Result<bool> {
        Ok(false)
    }

    /// Returns whether the agent process `pid` has a Claude Code Remote
    /// Control connection, which a pause would take offline.
    fn has_remote_control(&self, _session: &Session, _pid: u32) -> bool {
        false
    }
}

pub(super) struct TmuxSessionProbe<'a, A: DraftProbe> {
    snapshot: Option<&'a ProcessSnapshot>,
    drafts: A,
    pane_snapshots: RefCell<HashMap<Option<String>, PaneProcessSnapshot>>,
    remote_control_observations: RefCell<HashMap<u32, Result<bool, String>>>,
    tasks_dir: PathBuf,
    dry_run: bool,
}

type PaneProcessSnapshot =
    std::result::Result<HashMap<String, crate::infra::tmux::PaneProcessInfo>, String>;

/// Descendant walks are bounded to this many processes. A shell hosting
/// claude has at most a handful of children, so this is a safety cap rather
/// than an expected limit.
const MAX_DESCENDANT_NODES: usize = 64;

impl<A: DraftProbe> DraftProbe for TmuxSessionProbe<'_, A> {
    fn draft_observed_at(&self, session: &Session, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.drafts.draft_observed_at(session, now)
    }

    fn observe_draft(&self, session: &Session, now: DateTime<Utc>) -> DraftObservation {
        self.drafts
            .observe_draft_with_process_snapshot(session, now, self.snapshot)
    }
}

impl<A: DraftProbe> TmuxSessionProbe<'_, A> {
    fn pane_process_info(
        &self,
        tmux_info: &TmuxInfo,
    ) -> Result<Option<crate::infra::tmux::PaneProcessInfo>> {
        let socket_key = tmux_info.socket_path.clone();
        if !self.pane_snapshots.borrow().contains_key(&socket_key) {
            let snapshot = crate::infra::tmux::list_all_pane_process_info_for_socket(
                tmux_info.socket_path.as_deref(),
                TMUX_SESSION_OPTION,
                TMUX_SESSION_OPTION_LEGACY,
            )
            .map(|panes| {
                panes
                    .into_iter()
                    .map(|pane| (pane.pane_id.clone(), pane))
                    .collect()
            })
            .map_err(|error| format!("{error:#}"));
            self.pane_snapshots
                .borrow_mut()
                .insert(socket_key.clone(), snapshot);
        }

        let cache = self.pane_snapshots.borrow();
        match cache.get(&socket_key) {
            Some(Ok(panes)) => Ok(panes.get(&tmux_info.pane_id).cloned()),
            Some(Err(error)) => Err(anyhow::anyhow!(error.clone())),
            None => Err(anyhow::anyhow!(
                "Pane process snapshot cache was not populated"
            )),
        }
    }

    fn resume_pid_lookup(
        &self,
        session: &Session,
        snapshot: &ProcessSnapshot,
    ) -> Option<ResumePidLookup> {
        let pids =
            snapshot.find_resume_processes(session.engine.process_name(), &session.session_id);
        if pids.is_empty() {
            let pids = snapshot
                .find_forked_resume_processes(session.engine.process_name(), &session.session_id);
            return (!pids.is_empty()).then_some(ResumePidLookup::Forked(pids));
        }

        let mut mismatched_pid = None;
        for pid in pids {
            let current_session_id = (session.engine == Engine::Claude)
                .then(|| super::super::claude_registry::session_id_for_pid(pid))
                .flatten();
            if resume_pid_matches_session(
                session.engine,
                &session.session_id,
                current_session_id.as_deref(),
            ) {
                return Some(ResumePidLookup::Matched(pid));
            }
            tracing::info!(
                event = "agent.sweep.resume_pid_session_mismatch",
                session = %session.session_id,
                current_session = ?current_session_id,
                pid,
            );
            mismatched_pid = Some(pid);
        }
        mismatched_pid.map(|_| ResumePidLookup::SessionMismatch)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ResumePidLookup {
    Matched(u32),
    Forked(Vec<u32>),
    SessionMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ResumePidAction {
    UseResumePid(u32),
    LookupPane(Vec<u32>),
    Reject,
}

fn resume_pid_action(lookup: Option<ResumePidLookup>) -> ResumePidAction {
    match lookup {
        Some(ResumePidLookup::Matched(pid)) => ResumePidAction::UseResumePid(pid),
        Some(ResumePidLookup::SessionMismatch) => ResumePidAction::Reject,
        Some(ResumePidLookup::Forked(pids)) => ResumePidAction::LookupPane(pids),
        None => ResumePidAction::LookupPane(Vec::new()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaneProcessIdentity {
    Confirmed,
    DifferentSession,
    Unknown,
}

fn pane_process_identity(
    engine: Engine,
    expected_session_id: &str,
    pane_session_id: Option<&str>,
    current_process_session_id: Option<&str>,
) -> PaneProcessIdentity {
    if engine != Engine::Claude {
        return match pane_session_id {
            Some(session_id) if session_id == expected_session_id => PaneProcessIdentity::Confirmed,
            Some(_) => PaneProcessIdentity::DifferentSession,
            None => PaneProcessIdentity::Unknown,
        };
    }

    match (pane_session_id, current_process_session_id) {
        (Some(pane), Some(process))
            if pane == expected_session_id && process == expected_session_id =>
        {
            PaneProcessIdentity::Confirmed
        }
        (Some(pane), Some(process))
            if process == expected_session_id && pane != expected_session_id =>
        {
            PaneProcessIdentity::Unknown
        }
        (Some(_), Some(process)) if process != expected_session_id => {
            PaneProcessIdentity::DifferentSession
        }
        _ => PaneProcessIdentity::Unknown,
    }
}

fn resume_pid_matches_session(engine: Engine, expected: &str, current: Option<&str>) -> bool {
    engine != Engine::Claude || current.is_none_or(|current| current == expected)
}

impl<A: DraftProbe> SessionProbe for TmuxSessionProbe<'_, A> {
    fn has_pending_bg_run(&self, session: &Session) -> bool {
        match bg_tasks::has_pending_in_with_cleanup(
            &self.tasks_dir,
            &session.session_id,
            !self.dry_run,
        ) {
            Ok(pending) => pending,
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.bg_run_registry_read_failed",
                    session = %session.session_id,
                    error = %error,
                );
                true
            }
        }
    }

    fn has_recent_undelivered_notification(&self, session: &Session) -> Result<bool> {
        super::undelivered_redelivery::has_recent_message(&session.session_id)
    }

    fn has_remote_control(&self, session: &Session, pid: u32) -> bool {
        if session.engine != Engine::Claude {
            return false;
        }

        let observation = self
            .remote_control_observations
            .borrow_mut()
            .remove(&pid)
            .unwrap_or_else(|| {
                super::super::claude_registry::has_remote_control(pid)
                    .map_err(|error| format!("{error:#}"))
            });
        match observation {
            Ok(connected) => connected,
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.remote_control_check_failed",
                    session = %session.session_id,
                    pid = pid,
                    error = %error,
                );
                true
            }
        }
    }

    fn resolve_pid(&self, session: &Session) -> Result<Option<u32>> {
        let snapshot = self
            .snapshot
            .context("Could not inspect running processes during agent sweep")?;
        let excluded_forked_pids =
            match resume_pid_action(self.resume_pid_lookup(session, snapshot)) {
                ResumePidAction::UseResumePid(pid) => return Ok(Some(pid)),
                ResumePidAction::Reject => return Ok(None),
                ResumePidAction::LookupPane(excluded_forked_pids) => excluded_forked_pids,
            };
        let forked_resume = !excluded_forked_pids.is_empty();
        let Some(tmux_info) = session.tmux_info.as_ref() else {
            return resolve_pid_without_tmux_info(session, forked_resume, || {
                super::super::claude_registry::running_pid(&session.session_id)
            });
        };
        let Some(pane_process) = self.pane_process_info(tmux_info)? else {
            return resolve_pid_without_recorded_pane(session, forked_resume, || {
                super::super::claude_registry::running_pid(&session.session_id)
            });
        };
        let Some(pids) = snapshot.find_self_and_descendants_by_command_excluding(
            pane_process.pane_pid,
            session.engine.process_name(),
            MAX_DESCENDANT_NODES,
            &excluded_forked_pids,
        ) else {
            return Err(anyhow::anyhow!(
                "Could not inspect all agent processes in the recorded pane"
            ));
        };
        if pids.is_empty() {
            return unresolved_pane_lookup(forked_resume, "no agent process was found in the pane");
        }

        let candidates = pids.into_iter().map(|pid| {
            let current_session_id = (session.engine == Engine::Claude)
                .then(|| super::super::claude_registry::session_id_for_live_pid(pid))
                .flatten();
            (pid, current_session_id)
        });
        resolve_pane_process_pid(
            session.engine,
            &session.session_id,
            &pane_process,
            candidates,
            forked_resume,
        )
    }

    fn resolve_pids_for_paused(&self, session: &Session) -> Result<Option<Vec<u32>>> {
        let snapshot = self
            .snapshot
            .context("Could not inspect running processes during agent sweep")?;
        let candidates =
            snapshot.find_resume_processes(session.engine.process_name(), &session.session_id);
        self.remote_control_observations.borrow_mut().clear();
        let mut pids = Vec::with_capacity(candidates.len());
        let mut rejected = false;
        for pid in candidates {
            let current_session_id = if session.engine == Engine::Claude {
                let observation = super::super::claude_registry::process_session_info_for_pid(pid);
                self.remote_control_observations
                    .borrow_mut()
                    .insert(pid, observation.remote_control);
                observation.session_id
            } else {
                None
            };
            if resume_pid_matches_session(
                session.engine,
                &session.session_id,
                current_session_id.as_deref(),
            ) {
                pids.push(pid);
            } else {
                tracing::info!(
                    event = "agent.sweep.resume_pid_session_mismatch",
                    session = %session.session_id,
                    current_session = ?current_session_id,
                    pid,
                );
                rejected = true;
            }
        }

        resolve_paused_pids_after_resume_lookup(session, pids, rejected, || {
            super::super::claude_registry::running_pid(&session.session_id)
        })
    }

    fn pid_is_in_session_pane(&self, session: &Session, pid: u32) -> bool {
        let Some(tmux_info) = session.tmux_info.as_ref() else {
            return false;
        };
        let Some(snapshot) = self.snapshot else {
            return false;
        };
        let pane_process = match self.pane_process_info(tmux_info) {
            Ok(Some(pane_process)) => pane_process,
            Ok(None) => return false,
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.pane_query_failed",
                    session = %session.session_id,
                    error = %error,
                );
                return false;
            }
        };

        snapshot.ancestors(pid).contains(&pane_process.pane_pid)
    }

    fn process_started_at(&self, pid: u32) -> Option<DateTime<Utc>> {
        crate::infra::process::process_started_at(pid)
    }

    fn process_start_info(&self, pid: u32) -> Option<ProcessStartInfo> {
        crate::infra::process::process_start_info(pid)
    }
}

fn resolve_pane_process_pid(
    engine: Engine,
    expected_session_id: &str,
    pane_process: &crate::infra::tmux::PaneProcessInfo,
    candidates: impl IntoIterator<Item = (u32, Option<String>)>,
    forked_resume: bool,
) -> Result<Option<u32>> {
    let mut unknown_identity = None;
    for (pid, current_session_id) in candidates {
        match pane_process_identity(
            engine,
            expected_session_id,
            pane_process.session_id.as_deref(),
            current_session_id.as_deref(),
        ) {
            PaneProcessIdentity::Confirmed => return Ok(Some(pid)),
            PaneProcessIdentity::DifferentSession => {}
            PaneProcessIdentity::Unknown => {
                unknown_identity.get_or_insert((pid, current_session_id));
            }
        }
    }

    if let Some((pid, current_session_id)) = unknown_identity {
        if forked_resume {
            tracing::info!(
                event = "agent.sweep.forked_resume_pane_identity_unconfirmed",
                session = %expected_session_id,
                pane_session = ?pane_process.session_id,
                current_session = ?current_session_id,
                pid,
            );
        }
        return Err(anyhow::anyhow!(
            "Could not confirm that an agent process in the recorded pane belongs to the session"
        ));
    }

    Ok(None)
}

fn unresolved_pane_lookup<T>(forked_resume: bool, reason: &str) -> Result<Option<T>> {
    if forked_resume {
        Err(anyhow::anyhow!(
            "Could not resolve a forked resume safely: {reason}"
        ))
    } else {
        Ok(None)
    }
}

fn no_tmux_pid_resolution<T>(sweep_signaled: bool, forked_resume: bool) -> Result<Option<T>> {
    if sweep_signaled && !forked_resume {
        Ok(None)
    } else {
        Err(anyhow::anyhow!(
            "Could not resolve an agent process without a tmux pane or matching resume command"
        ))
    }
}

fn resolve_pid_without_tmux_info(
    session: &Session,
    forked_resume: bool,
    registered_pid: impl FnOnce() -> Result<Option<u32>>,
) -> Result<Option<u32>> {
    if forked_resume {
        return no_tmux_pid_resolution(session.sweep_signaled, true);
    }
    if session.engine == Engine::Claude
        && let Some(pid) = registered_pid()?
    {
        return Ok(Some(pid));
    }
    no_tmux_pid_resolution(session.sweep_signaled, false)
}

fn resolve_pid_without_recorded_pane(
    session: &Session,
    forked_resume: bool,
    registered_pid: impl FnOnce() -> Result<Option<u32>>,
) -> Result<Option<u32>> {
    if session.engine == Engine::Claude
        && let Some(pid) = registered_pid()?
    {
        return Ok(Some(pid));
    }
    unresolved_pane_lookup(
        forked_resume,
        "the recorded tmux pane and a matching resume process were not found",
    )
}

fn resolve_paused_pids_after_resume_lookup(
    session: &Session,
    mut pids: Vec<u32>,
    rejected: bool,
    registered_pid: impl FnOnce() -> Result<Option<u32>>,
) -> Result<Option<Vec<u32>>> {
    if pids.is_empty() && session.engine == Engine::Claude {
        if let Some(pid) = registered_pid()? {
            pids.push(pid);
        } else if rejected || session.tmux_info.is_none() {
            return Ok(None);
        }
    } else if rejected && pids.is_empty() {
        return Ok(None);
    } else if pids.is_empty() && session.tmux_info.is_none() && !session.sweep_signaled {
        return Ok(None);
    }
    Ok(Some(pids))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::tmux::PaneProcessInfo;
    use rstest::rstest;

    #[rstest]
    #[case::claude_registry_matches(Engine::Claude, "session-alpha", Some("session-alpha"), true)]
    #[case::claude_registry_changed(Engine::Claude, "session-alpha", Some("session-beta"), false)]
    #[case::claude_registry_missing(Engine::Claude, "session-alpha", None, true)]
    #[case::codex_identity_unavailable(Engine::Codex, "session-alpha", None, true)]
    fn checks_resume_pid_session_identity(
        #[case] engine: Engine,
        #[case] expected: &str,
        #[case] current: Option<&str>,
        #[case] expected_match: bool,
    ) {
        assert_eq!(
            resume_pid_matches_session(engine, expected, current),
            expected_match,
        );
    }

    #[rstest]
    #[case::matched_resume_uses_resume_pid(
        Some(ResumePidLookup::Matched(4242)),
        ResumePidAction::UseResumePid(4242)
    )]
    #[case::forked_resume_uses_pane_lookup(
        Some(ResumePidLookup::Forked(vec![4242, 4343])),
        ResumePidAction::LookupPane(vec![4242, 4343])
    )]
    #[case::session_mismatch_rejects_pane_lookup(
        Some(ResumePidLookup::SessionMismatch),
        ResumePidAction::Reject
    )]
    #[case::no_resume_uses_pane_lookup(None, ResumePidAction::LookupPane(Vec::new()))]
    fn routes_resume_lookup_outcomes(
        #[case] lookup: Option<ResumePidLookup>,
        #[case] expected: ResumePidAction,
    ) {
        assert_eq!(resume_pid_action(lookup), expected);
    }

    #[rstest]
    #[case::claude_matches_both_identities(
        Engine::Claude,
        Some("session-cedar"),
        Some("session-cedar"),
        PaneProcessIdentity::Confirmed
    )]
    #[case::claude_pane_matches_different_process_session(
        Engine::Claude,
        Some("session-cedar"),
        Some("session-maple"),
        PaneProcessIdentity::DifferentSession
    )]
    #[case::claude_process_matches_different_pane_session(
        Engine::Claude,
        Some("session-maple"),
        Some("session-cedar"),
        PaneProcessIdentity::Unknown
    )]
    #[case::claude_both_identities_match_another_session(
        Engine::Claude,
        Some("session-maple"),
        Some("session-maple"),
        PaneProcessIdentity::DifferentSession
    )]
    #[case::claude_process_identity_unavailable(
        Engine::Claude,
        Some("session-cedar"),
        None,
        PaneProcessIdentity::Unknown
    )]
    #[case::pane_identity_unavailable(
        Engine::Claude,
        None,
        Some("session-cedar"),
        PaneProcessIdentity::Unknown
    )]
    #[case::codex_uses_recorded_pane_identity(
        Engine::Codex,
        Some("session-cedar"),
        None,
        PaneProcessIdentity::Confirmed
    )]
    fn resolves_pane_process_identity(
        #[case] engine: Engine,
        #[case] pane_session_id: Option<&str>,
        #[case] current_process_session_id: Option<&str>,
        #[case] expected: PaneProcessIdentity,
    ) {
        assert_eq!(
            pane_process_identity(
                engine,
                "session-cedar",
                pane_session_id,
                current_process_session_id,
            ),
            expected,
        );
    }

    #[rstest]
    #[case::confirmed_claude_descendant(
        Engine::Claude,
        Some("session-a"),
        vec![(4242, Some("session-a".to_string()))],
        Ok(Some(4242)),
    )]
    #[case::different_claude_session(
        Engine::Claude,
        Some("session-b"),
        vec![(4242, Some("session-b".to_string()))],
        Ok(None),
    )]
    #[case::confirmed_codex_pane(
        Engine::Codex,
        Some("session-a"),
        vec![(4242, None)],
        Ok(Some(4242)),
    )]
    fn resolves_pane_candidates(
        #[case] engine: Engine,
        #[case] pane_session_id: Option<&str>,
        #[case] candidates: Vec<(u32, Option<String>)>,
        #[case] expected: Result<Option<u32>, String>,
    ) {
        let pane = PaneProcessInfo {
            pane_id: "%1".to_string(),
            pane_pid: 100,
            session_id: pane_session_id.map(str::to_string),
        };

        assert_eq!(
            resolve_pane_process_pid(engine, "session-a", &pane, candidates, false)
                .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    fn rejects_pane_candidates_with_unknown_claude_identity() {
        let pane = PaneProcessInfo {
            pane_id: "%1".to_string(),
            pane_pid: 100,
            session_id: Some("session-a".to_string()),
        };

        assert_eq!(
            resolve_pane_process_pid(
                Engine::Claude,
                "session-a",
                &pane,
                [(4242, None)],
                false,
            )
            .map_err(|error| error.to_string()),
            Err("Could not confirm that an agent process in the recorded pane belongs to the session".to_string()),
        );
    }

    #[rstest]
    #[case::no_shutdown_request(false, false, Err("Could not resolve an agent process without a tmux pane or matching resume command".to_string()))]
    #[case::shutdown_request_confirms_no_process(true, false, Ok(None))]
    #[case::forked_resume_remains_unresolved(true, true, Err("Could not resolve an agent process without a tmux pane or matching resume command".to_string()))]
    fn does_not_confirm_exit_without_tmux_identity(
        #[case] sweep_signaled: bool,
        #[case] forked_resume: bool,
        #[case] expected: Result<Option<u32>, String>,
    ) {
        assert_eq!(
            no_tmux_pid_resolution(sweep_signaled, forked_resume)
                .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    #[case::registry_finds_claude(false, Ok(Some(4242)), Ok(Some(4242)))]
    #[case::registry_has_no_process(false, Ok(None), Err("Could not resolve an agent process without a tmux pane or matching resume command".to_string()))]
    #[case::shutdown_request_confirms_no_process(true, Ok(None), Ok(None))]
    #[case::registry_read_failed_after_shutdown_request(true, Err("registry unavailable"), Err("registry unavailable".to_string()))]
    fn resolves_a_stopped_claude_without_tmux_info_from_the_registry(
        #[case] sweep_signaled: bool,
        #[case] registered_pid: Result<Option<u32>, &'static str>,
        #[case] expected: Result<Option<u32>, String>,
    ) {
        let mut session = crate::commands::agent::test_support::deferred_stop_delegate();
        session.engine = Engine::Claude;
        session.tmux_info = None;
        session.sweep_signaled = sweep_signaled;

        assert_eq!(
            resolve_pid_without_tmux_info(&session, false, || {
                registered_pid.map_err(anyhow::Error::msg)
            })
            .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    #[case::registry_finds_claude(false, Ok(Some(4242)), Ok(Some(4242)))]
    #[case::missing_pane_confirms_absence(false, Ok(None), Ok(None))]
    #[case::registry_read_failed(false, Err("registry unavailable"), Err("registry unavailable".to_string()))]
    #[case::forked_resume_stays_unresolved(true, Ok(None), Err("Could not resolve a forked resume safely: the recorded tmux pane and a matching resume process were not found".to_string()))]
    fn resolves_a_missing_recorded_pane_after_checking_claude_registry(
        #[case] forked_resume: bool,
        #[case] registered_pid: Result<Option<u32>, &'static str>,
        #[case] expected: Result<Option<u32>, String>,
    ) {
        let mut session = crate::commands::agent::test_support::deferred_stop_delegate();
        session.engine = Engine::Claude;
        session.tmux_info = Some(TmuxInfo {
            session_name: "fixture".to_string(),
            window_name: "fixture".to_string(),
            window_index: 0,
            pane_id: "%1".to_string(),
            socket_path: None,
        });

        assert_eq!(
            resolve_pid_without_recorded_pane(&session, forked_resume, || {
                registered_pid.map_err(anyhow::Error::msg)
            })
            .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    #[case::registry_finds_claude(Ok(Some(4242)), Ok(Some(vec![4242])))]
    #[case::registry_confirms_no_live_process(Ok(None), Ok(Some(vec![])))]
    #[case::registry_read_failed(Err("registry unavailable"), Err("registry unavailable".to_string()))]
    fn resolves_paused_claude_without_resume_arguments_from_the_registry(
        #[case] registered_pid: Result<Option<u32>, &'static str>,
        #[case] expected: Result<Option<Vec<u32>>, String>,
    ) {
        let mut session = crate::commands::agent::test_support::deferred_stop_delegate();
        session.engine = Engine::Claude;

        assert_eq!(
            resolve_paused_pids_after_resume_lookup(&session, Vec::new(), false, || {
                registered_pid.map_err(anyhow::Error::msg)
            })
            .map_err(|error| error.to_string()),
            expected,
        );
    }

    #[rstest]
    #[case::forked_lookup_stays_unresolved(
        true,
        Err("Could not resolve a forked resume safely: no agent process was found in the pane".to_string())
    )]
    #[case::ordinary_missing_process_is_confirmed_missing(false, Ok(None))]
    fn keeps_forked_pane_lookup_unresolved(
        #[case] forked_resume: bool,
        #[case] expected: Result<Option<u32>, String>,
    ) {
        assert_eq!(
            unresolved_pane_lookup::<u32>(forked_resume, "no agent process was found in the pane")
                .map_err(|error| error.to_string()),
            expected,
        );
    }
}
