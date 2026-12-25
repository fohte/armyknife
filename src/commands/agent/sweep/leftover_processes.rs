//! Asks the processes that a `Paused` session started and that still run, such
//! as a server that detached from it, to end.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result};
use chrono::{DateTime, TimeDelta, Utc};

use super::super::crit::daemon_registry::live_crit_pids_for_ports;
use super::super::store;
use super::super::types::{Session, SessionStatus};
use super::crit_cleanup;
use super::probe::used_server::{lsof_output, run_lsof, serves_outside_client};
use crate::infra::external_tool::ExternalTool;
use crate::infra::process::{
    ProcessSnapshot, ProcessStartInfo, is_process_alive, parse_lsof_cwd_output, process_start_info,
    send_signal_to_process,
};

/// A process of a session that was just paused can still be exiting.
const QUIET: TimeDelta = TimeDelta::seconds(60);

/// What a look at a `Paused` session calls for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    /// A later look would end nothing more.
    Done,
    /// The record changed too recently; look again at this time.
    TooNew(DateTime<Utc>),
    /// Processes are kept for a connection, which can close.
    InUse,
    /// The session could not be checked.
    Failed,
}

/// The processes already asked to end, by PID and start token, so that a later
/// look does not ask them again.
pub(super) type Asked = HashSet<(u32, String)>;

/// What is read from and done to the running system.
trait Host {
    fn snapshot(&self) -> Option<ProcessSnapshot>;
    fn owners(
        &self,
        snapshot: &ProcessSnapshot,
        owner_of: &mut dyn FnMut(Vec<String>) -> Result<Option<String>>,
    ) -> Result<HashMap<u32, String>>;
    fn lsof(&self, command: Command) -> io::Result<Output>;
    fn home_dir(&self) -> Option<PathBuf>;
    fn start_info(&self, pid: u32) -> Option<ProcessStartInfo>;
    fn terminate(&self, pid: u32, start_token: &str) -> io::Result<bool>;
}

struct LiveHost;

impl Host for LiveHost {
    fn snapshot(&self) -> Option<ProcessSnapshot> {
        ProcessSnapshot::capture_with_command_lines()
    }

    fn owners(
        &self,
        snapshot: &ProcessSnapshot,
        owner_of: &mut dyn FnMut(Vec<String>) -> Result<Option<String>>,
    ) -> Result<HashMap<u32, String>> {
        snapshot.environment_owners(owner_of)
    }

    fn lsof(&self, command: Command) -> io::Result<Output> {
        run_lsof(command)
    }

    fn home_dir(&self) -> Option<PathBuf> {
        crate::shared::dirs::home_dir()
    }

    fn start_info(&self, pid: u32) -> Option<ProcessStartInfo> {
        process_start_info(pid)
    }

    fn terminate(&self, pid: u32, start_token: &str) -> io::Result<bool> {
        send_signal_to_process(pid, start_token, libc::SIGTERM)
    }
}

/// Ends what `session_ids`, or every session, left running if they are `Paused`.
pub(super) fn stop(
    sessions_dir: &Path,
    crit_sessions_dir: &Path,
    session_ids: Option<&[String]>,
    dry_run: bool,
    asked: &mut Asked,
) -> Result<HashMap<String, Outcome>> {
    // `lsof` on Linux does not tell the peer of a Unix socket, so what others
    // use could not be told apart.
    if !cfg!(target_os = "macos") {
        return Ok(HashMap::new());
    }
    Pass {
        host: &LiveHost,
        sessions_dir,
        crit_sessions_dir,
        dry_run,
        now: Utc::now(),
    }
    .run(session_ids, asked)
}

struct Pass<'a, H: Host> {
    host: &'a H,
    sessions_dir: &'a Path,
    crit_sessions_dir: &'a Path,
    dry_run: bool,
    now: DateTime<Utc>,
}

/// The listings of every process, each made once, when first needed.
#[derive(Default)]
struct Listings {
    unix_sockets: Option<String>,
    cwds: Option<HashMap<u32, PathBuf>>,
}

/// What a `Paused` session left running.
struct Candidates {
    session: Session,
    /// All its processes, including those to be spared.
    members: Vec<u32>,
    spared: HashSet<u32>,
    /// The start of each process that could be ended.
    started: HashMap<u32, ProcessStartInfo>,
}

