use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};

use super::signal::{LibcSignalSender, SignalSender};
use super::types::{Engine, Session};
use crate::infra::process::ProcessSnapshot;
use crate::infra::tmux;

pub(crate) fn stop_agent(session: &Session, graceful_codex_quit: bool) -> Result<()> {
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
        return Ok(());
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
            return Ok(());
        }
    }
    if let Err(error) = LibcSignalSender.send(agent_pid, libc::SIGTERM)
        && error.raw_os_error() != Some(libc::ESRCH)
    {
        return Err(error).with_context(|| format!("could not stop {:?} process", session.engine));
    }
    ensure!(
        crate::infra::process::wait_for_process_exit(agent_pid, Duration::from_secs(5)),
        "{:?} process did not exit after SIGTERM",
        session.engine
    );
    Ok(())
}
