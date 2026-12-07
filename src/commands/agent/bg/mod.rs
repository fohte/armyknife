mod auto;
mod auto_worker;
mod completion;
mod output;
pub(crate) mod receipt;
mod redelivery;
mod reminder;
mod reminder_hook;
mod run;
mod undelivered;
mod worker;
mod worker_record;

use std::time::SystemTime;

use anyhow::Result;
use clap::Subcommand;
use uuid::Uuid;

pub use auto::AutoArgs;
pub use auto::AutoWorkerArgs;
pub use redelivery::RedeliverDetachedArgs;
pub use reminder_hook::ReminderHookArgs;
pub use run::RunArgs;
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
    undelivered::has_pending_since(session_id, since)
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
        if !is_active {
            return Ok(());
        }
        let already_saved = undelivered::has_task(session_id, record.task_id())?;
        marker_cleared |= recover_record(
            session_id,
            record,
            already_saved,
            super::bg_tasks::command_is_alive(session_id, record.task_id())?,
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
    session_id: &str,
    record: &worker_record::WorkerRecordData,
    already_saved: bool,
    command_is_alive: bool,
    clear_marker: impl FnOnce() -> Result<()>,
    save: impl FnOnce(&str, &str, &str) -> Result<()>,
) -> Result<bool> {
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
    let task_id = Uuid::new_v4().to_string();
    if let Some(peer_out_message_id) = peer_out_message_id {
        undelivered::save_with_peer_out_message_id(
            session_id,
            &task_id,
            message,
            peer_out_message_id,
        )
    } else {
        undelivered::save(session_id, &task_id, message)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rstest::rstest;

    use super::*;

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
            command: vec!["fixture-command".to_owned()],
            stdout_file: PathBuf::from("/fixture/stdout.log"),
            stderr_file: PathBuf::from("/fixture/stderr.log"),
        };
        let mut events = Vec::new();

        let marker_cleared = recover_record(
            "fixture-session",
            &record,
            false,
            command_is_alive,
            || {
                events.push("marker-cleared");
                Ok(())
            },
            |_, _, _| {
                events.push("notice-saved");
                Ok(())
            },
        )
        .expect("record recovery should succeed");

        assert_eq!(
            (marker_cleared, events),
            (expected_marker_cleared, expected_events),
        );
    }
}
