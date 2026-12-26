mod auto;
mod auto_worker;
mod completion;
mod output;
pub(crate) mod receipt;
mod redelivery;
mod reminder;
mod reminder_hook;
mod run;
mod stop_tasks;
mod undelivered;
mod worker;
mod worker_record;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::Result;
use clap::Subcommand;
use uuid::Uuid;

pub use auto::AutoArgs;
pub use auto::AutoWorkerArgs;
pub use redelivery::RedeliverDetachedArgs;
pub use reminder_hook::ReminderHookArgs;
pub use run::RunArgs;
pub(crate) use stop_tasks::stop_session_tasks;
pub use worker::RunDetachedArgs;

pub(crate) fn stdout_path(task_id: &str) -> std::path::PathBuf {
    output::output_dir_path(task_id).join(format!("{task_id}.stdout"))
}

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum BgCommands {
    /// Run a command in the background and notify this session when it finishes
    Run(RunArgs),

    /// Run a shell command in the foreground unless it takes longer than eight seconds
    Auto(AutoArgs),

    /// Internal: run a shell command detached until the caller chooses how to finish
    #[command(name = "auto-worker", hide = true)]
    AutoWorker(AutoWorkerArgs),

    /// Internal: wait for a background command and report its result
    #[command(name = "run-detached", hide = true)]
    RunDetached(RunDetachedArgs),

    /// Internal: retry completion notifications saved for a session
    #[command(name = "redeliver-detached", hide = true)]
    RedeliverDetached(RedeliverDetachedArgs),

    /// Internal: wake Claude Code when a background Bash task runs too long
    #[command(name = "reminder-hook", hide = true)]
    ReminderHook(ReminderHookArgs),
}

pub fn run(command: &BgCommands) -> Result<Option<i32>> {
    match command {
        BgCommands::Run(args) => {
            run::run(args)?;
            Ok(None)
        }
        BgCommands::Auto(args) => Ok(Some(auto::run(args)?)),
        BgCommands::AutoWorker(args) => {
            auto_worker::run(args)?;
            Ok(None)
        }
        BgCommands::RunDetached(args) => {
            worker::run(args)?;
            Ok(None)
        }
        BgCommands::RedeliverDetached(args) => {
            redelivery::run(args)?;
            Ok(None)
        }
        BgCommands::ReminderHook(args) => reminder_hook::run(args),
    }
}

#[cfg(not(test))]
pub(super) fn spawn_redelivery_if_pending(session_id: &str) {
    redelivery::spawn_if_pending(session_id);
}

pub(super) fn spawn_redelivery(session_id: &str) {
    redelivery::spawn(session_id);
}

pub(super) fn has_undelivered_since(session_id: &str, since: SystemTime) -> Result<bool> {
    Ok(!undelivered_ids_since(&undelivered_dir()?, session_id, since)?.is_empty())
}

pub(super) fn undelivered_dir() -> Result<PathBuf> {
    undelivered::root_dir()
}

pub(super) fn undelivered_ids_since(
    root: &Path,
    session_id: &str,
    since: SystemTime,
) -> Result<BTreeSet<String>> {
    undelivered::pending_ids_since_in(root, session_id, since)
}

pub(crate) fn recover_orphaned_workers(
    session_id: &str,
    since: SystemTime,
    dry_run: bool,
) -> Result<bool> {
    let root = worker_record::root_dir()?;
    let mut session_is_active = None;
    let mut marker_cleared = false;
    let found = worker_record::recover_in(&root, session_id, since, dry_run, |record| {
        let is_active = match session_is_active {
            Some(is_active) => is_active,
            None => {
                let is_active = super::store::load_session(session_id)?
                    .is_some_and(|session| session.status != super::types::SessionStatus::Ended);
                session_is_active = Some(is_active);
                is_active
            }
        };
        let already_saved = if is_active {
            undelivered::has_task(session_id, record.task_id())?
        } else {
            false
        };
        let command_is_alive =
            is_active && super::bg_tasks::command_is_alive(session_id, record.task_id())?;
        marker_cleared |= recover_record(
            is_active,
            session_id,
            record,
            already_saved,
            command_is_alive,
            || super::bg_tasks::clear(session_id, record.task_id()),
            undelivered::save,
        )?;
        Ok(())
    })?;
    if marker_cleared {
        super::window_status::sync_window_status_for_session(session_id);
    }
    Ok(found)
}

fn recover_record(
    session_is_active: bool,
    session_id: &str,
    record: &worker_record::WorkerRecordData,
    already_saved: bool,
    command_is_alive: bool,
    clear_marker: impl FnOnce() -> Result<()>,
    save: impl FnOnce(&str, &str, &str) -> Result<()>,
) -> Result<bool> {
    if !session_is_active {
        return Ok(false);
    }
    let marker_cleared = !command_is_alive;
    if marker_cleared {
        clear_marker()?;
    }
    if !already_saved {
        save(session_id, record.task_id(), &record.completion_message())?;
    }
    Ok(marker_cleared)
}

