//! Ends the shell in the pane of each `Paused` session, which returns the pane's
//! pty while the pane stays. The number of ptys is limited, on macOS to
//! `kern.tty.ptmx_max`.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, TimeDelta, Utc};

use super::super::store;
use super::super::types::{
    Session, SessionStatus, TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY, TmuxInfo,
};
use crate::infra::process::{
    ProcessInfo, ProcessStartInfo, SHELL_COMMANDS, get_process_info, is_histdb_query,
    process_start_info, send_signal_to_process, terminal_pids, wait_for_process_exit_event,
};
use crate::infra::tmux::{self, PaneState};

/// Leaves a session that just paused, or a shell that was just respawned, time
/// to be used.
const MIN_AGE: TimeDelta = TimeDelta::seconds(60);

/// How long a shell has to exit after SIGHUP.
const EXIT_WAIT: Duration = Duration::from_secs(5);

/// Shown in the dead pane, which takes no input.
const MESSAGE: &str = "This session is paused. Resume it from `a agent watch` or watch-web.";

/// What a look at one session led to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    /// Or would be, in a dry run.
    Released,
    /// The record or the shell is too new until this time.
    TooNew(DateTime<Utc>),
    /// The pane is kept for a reason that can end with no record changing.
    Kept,
    /// Nothing to do until the status changes.
    Settled,
}

/// The outside world a release acts on.
pub(super) trait PaneHost {
    /// Every pane of a tmux server, by ID.
    fn panes(&self, socket_path: Option<&str>) -> Result<HashMap<String, PaneState>>;
    /// The processes on a terminal, or `None` when they cannot be listed.
    fn terminal_processes(&self, tty: &str) -> Option<Vec<(u32, Option<ProcessInfo>)>>;
    fn process_start(&self, pid: u32) -> Option<ProcessStartInfo>;
    /// Returns false, having set nothing, when the pane no longer runs `pid`.
    fn keep_dead_pane(
        &self,
        socket_path: Option<&str>,
        pane_id: &str,
        pid: u32,
        message: &str,
    ) -> Result<bool>;
    fn hang_up(&self, pid: u32, start_token: &str) -> Result<()>;
    /// Returns false if the process still runs after a while.
    fn wait_for_exit(&self, pid: u32, start_token: &str) -> Result<bool>;
    fn unset_keep_dead_pane(&self, socket_path: Option<&str>, pane_id: &str) -> Result<()>;
}

pub(super) struct LivePaneHost;

impl PaneHost for LivePaneHost {
    fn panes(&self, socket_path: Option<&str>) -> Result<HashMap<String, PaneState>> {
        Ok(tmux::list_pane_states_for_socket(
            socket_path,
            TMUX_SESSION_OPTION,
            TMUX_SESSION_OPTION_LEGACY,
        )?)
    }

    fn terminal_processes(&self, tty: &str) -> Option<Vec<(u32, Option<ProcessInfo>)>> {
        let pids = terminal_pids(Path::new(tty))
            .inspect_err(|error| {
                tracing::warn!(event = "agent.sweep.terminal_processes_failed", %error);
            })
            .ok()?;
        Some(
            pids.into_iter()
                .map(|pid| (pid, get_process_info(pid)))
                .collect(),
        )
    }

    fn process_start(&self, pid: u32) -> Option<ProcessStartInfo> {
        process_start_info(pid)
    }

    fn keep_dead_pane(
        &self,
        socket_path: Option<&str>,
        pane_id: &str,
        pid: u32,
        message: &str,
    ) -> Result<bool> {
        Ok(tmux::keep_dead_pane_for_socket(
            socket_path,
            pane_id,
            pid,
            message,
        )?)
    }

    fn hang_up(&self, pid: u32, start_token: &str) -> Result<()> {
        send_signal_to_process(pid, start_token, libc::SIGHUP)?;
        Ok(())
    }

    fn wait_for_exit(&self, pid: u32, start_token: &str) -> Result<bool> {
        Ok(wait_for_process_exit_event(
            pid,
            Some(start_token),
            Some(EXIT_WAIT),
        )?)
    }