impl<H: Host> Pass<'_, H> {
    fn run(
        &self,
        session_ids: Option<&[String]>,
        asked: &mut Asked,
    ) -> Result<HashMap<String, Outcome>> {
        let statuses = store::all_session_statuses_from(self.sessions_dir)?;
        let targets: BTreeSet<&String> = match session_ids {
            Some(ids) => ids.iter().collect(),
            None => statuses.keys().collect(),
        };
        let mut outcomes = HashMap::new();
        let mut due = Vec::new();
        for id in targets {
            if statuses.get(id) != Some(&Some(SessionStatus::Paused)) {
                continue;
            }
            match store::load_session_from(self.sessions_dir, id) {
                Ok(Some(session)) if session.status == SessionStatus::Paused => {
                    let quiet_until = session.updated_at + QUIET;
                    if quiet_until > self.now {
                        outcomes.insert(id.clone(), Outcome::TooNew(quiet_until));
                    } else {
                        due.push(session);
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    outcomes.insert(id.clone(), failed(id, &error));
                }
            }
        }
        if due.is_empty() {
            return Ok(outcomes);
        }

        let snapshot = self.host.snapshot().context("failed to list processes")?;
        let mut current_ids = HashMap::new();
        let owners = self.host.owners(&snapshot, &mut |ids| {
            live_or_first_known_session(self.sessions_dir, &statuses, &mut current_ids, ids)
        })?;
        // Every start is read before the first `lsof` run, which takes long
        // enough for a PID to be reused.
        let mut found = Vec::new();
        for session in due {
            let id = session.session_id.clone();
            match self.candidates(session, &snapshot, &owners) {
                Ok(candidates) => found.push(candidates),
                Err(error) => {
                    outcomes.insert(id.clone(), failed(&id, &error));
                }
            }
        }
        let mut listings = Listings::default();
        for candidates in found {
            let id = candidates.session.session_id.clone();
            let outcome = self
                .stop_session(candidates, &snapshot, &mut listings, asked)
                .unwrap_or_else(|error| failed(&id, &error));
            outcomes.insert(id, outcome);
        }
        Ok(outcomes)
    }

    fn candidates(
        &self,
        session: Session,
        snapshot: &ProcessSnapshot,
        owners: &HashMap<u32, String>,
    ) -> Result<Candidates> {
        let id = session.session_id.as_str();
        let serving = serving_crit_pids(self.crit_sessions_dir, &session)?;
        let members = snapshot.processes_of_session(id, None, owners, &serving);
        let spared = snapshot.spared_processes(id, owners, &serving);
        let started = snapshot
            .outside_lineages(&members, &spared)
            .into_iter()
            .filter_map(|pid| Some((pid, self.host.start_info(pid)?)))
            .collect();
        Ok(Candidates {
            session,
            members,
            spared,
            started,
        })
    }

    fn stop_session(
        &self,
        candidates: Candidates,
        snapshot: &ProcessSnapshot,
        listings: &mut Listings,
        asked: &mut Asked,
    ) -> Result<Outcome> {
        let Candidates {
            session,
            members,
            mut spared,
            started,
        } = candidates;
        let id = session.session_id.as_str();
        if started.is_empty() {
            return Ok(Outcome::Done);
        }
        if serves_outside_client(&members, |command| self.host.lsof(command))? {
            tracing::info!(event = "agent.sweep.leftover_processes_in_use", session = %id);
            return Ok(Outcome::InUse);
        }

        let members_set = members.iter().copied().collect::<HashSet<_>>();
        let sockets = match &mut listings.unix_sockets {
            Some(sockets) => sockets,
            empty => empty.insert(self.list(&["-U", "-Fpdn"])?),
        };
        let connected = connected_from_outside(sockets, &members_set);
        let cwds = match &mut listings.cwds {
            Some(cwds) => cwds,
            empty => empty.insert(parse_lsof_cwd_output(
                &self.list(&["-a", "-d", "cwd", "-Fpn"])?,
            )),
        };
        // What runs in these directories belongs to no project.
        let home = self.host.home_dir();
        spared.extend(members.iter().copied().filter(|pid| {
            cwds.get(pid)
                .is_some_and(|cwd| cwd == Path::new("/") || Some(cwd) == home.as_ref())
        }));
        let endable = |spared: &HashSet<u32>| {
            let mut pids = snapshot.outside_lineages(&members, spared);
            pids.retain(|pid| cwds.contains_key(pid));
            pids
        };
        let unconnected = endable(&spared);
        spared.extend(connected);
        let targets = endable(&spared);
        let outcome = if targets.len() < unconnected.len() {
            tracing::info!(event = "agent.sweep.leftover_processes_connected", session = %id);
            Outcome::InUse
        } else {
            Outcome::Done
        };
        let targets = targets
            .into_iter()
            .filter_map(|pid| Some((pid, started.get(&pid)?)))
            .filter(|(pid, start)| !asked.contains(&(*pid, start.token.clone())))
            .collect::<Vec<_>>();
        if targets.is_empty() {
            return Ok(outcome);
        }

        if self.dry_run {
            for (pid, start) in targets {
                tracing::info!(event = "agent.sweep.dry_run_leftover_process", session = %id, pid);
                eprintln!(
                    "[armyknife] agent sweep: leftover process: session={id} pid={pid} started_at={} command={}",
                    start.started_at.to_rfc3339(),
                    snapshot.reported_command_of(pid),
                );
            }
            return Ok(outcome);
        }
        self.signal(&session, targets, outcome, asked)
    }

    /// Returns `outcome` after sending SIGTERM to `targets`, unless the record
    /// changed after `session` was read.
    fn signal(
        &self,
        session: &Session,
        targets: Vec<(u32, &ProcessStartInfo)>,
        outcome: Outcome,
        asked: &mut Asked,
    ) -> Result<Outcome> {
        let id = session.session_id.as_str();
        // Held while signaling, so that the record cannot leave `Paused` in between.
        let lock = store::lock_session_for_update(self.sessions_dir, id)?;
        let Some(current) = lock
            .load()?
            .filter(|current| current.status == SessionStatus::Paused)
        else {
            return Ok(Outcome::Done);
        };
        if current.updated_at != session.updated_at {
            return Ok(Outcome::TooNew(current.updated_at + QUIET));
        }
        for (pid, start) in targets {
            match self.host.terminate(pid, &start.token) {
                Ok(true) => {
                    tracing::info!(event = "agent.sweep.leftover_process_signaled", session = %id, pid);
                    asked.insert((pid, start.token.clone()));
                }
                // It has exited.
                Ok(false) => {}
                Err(error) => tracing::warn!(
                    event = "agent.sweep.sigterm_failed",
                    session = %id,
                    pid,
                    error = %error,
                ),
            }
        }
        Ok(outcome)
    }

    fn list(&self, args: &[&str]) -> Result<String> {
        let mut command = ExternalTool::Lsof.command();
        // A warning on stderr would make an exit status of 1 read as a failure.
        command.args(["-nP", "-w"]).args(args);
        lsof_output(command, |command| self.host.lsof(command))
    }
}

