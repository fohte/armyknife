//! The resident form of sweep. After one full pass at startup, it wakes only
//! when the session store changes, a deadline comes, or a process it asked to
//! shut down exits, and looks only at the sessions concerned.

use std::collections::HashSet;
use std::path::PathBuf;
use std::thread;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;

use super::super::auto_pause;
use super::super::session_store_event::SessionStoreFileWatcher;
use super::super::signal::LibcSignalSender;
use super::super::store;
use super::super::tmux_sync::LiveTmuxStatusSyncer;
use super::pause::{self, PauseContext, RETRY_AFTER, SweepReport, after};
use super::schedule::Schedule;
use super::{SweepArgs, codex_turn_status, deferred_stop, lock, recover_sweep_pass};
use crate::infra::process::wait_for_process_exit_event;
use crate::shared::config::{self, Config};

enum Event {
    StoreChanged,
    Exited(u32),
}

struct Daemon {
    sessions_dir: PathBuf,
    config: Config,
    dry_run: bool,
    /// `None` when auto-pause is off.
    pause_timeout: Option<std::time::Duration>,
    /// Session store revision that `schedule` is up to date with.
    revision: i64,
    schedule: Schedule,
    /// Processes that have a thread waiting for their exit.
    watched: HashSet<u32>,
    events: mpsc::UnboundedSender<Event>,
}

pub(super) async fn run(args: &SweepArgs) -> Result<()> {
    let sessions_dir = store::sessions_dir()?;
    let _daemon_lock = lock::lock_daemon(&sessions_dir)?;
    let (events, mut received) = mpsc::unbounded_channel();
    // Watching and reading the revision both precede the startup pass, so that
    // nothing written while it runs is missed.
    let store_events = events.clone();
    let _watcher = SessionStoreFileWatcher::start(&sessions_dir, move || {
        let _ = store_events.send(Event::StoreChanged);
    })?;
    let revision = store::session_store_revision_from(&sessions_dir)?;
    // The first cycle below does the pause pass, so that the schedule learns
    // what each session it evaluates is waiting for.
    super::run_once(args, false).await?;

    let config = config::load_config_or_default();
    let pause_timeout = if args.timeout.is_some() || config.agent.auto_pause.enabled {
        let value = args
            .timeout
            .as_ref()
            .unwrap_or(&config.agent.auto_pause.timeout);
        recover_sweep_pass(
            auto_pause::parse_duration(value)
                .map(Some)
                .with_context(|| format!("invalid agent.auto_pause.timeout `{value}`")),
            "agent.sweep.auto_pause_failed",
            "auto-pause failed",
            &mut |warning| eprintln!("{warning}"),
        )
    } else {
        None
    };
    let mut daemon = Daemon {
        sessions_dir,
        config,
        dry_run: args.dry_run,
        pause_timeout,
        revision,
        schedule: Schedule::default(),
        watched: HashSet::new(),
        events,
    };
    for session in store::list_all_sessions_from(&daemon.sessions_dir)? {
        daemon
            .schedule
            .observe(session, Utc::now(), daemon.pause_timeout);
    }
    tracing::info!(event = "agent.sweep.daemon_started", dry_run = args.dry_run);

    let mut woken_by = Vec::new();
    loop {
        let deferred_due = daemon.wake(woken_by)?;
        let deadline = daemon
            .schedule
            .next_deadline()
            .into_iter()
            .chain(deferred_due)
            .min();
        // The daemon holds a sender, so the channel never closes.
        let first = match deadline {
            Some(deadline) => tokio::time::timeout(
                (deadline - Utc::now()).to_std().unwrap_or_default(),
                received.recv(),
            )
            .await
            .ok()
            .flatten(),
            None => received.recv().await,
        };
        woken_by = first
            .into_iter()
            .chain(std::iter::from_fn(|| received.try_recv().ok()))
            .collect();
    }
}

impl Daemon {
    /// Takes in what happened and acts on whatever is due. Returns when the
    /// next deferred stop matures.
    fn wake(&mut self, events: Vec<Event>) -> Result<Option<DateTime<Utc>>> {
        let _pass_lock = lock::lock_pass(&self.sessions_dir)?;
        let now = Utc::now();
        let mut store_changed = false;
        let mut exited = Vec::new();
        for event in events {
            match event {
                Event::StoreChanged => store_changed = true,
                Event::Exited(pid) => {
                    self.watched.remove(&pid);
                    self.schedule.process_exited(pid, now);
                    exited.push(pid);
                }
            }
        }
        if store_changed && let Err(error) = self.read_changes(now) {
            // The revision stays put, so the next change reads these again.
            tracing::warn!(
                event = "agent.sweep.sessions_read_failed",
                error = %format!("{error:#}"),
            );
        }
        self.check_codex(now);
        self.pause_due(now)?;
        self.watch_exits(&exited);
        Ok(self.notify_deferred_stops(now))
    }

