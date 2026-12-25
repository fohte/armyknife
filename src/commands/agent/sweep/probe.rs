use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};

use super::super::types::{
    Engine, Session, TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY, TmuxInfo,
};
use super::leftover_processes::{first_known_session, serving_crit_pids};
use crate::commands::agent::bg_tasks;
use crate::commands::agent::crit::daemon_registry::crit_sessions_dir;
use crate::commands::agent::store;
use crate::infra::process::{ProcessSnapshot, ProcessStartInfo};
use crate::shared::active_session::{DraftObservation, DraftProbe, TmuxDraftProbe};

mod resolution;
pub(super) mod used_server;

use resolution::{
    ResumePidAction, ResumePidLookup, resolve_pane_process_pid,
    resolve_paused_pids_after_resume_lookup, resolve_pid_without_pane_agent,
    resolve_pid_without_tmux_info, resolve_rejected_resume, resume_pid_action,
    resume_pid_matches_session,
};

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
        claude_registry_pids: RefCell::default(),
        remote_control_observations: RefCell::default(),
        process_owners: RefCell::default(),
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

    /// Returns whether something outside the session, whose agent process is
    /// `pid`, is connected to a TCP server that the session runs.
    fn has_used_server(&self, _sessions_dir: &Path, _session: &Session, _pid: u32) -> Result<bool> {
        Ok(false)
    }
}

pub(super) struct TmuxSessionProbe<'a, A: DraftProbe> {
    snapshot: Option<&'a ProcessSnapshot>,
    drafts: A,
    pane_snapshots: RefCell<HashMap<Option<String>, PaneProcessSnapshot>>,
    claude_registry_pids: RefCell<Option<std::result::Result<HashMap<String, u32>, String>>>,
    remote_control_observations: RefCell<HashMap<u32, Result<bool, String>>>,
    /// The session each process was started in, read once per pass.
    process_owners: RefCell<Option<HashMap<u32, String>>>,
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
    fn registered_claude_pid(&self, session_id: &str) -> Result<Option<u32>> {
        if self.claude_registry_pids.borrow().is_none() {
            let pids =
                super::super::claude_registry::running_pids().map_err(|error| format!("{error:#}"));
            self.claude_registry_pids.borrow_mut().replace(pids);
        }
        match self.claude_registry_pids.borrow().as_ref() {
            Some(Ok(pids)) => Ok(pids.get(session_id).copied()),
            Some(Err(error)) => Err(anyhow::anyhow!(error.clone())),
            None => Err(anyhow::anyhow!("Claude registry cache was not populated")),
        }
    }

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

    fn has_used_server(&self, sessions_dir: &Path, session: &Session, pid: u32) -> Result<bool> {
        let snapshot = self
            .snapshot
            .context("Could not inspect running processes during agent sweep")?;
        let mut cache = self.process_owners.borrow_mut();
        let owners = match &mut *cache {
            Some(owners) => owners,
            empty => {
                let statuses = store::all_session_statuses_from(sessions_dir)?;
                let mut current_ids = HashMap::new();
                empty.insert(snapshot.environment_owners(|ids| {
                    first_known_session(sessions_dir, &statuses, &mut current_ids, ids)
                })?)
            }
        };
        let serving = serving_crit_pids(&crit_sessions_dir()?, session)?;
        let pids = snapshot.processes_of_session(&session.session_id, Some(pid), owners, &serving);
        used_server::serves_outside_client(&pids, used_server::run_lsof)
    }

    fn resolve_pid(&self, session: &Session) -> Result<Option<u32>> {
        let snapshot = self
            .snapshot
            .context("Could not inspect running processes during agent sweep")?;
        let excluded_forked_pids =
            match resume_pid_action(self.resume_pid_lookup(session, snapshot)) {
                ResumePidAction::UseResumePid(pid) => return Ok(Some(pid)),
                ResumePidAction::Reject => {
                    return resolve_rejected_resume(session, || {
                        self.registered_claude_pid(&session.session_id)
                    });
                }
                ResumePidAction::LookupPane(excluded_forked_pids) => excluded_forked_pids,
            };
        let forked_resume = !excluded_forked_pids.is_empty();
        let Some(tmux_info) = session.tmux_info.as_ref() else {
            return resolve_pid_without_tmux_info(session, forked_resume, || {
                self.registered_claude_pid(&session.session_id)
            });
        };
        let Some(pane_process) = self.pane_process_info(tmux_info)? else {
            return resolve_pid_without_pane_agent(
                session,
                forked_resume,
                "the recorded tmux pane and a matching resume process were not found",
                || self.registered_claude_pid(&session.session_id),
            );
        };
        let pids = match pane_process.pane_pid {
            Some(pane_pid) => snapshot
                .find_self_and_descendants_by_command_excluding(
                    pane_pid,
                    session.engine.process_name(),
                    MAX_DESCENDANT_NODES,
                    &excluded_forked_pids,
                )
                .context("Could not inspect all agent processes in the recorded pane")?,
            None => Vec::new(),
        };
        if pids.is_empty() {
            return resolve_pid_without_pane_agent(
                session,
                forked_resume,
                "no agent process was found in the recorded pane",
                || self.registered_claude_pid(&session.session_id),
            );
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
            self.registered_claude_pid(&session.session_id)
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

        pane_process
            .pane_pid
            .is_some_and(|pane_pid| snapshot.ancestors(pid).contains(&pane_pid))
    }

    fn process_started_at(&self, pid: u32) -> Option<DateTime<Utc>> {
        crate::infra::process::process_started_at(pid)
    }

    fn process_start_info(&self, pid: u32) -> Option<ProcessStartInfo> {
        crate::infra::process::process_start_info(pid)
    }
}