/// Saves a message that is not tied to a background task for the same retries
/// as a failed completion notification.
pub(super) fn save_undelivered(
    session_id: &str,
    message: &str,
    peer_out_message_id: Option<i64>,
) -> Result<()> {
    save_undelivered_in(
        &super::store::sessions_dir()?,
        &undelivered_dir()?,
        session_id,
        &Uuid::new_v4().to_string(),
        message,
        peer_out_message_id,
    )
}

fn save_completion(session_id: &str, task_id: &str, message: &str) -> Result<()> {
    save_undelivered_in(
        &super::store::sessions_dir()?,
        &undelivered_dir()?,
        session_id,
        task_id,
        message,
        None,
    )
}

/// Hands the messages saved for a session over to the one a rewind replaced it with.
pub(super) fn move_undelivered(sessions_dir: &Path, from: &str, to: &str) -> Result<()> {
    move_undelivered_in(sessions_dir, &undelivered_dir()?, from, to)
}

fn move_undelivered_in(sessions_dir: &Path, root: &Path, from: &str, to: &str) -> Result<()> {
    if undelivered::move_all_in(root, from, to)? {
        // The resident sweep may have read the rewind's record changes before the move.
        super::store::touch_session_in(sessions_dir, to)?;
    }
    Ok(())
}