    fn read_changes(&mut self, now: DateTime<Utc>) -> Result<()> {
        let changes = store::session_changes_since(&self.sessions_dir, self.revision)?;
        for session in changes.changed_sessions {
            // A session replaced by a rewind is not listed, so it is not swept
            // either.
            let current_id =
                store::resolve_current_session_id_from(&self.sessions_dir, &session.session_id)?;
            if current_id == session.session_id {
                self.schedule.observe(session, now, self.pause_timeout);
            } else {
                self.schedule.remove(&session.session_id);
            }
        }
        self.schedule.retain(&changes.existing_session_ids);
        self.revision = changes.revision;
        Ok(())
    }

    fn check_codex(&mut self, now: DateTime<Utc>) {
        let due = self.schedule.take_due_codex(now);
        if due.is_empty() {
            return;
        }
        recover_sweep_pass(
            codex_turn_status::mark_finished_codex_sessions(
                &self.sessions_dir,
                &LiveTmuxStatusSyncer,
                self.dry_run,
                super::orphan_timeout(&self.config),
                &self.config.agent,
                Some(&due),
            ),
            "agent.sweep.codex_status_failed",
            "Codex status failed",
            &mut |warning| eprintln!("{warning}"),
        );
    }

    fn pause_due(&mut self, now: DateTime<Utc>) -> Result<()> {
        let Some(timeout) = self.pause_timeout else {
            return Ok(());
        };
        let due = self.schedule.take_due_pause(now);
        if due.is_empty() {
            return Ok(());
        }
        super::with_live_probe(|probe| {
            let ctx = PauseContext {
                sessions_dir: &self.sessions_dir,
                timeout,
                sender: &LibcSignalSender,
                probe,
                syncer: &LiveTmuxStatusSyncer,
                dry_run: self.dry_run,
            };
            for session_id in &due {
                match pause::evaluate(&ctx, session_id, now, &mut SweepReport::default()) {
                    Ok(evaluation) => self.schedule.evaluated(session_id, evaluation),
                    Err(error) => {
                        tracing::warn!(
                            event = "agent.sweep.auto_pause_failed",
                            session = %session_id,
                            error = %format!("{error:#}"),
                        );
                        self.schedule.retry_pause(session_id, now);
                    }
                }
            }
            Ok(())
        })
    }

    fn watch_exits(&mut self, just_exited: &[u32]) {
        for pid in self.schedule.awaited_exits() {
            // A process just reported gone that still resolves would be
            // reported again at once, so it is not watched again right away.
            if just_exited.contains(&pid) || !self.watched.insert(pid) {
                continue;
            }
            let events = self.events.clone();
            thread::spawn(move || match wait_for_process_exit_event(pid, None, None) {
                Ok(_) => {
                    let _ = events.send(Event::Exited(pid));
                }
                Err(error) => {
                    tracing::warn!(
                        event = "agent.sweep.exit_watch_failed",
                        pid,
                        error = %error,
                    );
                }
            });
        }
    }

    /// Sends the deferred-stop notifications that matured, and returns when the
    /// next one does.
    fn notify_deferred_stops(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let template = self.config.agent.unreported_stop_notification.as_deref()?;
        if self.dry_run {
            return None;
        }
        let next_due = deferred_stop::next_due(&self.sessions_dir).and_then(|due| {
            if due.is_none_or(|due| due > now) {
                return Ok(due);
            }
            deferred_stop::notify_ready(&self.sessions_dir, Some(template), false)?;
            deferred_stop::next_due(&self.sessions_dir)
        });
        match next_due {
            // One that is still due could not be taken; do not spin on it.
            Ok(due) => due.and_then(|due| {
                if due > now {
                    Some(due)
                } else {
                    after(now, RETRY_AFTER)
                }
            }),
            Err(error) => {
                tracing::warn!(
                    event = "agent.sweep.deferred_unreported_stop_failed",
                    error = %format!("{error:#}"),
                );
                after(now, RETRY_AFTER)
            }
        }
    }
}
