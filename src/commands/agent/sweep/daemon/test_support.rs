use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use chrono::Utc;
use tokio::sync::mpsc;

use super::super::schedule::Schedule;
use super::super::unused_panes;
use super::followups::{Dirs, Followups};
use super::{Daemon, Event};
use crate::commands::agent::test_support::deferred_stop_delegate;
use crate::commands::agent::types::Session;
use crate::shared::config::Config;

pub(super) fn stopped(session_id: &str) -> Session {
    Session {
        session_id: session_id.to_string(),
        ..deferred_stop_delegate()
    }
}

pub(super) fn daemon(sessions_dir: &Path) -> (Daemon, mpsc::UnboundedReceiver<Event>) {
    let (events, received) = mpsc::unbounded_channel();
    let dirs = Dirs {
        sessions: sessions_dir.to_path_buf(),
        bg_tasks: sessions_dir.join("bg-tasks"),
        crit_sessions: sessions_dir.join("crit-sessions"),
        undelivered: sessions_dir.join("undelivered"),
        tmp: sessions_dir.join("tmp"),
    };
    let daemon = Daemon {
        sessions_dir: sessions_dir.to_path_buf(),
        config: Config::default(),
        dry_run: false,
        pause_timeout: Some(Duration::from_secs(30 * 60)),
        revision: 0,
        unread_changes: false,
        schedule: Schedule::default(),
        followups: Followups::new(dirs, false, events.clone()),
        watched: HashSet::new(),
        events,
        // A due check would list the panes of the real tmux server.
        next_pane_check: Utc::now() + unused_panes::CHECK_INTERVAL,
        deferred_rechecks: Default::default(),
    };
    (daemon, received)
}
