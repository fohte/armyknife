//! A tmux server and process table that exist only in memory.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use chrono::{DateTime, TimeDelta, Utc};
use serde_json::json;

use super::PaneHost;
use crate::commands::agent::store;
use crate::commands::agent::test_support::deferred_stop_delegate;
use crate::commands::agent::types::{Session, SessionStatus};
use crate::infra::process::{ProcessInfo, ProcessStartInfo};
use crate::infra::tmux::PaneState;

pub(in crate::commands::agent::sweep) fn now() -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + TimeDelta::days(1000)
}

type Processes = Vec<(u32, Option<ProcessInfo>)>;

/// A record paused long enough ago, in the pane `pane_id`.
pub(in crate::commands::agent::sweep) fn paused(session_id: &str, pane_id: &str) -> Session {
    Session {
        session_id: session_id.to_string(),
        status: SessionStatus::Paused,
        updated_at: now() - TimeDelta::hours(1),
        tmux_info: Some(
            serde_json::from_value(json!({
                "session_name": "example",
                "window_name": "editor",
                "window_index": 0,
                "pane_id": pane_id,
            }))
            .expect("fixture tmux info"),
        ),
        ..deferred_stop_delegate()
    }
}

pub(in crate::commands::agent::sweep) fn save(sessions_dir: &Path, session: &Session) {
    store::save_session_to(sessions_dir, session).expect("save session");
}

pub(super) fn process(parent_pid: u32, argv: &[&str]) -> Option<ProcessInfo> {
    Some(ProcessInfo {
        parent_pid,
        argv: argv.iter().map(|arg| arg.to_string()).collect(),
    })
}

fn wake_locks(database: &Path) -> Result<Vec<String>> {
    Ok(rusqlite::Connection::open(database)?
        .prepare("SELECT key FROM session_store_meta WHERE key LIKE 'wake-lock:%'")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// How the shell and tmux respond to a release.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Behavior {
    #[default]
    ShellExits,
    ShellIgnoresHangup,
    ShellExitsBeforeTmuxMarksPane,
    PaneRespawnedBeforeHangup,
    PaneRespawnedBeforeSetting,
    SettingFails,
    SignalFails,
    WaitFails,
}

#[derive(Default)]
pub(in crate::commands::agent::sweep) struct FakeHost {
    pub(super) panes: RefCell<HashMap<String, PaneState>>,
    /// The processes of each terminal. A terminal not listed cannot be read.
    pub(super) terminals: RefCell<HashMap<String, Processes>>,
    pub(super) shell_started_at: Cell<Option<DateTime<Utc>>>,
    pub(super) behavior: Behavior,
    /// The pane is shown to a client from this listing on.
    pub(super) viewed_from_listing: Cell<Option<usize>>,
    pub(super) listings: Cell<usize>,
    /// What changed, in order.
    pub(super) actions: RefCell<Vec<String>>,
    /// The settings each pane holds.
    pub(super) settings: RefCell<BTreeMap<String, String>>,
    /// The session store in which to look for wake locks.
    pub(super) database: Option<PathBuf>,
    /// The wake locks held when the shell was signalled.
    pub(super) locks_at_hang_up: RefCell<Vec<String>>,
}

impl FakeHost {
    /// Adds a pane of `session_id` running an idle shell.
    pub(in crate::commands::agent::sweep) fn add_shell(
        &self,
        pane_id: &str,
        session_id: &str,
        pid: u32,
    ) {
        let tty = format!("/dev/fixture{pid}");
        self.panes.borrow_mut().insert(
            pane_id.to_string(),
            PaneState {
                dead: false,
                pid: Some(pid),
                tty: tty.clone(),
                viewed: false,
                session_id: Some(session_id.to_string()),
            },
        );
        self.terminals
            .borrow_mut()
            .insert(tty, vec![(pid, process(1, &["-zsh"]))]);
    }

    pub(in crate::commands::agent::sweep) fn set_viewed(&self, pane_id: &str) {
        if let Some(pane) = self.panes.borrow_mut().get_mut(pane_id) {
            pane.viewed = true;
        }
    }

    pub(super) fn used_ptys(&self) -> usize {
        self.panes
            .borrow()
            .values()
            .filter(|pane| !pane.dead)
            .count()
    }
}

impl PaneHost for FakeHost {
    fn panes(&self, _: Option<&str>) -> Result<HashMap<String, PaneState>> {
        self.listings.set(self.listings.get() + 1);
        let mut panes = self.panes.borrow().clone();
        if self
            .viewed_from_listing
            .get()
            .is_some_and(|from| self.listings.get() >= from)
        {
            panes.values_mut().for_each(|pane| pane.viewed = true);
        }
        Ok(panes)
    }

    fn terminal_processes(&self, tty: &str) -> Option<Vec<(u32, Option<ProcessInfo>)>> {
        self.terminals.borrow().get(tty).cloned()
    }

    fn process_start(&self, _: u32) -> Option<ProcessStartInfo> {
        Some(ProcessStartInfo {
            token: "fixture-start".to_string(),
            started_at: self
                .shell_started_at
                .get()
                .unwrap_or_else(|| now() - TimeDelta::hours(2)),
        })
    }

    fn keep_dead_pane(
        &self,
        _: Option<&str>,
        pane_id: &str,
        _: u32,
        message: &str,
    ) -> Result<bool> {
        match self.behavior {
            Behavior::PaneRespawnedBeforeSetting => return Ok(false),
            Behavior::SettingFails => {
                self.settings
                    .borrow_mut()
                    .insert(pane_id.to_string(), "partly set".to_string());
                return Err(anyhow!("fixture setting failure"));
            }
            _ => {}
        }
        self.actions.borrow_mut().push(format!("keep {pane_id}"));
        self.settings
            .borrow_mut()
            .insert(pane_id.to_string(), message.to_string());
        Ok(true)
    }

    fn hang_up(&self, pid: u32, _: &str) -> Result<()> {
        if self.behavior == Behavior::SignalFails {
            return Err(anyhow!("fixture signal failure"));
        }
        self.actions.borrow_mut().push(format!("hang up {pid}"));
        if let Some(database) = &self.database {
            *self.locks_at_hang_up.borrow_mut() = wake_locks(database)?;
        }
        for pane in self.panes.borrow_mut().values_mut() {
            if pane.pid != Some(pid) {
                continue;
            }
            match self.behavior {
                Behavior::ShellExits => {
                    pane.dead = true;
                    pane.pid = None;
                }
                Behavior::PaneRespawnedBeforeHangup => pane.pid = Some(pid + 1),
                _ => {}
            }
        }
        Ok(())
    }

    fn wait_for_exit(&self, _: u32, _: &str) -> Result<bool> {
        if self.behavior == Behavior::WaitFails {
            return Err(anyhow!("fixture wait failure"));
        }
        Ok(self.behavior != Behavior::ShellIgnoresHangup)
    }

    fn unset_keep_dead_pane(&self, _: Option<&str>, pane_id: &str) -> Result<()> {
        self.actions.borrow_mut().push(format!("unset {pane_id}"));
        self.settings.borrow_mut().remove(pane_id);
        Ok(())
    }
}
