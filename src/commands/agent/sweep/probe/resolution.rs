use anyhow::Result;

use crate::commands::agent::types::{Engine, Session};
use crate::infra::tmux::PaneProcessInfo;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ResumePidLookup {
    Matched(u32),
    Forked(Vec<u32>),
    SessionMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ResumePidAction {
    UseResumePid(u32),
    LookupPane(Vec<u32>),
    Reject,
}

pub(super) fn resume_pid_action(lookup: Option<ResumePidLookup>) -> ResumePidAction {
    match lookup {
        Some(ResumePidLookup::Matched(pid)) => ResumePidAction::UseResumePid(pid),
        Some(ResumePidLookup::SessionMismatch) => ResumePidAction::Reject,
        Some(ResumePidLookup::Forked(pids)) => ResumePidAction::LookupPane(pids),
        None => ResumePidAction::LookupPane(Vec::new()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PaneProcessIdentity {
    Confirmed,
    DifferentSession,
    Unknown,
}

pub(super) fn pane_process_identity(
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

pub(super) fn resume_pid_matches_session(
    engine: Engine,
    expected: &str,
    current: Option<&str>,
) -> bool {
    engine != Engine::Claude || current.is_none_or(|current| current == expected)
}

pub(super) fn resolve_pane_process_pid(
    engine: Engine,
    expected_session_id: &str,
    pane_process: &PaneProcessInfo,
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

pub(super) fn unresolved_pane_lookup<T>(forked_resume: bool, reason: &str) -> Result<Option<T>> {
    if forked_resume {
        Err(anyhow::anyhow!(
            "Could not resolve a forked resume safely: {reason}"
        ))
    } else {
        Ok(None)
    }
}

pub(super) fn resolve_rejected_resume(
    session: &Session,
    registered_pid: impl FnOnce() -> Result<Option<u32>>,
) -> Result<Option<u32>> {
    if session.engine == Engine::Claude {
        return registered_pid();
    }
    Ok(None)
}

pub(super) fn no_tmux_pid_resolution<T>(
    sweep_signaled: bool,
    forked_resume: bool,
) -> Result<Option<T>> {
    if sweep_signaled && !forked_resume {
        Ok(None)
    } else {
        Err(anyhow::anyhow!(
            "Could not resolve an agent process without a tmux pane or matching resume command"
        ))
    }
}

pub(super) fn resolve_pid_without_tmux_info(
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

pub(super) fn resolve_pid_without_recorded_pane(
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

pub(super) fn resolve_paused_pids_after_resume_lookup(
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