fn save_undelivered_in(
    sessions_dir: &Path,
    root: &Path,
    session_id: &str,
    task_id: &str,
    message: &str,
    peer_out_message_id: Option<i64>,
) -> Result<()> {
    // Neither sweep nor `SessionStart` looks under an ID that a rewind replaced.
    let session_id = super::store::resolve_current_session_id_from(sessions_dir, session_id)
        .unwrap_or_else(|error| {
            tracing::warn!(
                event = "agent.bg_run.undelivered_resolve_failed",
                session = %session_id,
                error = %format!("{error:#}"),
            );
            session_id.to_string()
        });
    if let Some(peer_out_message_id) = peer_out_message_id {
        undelivered::save_with_peer_out_message_id_in(
            root,
            &session_id,
            task_id,
            message,
            peer_out_message_id,
        )?;
    } else {
        undelivered::save_in(root, &session_id, task_id, message)?;
    }
    // The resident sweep learns of the message from this record change.
    if let Err(error) = super::store::touch_session_in(sessions_dir, &session_id) {
        tracing::warn!(
            event = "agent.bg_run.undelivered_touch_failed",
            session = %session_id,
            error = %format!("{error:#}"),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::path::PathBuf;
    use std::time::SystemTime;

    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::saved_after_the_rewind(false)]
    #[case::saved_before_the_rewind(true)]
    fn message_for_a_replaced_session_reaches_its_replacement(#[case] saved_before: bool) {
        use crate::commands::agent::store;
        use crate::commands::agent::test_support::deferred_stop_delegate;
        use crate::commands::agent::types::{Session, SessionStatus};

        let dir = tempfile::tempdir().expect("temp dir");
        let sessions = dir.path().join("sessions");
        let root = dir.path().join("undelivered");
        let replacement = Session {
            session_id: "fixture-replacement".to_string(),
            ..deferred_stop_delegate()
        };
        let previous = Session {
            status: SessionStatus::Ended,
            ..deferred_stop_delegate()
        };
        let task_id = Uuid::new_v4().to_string();
        let save = || {
            save_undelivered_in(
                &sessions,
                &root,
                &previous.session_id,
                &task_id,
                "fixture message",
                None,
            )
            .expect("save message");
        };
        if saved_before {
            save();
        }
        store::save_rewind_sessions(&sessions, &previous, &replacement).expect("save rewind");
        let revision = store::session_store_revision_from(&sessions).expect("revision");

        if saved_before {
            move_undelivered_in(
                &sessions,
                &root,
                &previous.session_id,
                "fixture-replacement",
            )
            .expect("move messages");
        } else {
            save();
        }

        let saved = |session_id: &str| {
            undelivered_ids_since(&root, session_id, SystemTime::UNIX_EPOCH).expect("scan")
        };
        let changed = store::session_changes_since(&sessions, revision)
            .expect("changes")
            .changed_sessions
            .into_iter()
            .map(|session| session.session_id)
            .collect::<Vec<_>>();
        assert_eq!(
            (
                saved(&previous.session_id),
                saved("fixture-replacement"),
                changed
            ),
            (
                BTreeSet::new(),
                BTreeSet::from([task_id.clone()]),
                vec!["fixture-replacement".to_string()]
            ),
        );
    }

    #[test]
    fn preserves_a_saved_completion_while_clearing_a_dead_command_marker() {
        let record = worker_record::WorkerRecordData::Auto {
            task_id: "a1b2c3d4-e5f6-4789-8abc-def012345678".to_owned(),
            command: "fixture command".to_owned(),
            log_file: PathBuf::from("/fixture/combined.log"),
        };
        let mut saved_message = "normal completion".to_owned();
        let mut marker_clear_count = 0;
        let mut save_count = 0;

        let result = recover_record(
            true,
            "fixture-session",
            &record,
            true,
            false,
            || {
                marker_clear_count += 1;
                Ok(())
            },
            |_, _, message| {
                save_count += 1;
                saved_message = message.to_owned();
                Ok(())
            },
        );

        assert_eq!(
            (
                result.expect("record recovery should succeed"),
                saved_message,
                marker_clear_count,
                save_count,
            ),
            (true, "normal completion".to_owned(), 1, 0),
        );
    }

    #[rstest]
    #[case::dead_command(false, true, vec!["marker-cleared", "notice-saved"])]
    #[case::live_command(true, false, vec!["notice-saved"])]
    fn clears_only_a_dead_command_marker_before_saving(
        #[case] command_is_alive: bool,
        #[case] expected_marker_cleared: bool,
        #[case] expected_events: Vec<&str>,
    ) {
        let record = worker_record::WorkerRecordData::Run {
            task_id: "a1b2c3d4-e5f6-4789-8abc-def012345678".to_owned(),
            command: "[\"synthetic-command\"]".to_owned(),
            stdout_file: PathBuf::from("/fixture/stdout.log"),
            stderr_file: PathBuf::from("/fixture/stderr.log"),
        };
        let events = RefCell::new(Vec::new());

        let marker_cleared = recover_record(
            true,
            "fixture-session",
            &record,
            false,
            command_is_alive,
            || {
                events.borrow_mut().push("marker-cleared");
                Ok(())
            },
            |_, _, _| {
                events.borrow_mut().push("notice-saved");
                Ok(())
            },
        )
        .expect("record recovery should succeed");

        assert_eq!(
            (marker_cleared, events.into_inner()),
            (expected_marker_cleared, expected_events),
        );
    }

    #[test]
    fn removes_an_orphan_record_for_an_ended_session_without_notifying() {
        let root = worker_record::root_dir().expect("worker record storage should be available");
        let session_id = format!("synthetic-ended-session-{}", Uuid::new_v4());
        let task_id = Uuid::new_v4().to_string();
        let timestamp = chrono::Utc::now().to_rfc3339();
        let session =
            serde_json::from_value::<crate::commands::agent::types::Session>(serde_json::json!({
                "session_id": session_id,
                "cwd": "/synthetic/worktree",
                "status": "ended",
                "created_at": timestamp,
                "updated_at": chrono::Utc::now().to_rfc3339(),
                "last_message": null,
            }))
            .expect("synthetic ended session should deserialize");
        let sessions_dir = crate::commands::agent::store::sessions_dir()
            .expect("session storage should be available");
        crate::commands::agent::store::save_session_to(&sessions_dir, &session)
            .expect("synthetic ended session should be saved");
        let record = worker_record::WorkerRecord::create(
            &session_id,
            &worker_record::WorkerRecordData::Auto {
                task_id: task_id.clone(),
                command: "synthetic command".to_owned(),
                log_file: PathBuf::from("/fixture/combined.log"),
            },
        )
        .expect("worker record should be created");
        let record_dir = crate::commands::agent::bg_storage::session_dir(&root, &session_id);
        let record_count_before_recovery = fs::read_dir(&record_dir)
            .expect("record directory should exist")
            .count();
        drop(record);
        let tasks_root = crate::commands::agent::bg_tasks::tasks_dir()
            .expect("background task storage should be available");
        let marker_dir = crate::commands::agent::bg_storage::session_dir(&tasks_root, &session_id);
        fs::create_dir_all(&marker_dir).expect("pending marker directory should be created");
        let marker_path = marker_dir.join(format!("{task_id}.pending"));
        fs::write(
            &marker_path,
            serde_json::to_vec(&serde_json::json!({
                "parent_pid": null,
                "worker_pid": null,
                "command_pid": null,
                "stdout_path": "/fixture/worker.stdout",
                "description": "Synthetic background task",
                "command": ["synthetic-command"],
                "started_at": chrono::Utc::now(),
            }))
            .expect("pending marker should serialize"),
        )
        .expect("pending marker should be written");
        let found = recover_orphaned_workers(&session_id, SystemTime::UNIX_EPOCH, false)
            .expect("orphaned worker recovery should succeed");
        let record_count_after_recovery = fs::read_dir(record_dir)
            .expect("record directory should remain")
            .count();
        let undelivered =
            undelivered::load_all(&session_id).expect("undelivered notifications should load");
        let actual = (
            found,
            record_count_before_recovery,
            undelivered,
            marker_path.exists(),
            record_count_after_recovery,
        );
        crate::commands::agent::bg_tasks::clear_best_effort(&session_id, &task_id);
        crate::commands::agent::store::delete_session_without_archive(&session_id)
            .expect("synthetic ended session should be removed");

        assert_eq!(actual, (true, 1, Vec::new(), true, 0),);
    }
}
