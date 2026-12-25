use std::io;
use std::time::Duration;

use anyhow::Result;

use super::super::graceful_quit::GracefulQuitRequester;
use super::super::signal::{LibcSignalSender, SignalSender};
use super::super::types::{Engine, Session, TmuxInfo};
use super::super::{bg, codex_steer, hook, pane, session_status, store, types};
use super::process_helpers::resolve_agent_pid_for_pane;
use super::{DEFAULT_AUTO_PAUSE_TIMEOUT, SIGTERM_GRACE_PERIOD, orphan, safety};
use crate::infra::process;
use crate::infra::tmux;
use crate::shared::file_lock::LockedFile;

pub(super) trait CloseRuntime {
    fn lock_watch_web_until_done_delivery(&self, _session_id: &str) -> Result<Option<LockedFile>> {
        Ok(None)
    }
    fn pane_exists(&self, tmux_info: &TmuxInfo) -> Result<bool>;
    fn pane_session_id(&self, tmux_info: &TmuxInfo) -> Option<String>;
    fn has_draft(&self, tmux_info: &TmuxInfo, engine: Engine) -> Option<bool>;
    fn latest_codex_turn_status(&self, thread_id: &str) -> Result<Option<String>>;
    fn has_pending_bg_run(&self, session_id: &str) -> Result<bool>;
    /// `a agent bg run` tasks are not stored in the session record, so a loaded session
    /// needs this before a safety check.
    fn include_pending_status(&self, session: &mut Session);
    fn is_orphaned_codex_session(&self, thread_id: &str) -> Result<bool>;
    fn resolve_agent_pid(&self, tmux_info: &TmuxInfo, engine: Engine) -> Result<Option<u32>>;
    fn stop_background_tasks(&self, session_id: &str) -> Result<()>;
    fn request_graceful_quit(&self, tmux_info: &TmuxInfo, pid: u32) -> io::Result<bool>;
    fn send_sigterm(&self, pid: u32) -> io::Result<()>;
    fn wait_for_exit(&self, pid: u32) -> bool;
    fn end_codex_session(&self, session_id: &str) -> Result<()>;
    fn mark_session_ended(&self, session_id: &str) -> Result<()>;
    fn mark_session_ended_if_unchanged(
        &self,
        expected_session: &Session,
        recheck_pending_work: bool,
    ) -> Result<bool>;
    fn kill_pane(&self, tmux_info: &TmuxInfo) -> Result<()>;

    fn unknown_draft_timeout(&self) -> Duration {
        DEFAULT_AUTO_PAUSE_TIMEOUT
    }
}

pub(super) struct LiveCloseRuntime;

impl CloseRuntime for LiveCloseRuntime {
    fn lock_watch_web_until_done_delivery(&self, session_id: &str) -> Result<Option<LockedFile>> {
        let sessions_dir = store::sessions_dir()?;
        Ok(Some(store::lock_watch_web_until_done_delivery_from(
            &sessions_dir,
            session_id,
        )?))
    }

    fn pane_exists(&self, tmux_info: &TmuxInfo) -> Result<bool> {
        Ok(
            tmux::list_all_pane_ids_for_socket(tmux_info.socket_path.as_deref())?
                .contains(&tmux_info.pane_id),
        )
    }

    fn pane_session_id(&self, tmux_info: &TmuxInfo) -> Option<String> {
        types::resolve_session_option(|option| {
            tmux::get_pane_option_for_socket(
                tmux_info.socket_path.as_deref(),
                &tmux_info.pane_id,
                option,
            )
        })
    }

    fn has_draft(&self, tmux_info: &TmuxInfo, engine: Engine) -> Option<bool> {
        pane::input::pane_has_draft_for_socket(
            tmux_info.socket_path.as_deref(),
            &tmux_info.pane_id,
            engine,
        )
    }

    fn latest_codex_turn_status(&self, thread_id: &str) -> Result<Option<String>> {
        let mut client = codex_steer::Client::connect()?;
        client.latest_turn_status(thread_id)
    }

    fn has_pending_bg_run(&self, session_id: &str) -> Result<bool> {
        orphan::has_pending_bg_run(session_id)
    }

    fn include_pending_status(&self, session: &mut Session) {
        session_status::include_pending_status(session);
    }

    fn is_orphaned_codex_session(&self, thread_id: &str) -> Result<bool> {
        orphan::probe_codex_thread(thread_id)
    }

    fn resolve_agent_pid(&self, tmux_info: &TmuxInfo, engine: Engine) -> Result<Option<u32>> {
        resolve_agent_pid_for_pane(tmux_info, engine)
    }

    fn stop_background_tasks(&self, session_id: &str) -> Result<()> {
        bg::stop_session_tasks(session_id)
    }

    fn request_graceful_quit(&self, tmux_info: &TmuxInfo, pid: u32) -> io::Result<bool> {
        LibcSignalSender.request_and_wait(tmux_info.socket_path.as_deref(), &tmux_info.pane_id, pid)
    }

    fn send_sigterm(&self, pid: u32) -> io::Result<()> {
        LibcSignalSender.send(pid, libc::SIGTERM)
    }

    fn wait_for_exit(&self, pid: u32) -> bool {
        process::wait_for_process_exit(pid, SIGTERM_GRACE_PERIOD)
    }

    fn end_codex_session(&self, session_id: &str) -> Result<()> {
        hook::end_codex_session(session_id)
    }

    fn mark_session_ended(&self, session_id: &str) -> Result<()> {
        hook::mark_session_ended_after_close(session_id)
    }

    fn mark_session_ended_if_unchanged(
        &self,
        expected_session: &Session,
        recheck_pending_work: bool,
    ) -> Result<bool> {
        hook::mark_session_ended_after_close_if_unchanged(expected_session, recheck_pending_work)
    }

    fn kill_pane(&self, tmux_info: &TmuxInfo) -> Result<()> {
        Ok(tmux::kill_pane_for_socket(
            tmux_info.socket_path.as_deref(),
            &tmux_info.pane_id,
        )?)
    }

    fn unknown_draft_timeout(&self) -> Duration {
        safety::configured_unknown_draft_timeout()
    }
}