    fn unset_keep_dead_pane(&self, socket_path: Option<&str>, pane_id: &str) -> Result<()> {
        Ok(tmux::unset_keep_dead_pane_for_socket(socket_path, pane_id)?)
    }
}

/// The shell of a pane that can be released.
struct Shell {
    tmux_info: TmuxInfo,
    pid: u32,
    start_token: String,
}

type Panes = HashMap<String, PaneState>;

/// Releases every pane that can be, and returns how many were released and, in
/// a dry run, how many would be.
pub(super) fn release_all(sessions_dir: &Path, dry_run: bool) -> Result<(usize, usize)> {
    let released = release(sessions_dir, &LivePaneHost, None, Utc::now(), dry_run)?
        .into_iter()
        .filter(|(_, outcome)| *outcome == Outcome::Released)
        .count();
    Ok(if dry_run {
        (0, released)
    } else {
        (released, 0)
    })
}

/// Looks at `session_ids`, or at every `Paused` session, and releases the panes
/// that nothing but an idle shell uses.
pub(super) fn release(
    sessions_dir: &Path,
    host: &impl PaneHost,
    session_ids: Option<&[String]>,
    now: DateTime<Utc>,
    dry_run: bool,
) -> Result<Vec<(String, Outcome)>> {
    let exempt = store::pane_release_exemptions_from(sessions_dir)?;
    let session_ids = match session_ids {
        Some(ids) => ids.to_vec(),
        None => store::all_session_statuses_from(sessions_dir)?
            .into_iter()
            .filter(|(_, status)| *status == Some(SessionStatus::Paused))
            .map(|(id, _)| id)
            .collect(),
    };
    // One listing per server serves the first look at every session.
    let mut listed: HashMap<Option<String>, Panes> = HashMap::new();
    Ok(session_ids
        .into_iter()
        .map(|id| {
            let outcome = release_one(sessions_dir, host, &id, &exempt, &mut listed, now, dry_run)
                .unwrap_or_else(|error| {
                    tracing::warn!(
                        event = "agent.sweep.pane_release_failed",
                        session = %id,
                        error = %format!("{error:#}"),
                    );
                    Outcome::Kept
                });
            (id, outcome)
        })
        .collect())
}

fn release_one(
    sessions_dir: &Path,
    host: &impl PaneHost,
    session_id: &str,
    exempt: &HashSet<String>,
    listed: &mut HashMap<Option<String>, Panes>,
    now: DateTime<Utc>,
    dry_run: bool,
) -> Result<Outcome> {
    if exempt.contains(session_id) {
        return Ok(Outcome::Settled);
    }
    let Some(session) = store::load_session_from(sessions_dir, session_id)? else {
        return Ok(Outcome::Settled);
    };
    let first = judge(host, &session, now, |socket_path| {
        let key = socket_path.map(str::to_owned);
        if let Some(panes) = listed.get(&key) {
            return Ok(panes.clone());
        }
        let panes = host.panes(socket_path)?;
        listed.insert(key, panes.clone());
        Ok(panes)
    })?;
    if let Err(outcome) = first {
        return Ok(outcome);
    }
    if dry_run {
        return Ok(Outcome::Released);
    }

    // Keeps a wake, restart or rewind from respawning the pane meanwhile.
    let _wake_lock = store::lock_session_for_wake(sessions_dir, session_id)?;
    let Some(session) = store::load_session_from(sessions_dir, session_id)? else {
        return Ok(Outcome::Settled);
    };
    match judge(host, &session, now, |socket_path| host.panes(socket_path))? {
        Ok(shell) => end_shell(host, session_id, &shell),
        Err(outcome) => Ok(outcome),
    }
}

