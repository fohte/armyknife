//! Closes the panes of the default tmux server that hold only an idle shell and
//! that no session can be resumed into, which returns their ptys. The number of
//! ptys is limited, on macOS to `kern.tty.ptmx_max`.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use chrono::{DateTime, TimeDelta, Utc};

use super::super::claude_sessions::encode_project_path;
use super::super::store;
use super::super::types::{
    Engine, Session, SessionStatus, TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY, TmuxInfo,
};
use crate::infra::process::{
    ProcessInfo, SHELL_COMMANDS, get_process_info, is_histdb_query, process_start_info,
    terminal_pids,
};
use crate::infra::tmux::{self, PaneState};

/// How long a shell has to go without input before its pane is closed.
const MIN_IDLE: TimeDelta = TimeDelta::hours(24);

/// How often the resident process looks.
pub(super) const CHECK_INTERVAL: TimeDelta = TimeDelta::hours(1);

/// Why nothing needs a pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    NoSession,
    EndedSession,
    /// Its session was resumed in another pane.
    ResumedElsewhere,
    /// The conversation of its Claude session is deleted.
    ConversationGone,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::NoSession => "no_session",
            Self::EndedSession => "ended_session",
            Self::ResumedElsewhere => "resumed_elsewhere",
            Self::ConversationGone => "conversation_gone",
        }
    }
}

