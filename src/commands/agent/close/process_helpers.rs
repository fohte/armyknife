use anyhow::{Context, Result};

use super::super::types::{Engine, Session, TmuxInfo};
use crate::infra::process::ProcessSnapshot;
use crate::infra::tmux;

const MAX_DESCENDANT_NODES: usize = 64;

pub(crate) fn resolve_agent_pid_for_session(session: &Session) -> Result<Option<u32>> {
    let Some(tmux_info) = session.tmux_info.as_ref() else {
        return Ok(None);
    };
    resolve_agent_pid_for_pane(tmux_info, session.engine)
}

pub(super) fn resolve_agent_pid_for_pane(
    tmux_info: &TmuxInfo,
    engine: Engine,
) -> Result<Option<u32>> {
    let socket_path = tmux_info.socket_path.as_deref();
    if tmux::is_pane_dead_for_socket(socket_path, &tmux_info.pane_id)? {
        return Ok(None);
    }
    let Some(pane_pid) = tmux::get_pane_pid_for_socket(socket_path, &tmux_info.pane_id)? else {
        return Ok(None);
    };
    let snapshot = ProcessSnapshot::capture().context("Could not inspect running processes")?;
    Ok(snapshot.find_self_or_descendant_by_command(
        pane_pid,
        engine.process_name(),
        MAX_DESCENDANT_NODES,
    ))
}