/// Returns the shell to end, or why there is none.
fn judge(
    host: &impl PaneHost,
    session: &Session,
    now: DateTime<Utc>,
    panes: impl FnOnce(Option<&str>) -> Result<Panes>,
) -> Result<std::result::Result<Shell, Outcome>> {
    let Some(tmux_info) = session
        .tmux_info
        .as_ref()
        .filter(|_| session.status == SessionStatus::Paused)
    else {
        return Ok(Err(Outcome::Settled));
    };
    if now - session.updated_at < MIN_AGE {
        return Ok(Err(Outcome::TooNew(session.updated_at + MIN_AGE)));
    }
    let panes = panes(tmux_info.socket_path.as_deref())?;
    // tmux reuses pane IDs after a server restart.
    let Some(pane) = panes.get(&tmux_info.pane_id).filter(|pane| {
        !pane.dead && pane.session_id.as_deref() == Some(session.session_id.as_str())
    }) else {
        return Ok(Err(Outcome::Settled));
    };
    let Some(pid) = pane.pid else {
        return Ok(Err(Outcome::Settled));
    };
    let Some(start) = host.process_start(pid) else {
        return Ok(Err(Outcome::Kept));
    };
    if now - start.started_at < MIN_AGE {
        return Ok(Err(Outcome::TooNew(start.started_at + MIN_AGE)));
    }
    if pane.viewed {
        return Ok(Err(Outcome::Kept));
    }
    // Not looked at again, as some systems can never list them.
    let Some(processes) = host.terminal_processes(&pane.tty) else {
        return Ok(Err(Outcome::Settled));
    };
    Ok(if is_idle_shell(&processes, pid) {
        Ok(Shell {
            tmux_info: tmux_info.clone(),
            pid,
            start_token: start.token,
        })
    } else {
        Err(Outcome::Kept)
    })
}

/// Whether the terminal holds only the shell `shell` and its history plugin.
fn is_idle_shell(processes: &[(u32, Option<ProcessInfo>)], shell: u32) -> bool {
    processes.iter().any(|(pid, _)| *pid == shell)
        && processes.iter().all(|(pid, info)| {
            let Some(info) = info else {
                return false;
            };
            let name = info
                .name()
                .map(|name| name.strip_prefix('-').unwrap_or(name));
            if *pid == shell {
                name.is_some_and(|name| SHELL_COMMANDS.contains(&name))
            } else {
                info.parent_pid == shell
                    && name == Some("sqlite3")
                    && is_histdb_query(info.argv.iter().skip(1).map(String::as_str))
            }
        })
}

fn end_shell(host: &impl PaneHost, session_id: &str, shell: &Shell) -> Result<Outcome> {
    let socket_path = shell.tmux_info.socket_path.as_deref();
    let pane_id = &shell.tmux_info.pane_id;
    match host.keep_dead_pane(socket_path, pane_id, shell.pid, MESSAGE) {
        Ok(true) => {}
        // The pane was respawned.
        Ok(false) => return Ok(Outcome::Kept),
        Err(error) => {
            host.unset_keep_dead_pane(socket_path, pane_id)?;
            return Err(error);
        }
    }
    let exited = host
        .hang_up(shell.pid, &shell.start_token)
        .and_then(|()| host.wait_for_exit(shell.pid, &shell.start_token));
    if matches!(exited, Ok(true)) {
        // tmux can still name the exited shell for a moment before it marks the
        // pane dead, and removing the settings then would close the pane.
        let pane = host.panes(socket_path)?.remove(pane_id);
        if pane.is_some_and(|pane| pane.dead || pane.pid == Some(shell.pid)) {
            tracing::info!(
                event = "agent.sweep.pane_released",
                session = %session_id,
                pane_id = %pane_id,
            );
            return Ok(Outcome::Released);
        }
    }
    // A live pane must not keep the settings, as it can be running an agent.
    host.unset_keep_dead_pane(socket_path, pane_id)?;
    exited?;
    tracing::warn!(
        event = "agent.sweep.pane_not_released",
        session = %session_id,
        pane_id = %pane_id,
    );
    Ok(Outcome::Kept)
}

#[cfg(test)]
pub(super) mod testing;
#[cfg(test)]
mod tests;