/// A pane that was closed, or in a dry run would be.
#[derive(Debug, PartialEq, Eq)]
struct Closed {
    tmux_session: String,
    window: u32,
    pane: u32,
    kind: Kind,
    session: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Counts {
    pub closed: usize,
    pub would_close: usize,
}

type Panes = HashMap<String, PaneState>;

/// The outside world a check acts on.
trait PaneHost {
    /// Every pane of the default tmux server, by ID.
    fn panes(&self) -> Result<Panes>;
    /// The processes on a terminal, or `None` when they cannot be listed.
    fn terminal_processes(&self, tty: &str) -> Option<Vec<(u32, Option<ProcessInfo>)>>;
    fn process_started_at(&self, pid: u32) -> Option<DateTime<Utc>>;
    fn last_input(&self, tty: &str) -> Option<DateTime<Utc>>;
    fn claude_config_dir(&self) -> Option<PathBuf>;
    /// Returns false, having done nothing, when the pane no longer runs `pid`
    /// or a client now shows it.
    fn kill_pane(&self, pane_id: &str, pid: u32) -> Result<bool>;
}

struct LivePaneHost;

impl PaneHost for LivePaneHost {
    fn panes(&self) -> Result<Panes> {
        Ok(tmux::list_pane_states(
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

    fn process_started_at(&self, pid: u32) -> Option<DateTime<Utc>> {
        process_start_info(pid).map(|info| info.started_at)
    }

    fn last_input(&self, tty: &str) -> Option<DateTime<Utc>> {
        // Reading from a terminal updates its access time.
        Some(std::fs::metadata(tty).ok()?.accessed().ok()?.into())
    }

    fn claude_config_dir(&self) -> Option<PathBuf> {
        crate::shared::dirs::claude_config_dir()
    }

    fn kill_pane(&self, pane_id: &str, pid: u32) -> Result<bool> {
        Ok(tmux::kill_unviewed_pane(pane_id, pid)?)
    }
}

/// Runs `check` once `next` has come, and puts `next` off by `CHECK_INTERVAL`.
pub(super) fn run_if_due(next: &mut DateTime<Utc>, now: DateTime<Utc>, check: impl FnOnce()) {
    if now >= *next {
        *next = now + CHECK_INTERVAL;
        check();
    }
}

/// Closes every unused pane, or in a dry run prints them.
pub(super) fn run(sessions_dir: &Path, dry_run: bool) -> Counts {
    match close(sessions_dir, &LivePaneHost, Utc::now(), dry_run) {
        Ok(closed) if dry_run => {
            for pane in &closed {
                eprintln!(
                    "[armyknife] agent sweep: unused pane: {}:{}.{} kind={}",
                    pane.tmux_session,
                    pane.window,
                    pane.pane,
                    pane.kind.as_str(),
                );
            }
            Counts {
                closed: 0,
                would_close: closed.len(),
            }
        }
        Ok(closed) => Counts {
            closed: closed.len(),
            would_close: 0,
        },
        Err(error) => {
            let error = format!("{error:#}");
            tracing::warn!(event = "agent.sweep.unused_pane_check_failed", error = %error);
            eprintln!("[armyknife] agent sweep: unused pane check failed: {error}");
            Counts::default()
        }
    }
}

fn close(
    sessions_dir: &Path,
    host: &impl PaneHost,
    now: DateTime<Utc>,
    dry_run: bool,
) -> Result<Vec<Closed>> {
    // A record that cannot be read may be the one that keeps a pane.
    ensure!(
        store::all_session_statuses_from(sessions_dir)?
            .values()
            .all(Option::is_some),
        "a session record cannot be read"
    );
    let records = store::all_session_rows_from(sessions_dir)?
        .into_iter()
        .map(|session| (session.session_id.clone(), session))
        .collect::<HashMap<_, _>>();
    let panes = host.panes()?;
    // Ordered, so that what is reported does not vary between runs.
    let mut ordered = panes.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|(pane_id, _)| *pane_id);

    let mut closed = Vec::new();
    for (pane_id, pane) in ordered {
        let Some(kind) = judge(host, pane_id, &panes, &records, now) else {
            continue;
        };
        if !dry_run {
            match close_one(host, pane_id, pane.pid, &records, now) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(error) => {
                    tracing::warn!(
                        event = "agent.sweep.unused_pane_close_failed",
                        pane_id = %pane_id,
                        error = %format!("{error:#}"),
                    );
                    continue;
                }
            }
        }
        tracing::info!(
            event = if dry_run {
                "agent.sweep.dry_run_unused_pane"
            } else {
                "agent.sweep.unused_pane_closed"
            },
            tmux_session = %pane.session_name,
            window = pane.window_index,
            pane = pane.pane_index,
            pane_id = %pane_id,
            kind = kind.as_str(),
            session = pane.session_id.as_deref(),
        );
        closed.push(Closed {
            tmux_session: pane.session_name.clone(),
            window: pane.window_index,
            pane: pane.pane_index,
            kind,
            session: pane.session_id.clone(),
        });
    }
    Ok(closed)
}

/// Looks at the pane again right before closing it, as it can have been taken
/// into use since the first look.
fn close_one(
    host: &impl PaneHost,
    pane_id: &str,
    pid: Option<u32>,
    records: &HashMap<String, Session>,
    now: DateTime<Utc>,
) -> Result<bool> {
    let panes = host.panes()?;
    let Some(pid) = pid.filter(|_| panes.get(pane_id).is_some_and(|pane| pane.pid == pid)) else {
        return Ok(false);
    };
    if judge(host, pane_id, &panes, records, now).is_none() {
        return Ok(false);
    }
    host.kill_pane(pane_id, pid)
}

/// Returns why the pane can be closed, or `None` to keep it.
fn judge(
    host: &impl PaneHost,
    pane_id: &str,
    panes: &Panes,
    records: &HashMap<String, Session>,
    now: DateTime<Utc>,
) -> Option<Kind> {
    let pane = panes
        .get(pane_id)
        .filter(|pane| !pane.dead && !pane.viewed)?;
    let pid = pane.pid?;
    let on_this_server = |info: &&TmuxInfo| {
        info.socket_path
            .as_deref()
            .is_none_or(|socket| socket == pane.socket_path)
    };
    let config_dir = host.claude_config_dir();
    let is_gone = |session_id: &str, record: Option<&Session>| {
        config_dir
            .as_deref()
            .is_some_and(|dir| is_conversation_gone(dir, session_id, record))
    };
    let is_paused_for_good = |record: &Session| {
        record.status == SessionStatus::Paused
            && record.engine == Engine::Claude
            // A record can carry a wrongly guessed engine.
            && Engine::from_session_id(&record.session_id) != Some(Engine::Codex)
            && is_gone(&record.session_id, Some(record))
    };
    // Sockets are not compared here: one server can be reached by paths that
    // differ, such as through a symlink.
    let claimants = records.values().filter(|record| {
        record
            .tmux_info
            .as_ref()
            .is_some_and(|info| info.pane_id == pane_id)
    });
    let mut claimed_by_gone = false;
    for record in claimants.filter(|record| record.status != SessionStatus::Ended) {
        if !is_paused_for_good(record) {
            return None;
        }
        claimed_by_gone = true;
    }
    let kind = match &pane.session_id {
        None if claimed_by_gone => Kind::ConversationGone,
        None => Kind::NoSession,
        Some(id) => match records.get(id) {
            Some(record) if record.status == SessionStatus::Ended => Kind::EndedSession,
            Some(record) if is_paused_for_good(record) => Kind::ConversationGone,
            Some(record) => {
                let info = record.tmux_info.as_ref().filter(on_this_server)?;
                panes
                    .get(&info.pane_id)
                    .filter(|other| other.session_id.as_ref() == Some(id))?;
                Kind::ResumedElsewhere
            }
            // With no record, the session may still be a paused one.
            None if Engine::from_session_id(id) == Some(Engine::Claude) && is_gone(id, None) => {
                Kind::ConversationGone
            }
            None => return None,
        },
    };
    // A terminal number is reused, so it can show input from before the shell.
    let used_at = host
        .process_started_at(pid)?
        .max(host.last_input(&pane.tty)?);
    if now - used_at < MIN_IDLE {
        return None;
    }
    is_idle_shell(&host.terminal_processes(&pane.tty)?, pid).then_some(kind)
}

/// Whether the conversation of a Claude session is confirmed to be deleted, as
/// Claude Code does to one left unused, so that it cannot be resumed. What
/// cannot be checked counts as still there.
fn is_conversation_gone(config_dir: &Path, session_id: &str, record: Option<&Session>) -> bool {
    let projects = config_dir.join("projects");
    let file_name = format!("{session_id}.jsonl");
    // The recorded transcript can lie outside `projects/`, which the search below
    // does not cover. The directory of `cwd` only spares that search.
    let usual_paths = record.into_iter().flat_map(|record| {
        let by_cwd = projects
            .join(encode_project_path(&record.cwd))
            .join(&file_name);
        record.transcript_path.clone().into_iter().chain([by_cwd])
    });
    if !usual_paths.into_iter().all(|path| is_missing(&path)) {
        return false;
    }
    std::fs::read_dir(&projects).is_ok_and(|mut entries| {
        entries.all(|entry| entry.is_ok_and(|entry| is_missing(&entry.path().join(&file_name))))
    })
}

fn is_missing(path: &Path) -> bool {
    // `NotADirectory` comes from a plain file next to the project directories.
    std::fs::metadata(path)
        .is_err_and(|error| matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory))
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

#[cfg(test)]
mod tests;