fn failed(session_id: &str, error: &anyhow::Error) -> Outcome {
    tracing::warn!(
        event = "agent.sweep.leftover_process_check_failed",
        session = %session_id,
        error = %format!("{error:#}"),
    );
    Outcome::Failed
}

/// Returns those of `members` whose Unix socket something else is connected to,
/// from `lsof -U -Fpdn` on macOS: `d` is the address of a socket, and `n` is
/// `->address` of its peer, or the path for the accepting end.
fn connected_from_outside(output: &str, members: &HashSet<u32>) -> HashSet<u32> {
    let mut pid = None;
    let mut address = None;
    let mut outside_peers = HashSet::new();
    let mut accepting = Vec::new();
    for line in output.lines() {
        let mut chars = line.chars();
        let field = chars.next();
        let value = chars.as_str();
        match field {
            Some('p') => {
                pid = value.parse::<u32>().ok();
                address = None;
            }
            Some('f') => address = None,
            Some('d') => address = Some(value),
            Some('n') => {
                let address = address.take();
                let Some(pid) = pid else {
                    continue;
                };
                // Both ends of a socket pair name a peer, so one between a
                // member and its parent does not count.
                match (value.strip_prefix("->"), members.contains(&pid)) {
                    (Some(peer), false) => {
                        outside_peers.insert(peer);
                    }
                    (None, true) => accepting.extend(address.map(|address| (pid, address))),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    accepting
        .into_iter()
        .filter(|(_, address)| outside_peers.contains(address))
        .map(|(pid, _)| pid)
        .collect()
}

/// Returns the first session in the store that `ids` name, following rewinds.
pub(super) fn first_known_session(
    sessions_dir: &Path,
    statuses: &HashMap<String, Option<SessionStatus>>,
    current_ids: &mut HashMap<String, String>,
    ids: Vec<String>,
) -> Result<Option<String>> {
    for id in ids {
        if store::validate_session_id(&id).is_err() {
            continue;
        }
        if !current_ids.contains_key(&id) {
            let current = store::resolve_current_session_id_from(sessions_dir, &id)?;
            current_ids.insert(id.clone(), current);
        }
        let current = &current_ids[&id];
        if statuses.contains_key(current) {
            return Ok(Some(current.clone()));
        }
    }
    Ok(None)
}

/// Like [`first_known_session`], but a session that is neither paused nor ended
/// wins: an agent started within another session inherits the outer variables,
/// and what it starts must not be ended when the outer session is paused.
fn live_or_first_known_session(
    sessions_dir: &Path,
    statuses: &HashMap<String, Option<SessionStatus>>,
    current_ids: &mut HashMap<String, String>,
    ids: Vec<String>,
) -> Result<Option<String>> {
    let mut first = None;
    for id in ids {
        let Some(owner) = first_known_session(sessions_dir, statuses, current_ids, vec![id])?
        else {
            continue;
        };
        if !matches!(
            statuses.get(&owner),
            Some(Some(SessionStatus::Paused | SessionStatus::Ended))
        ) {
            return Ok(Some(owner));
        }
        first.get_or_insert(owner);
    }
    Ok(first)
}

/// Returns the Crit daemons serving the session's links.
pub(super) fn serving_crit_pids(
    crit_sessions_dir: &Path,
    session: &Session,
) -> Result<HashSet<u32>> {
    let ports = crit_cleanup::local_link_ports(session);
    if ports.is_empty() {
        return Ok(HashSet::new());
    }
    let pids = live_crit_pids_for_ports(crit_sessions_dir, &ports, is_process_alive)?;
    Ok(pids.into_iter().collect())
}

#[cfg(test)]
mod tests;
