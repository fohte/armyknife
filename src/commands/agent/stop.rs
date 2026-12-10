use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};

use super::signal::{LibcSignalSender, SignalSender};
use super::types::{Engine, Session};
use crate::infra::process::ProcessSnapshot;
use crate::infra::tmux;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopOutcome {
    Stopped,
    NotStopped,
}

pub(crate) fn stop_agent(session: &Session, graceful_codex_quit: bool) -> Result<StopOutcome> {
    let Some(tmux_info) = session.tmux_info.as_ref() else {
        bail!("session has no tmux pane");
    };
    let pane_pid =
        tmux::get_pane_pid_for_socket(tmux_info.socket_path.as_deref(), &tmux_info.pane_id)?
            .context("session pane is no longer available")?;
    let snapshot = ProcessSnapshot::capture().context("could not inspect running processes")?;
    let Some(agent_pid) =
        snapshot.find_self_or_descendant_by_command(pane_pid, session.engine.process_name(), 64)
    else {
        return Ok(StopOutcome::NotStopped);
    };
    stop_agent_with_pid(session, agent_pid, graceful_codex_quit)
}

pub(crate) fn stop_agent_with_pid(
    session: &Session,
    agent_pid: u32,
    graceful_codex_quit: bool,
) -> Result<StopOutcome> {
    let Some(tmux_info) = session.tmux_info.as_ref() else {
        bail!("session has no tmux pane");
    };
    if graceful_codex_quit && session.engine == Engine::Codex {
        let graceful_quit = LibcSignalSender;
        if matches!(
            crate::commands::agent::graceful_quit::GracefulQuitRequester::request_and_wait(
                &graceful_quit,
                tmux_info.socket_path.as_deref(),
                &tmux_info.pane_id,
                agent_pid,
            ),
            Ok(true)
        ) {
            return Ok(StopOutcome::Stopped);
        }
    }
    let signal_sent = match LibcSignalSender.send(agent_pid, libc::SIGTERM) {
        Ok(()) => true,
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => false,
        Err(error) => {
            return Err(error)
                .with_context(|| format!("could not stop {:?} process", session.engine));
        }
    };
    ensure!(
        crate::infra::process::wait_for_process_exit(agent_pid, Duration::from_secs(5)),
        "{:?} process did not exit after SIGTERM",
        session.engine
    );
    Ok(if signal_sent {
        StopOutcome::Stopped
    } else {
        StopOutcome::NotStopped
    })
}
