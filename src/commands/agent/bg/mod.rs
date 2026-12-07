mod auto;
mod auto_worker;
mod output;
pub(crate) mod receipt;
mod redelivery;
mod reminder;
mod reminder_hook;
mod run;
mod undelivered;
mod worker;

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
