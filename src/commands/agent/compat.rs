use anyhow::Result;
use clap::Subcommand;

use super::namespaces::{self, HookCommands, HookNamespaceArgs, InternalCommands, TmuxCommands};
use super::{
    ArchiveDetachedArgs, ArchiveTqSessionDetachedArgs, AttributionCommands, AutoCompactArgs,
    CleanDetachedArgs, CodexSubagentStopArgs, CodexSubagentStopWorkerArgs,
    DelayedPermissionNotificationArgs, GenerateTitleDetachedArgs, HasPausedArgs, MarkReadArgs,
    ParentNotificationArgs, ResurrectCommands, WindowStatusArgs, usage::UsageCommands,
};

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum CompatCommands {
    /// Compatibility command for legacy hook registrations
    #[command(name = "codex-subagent-stop", hide = true)]
    CodexSubagentStop(CodexSubagentStopArgs),

    /// Compatibility command for existing tmux hooks
    #[command(name = "cleanup-stale-sessions", hide = true)]
    CleanupStaleSessions,

    /// Compatibility entrypoint for provider and Git hook registrations
    #[command(subcommand, hide = true)]
    Attribution(AttributionCommands),

    /// Compatibility command for delayed permission notifications
    #[command(name = "permission-notification", hide = true)]
    PermissionNotification(DelayedPermissionNotificationArgs),

    /// Compatibility command for status-line hooks
    #[command(subcommand, hide = true)]
    Usage(UsageCommands),

    /// Compatibility command for tmux pane-focus hooks
    #[command(name = "mark-read", hide = true)]
    MarkRead(MarkReadArgs),

    /// Compatibility command for tmux-resurrect hooks
    #[command(subcommand, hide = true)]
    Resurrect(ResurrectCommands),

    /// Compatibility command for configured Stop hooks
    #[command(name = "auto-compact", hide = true)]
    AutoCompact(AutoCompactArgs),

    /// Compatibility command for existing tmux status formats
    #[command(name = "window-status", hide = true)]
    WindowStatus(WindowStatusArgs),

    /// Compatibility command for existing prompt renderers
    #[command(name = "pane-has-paused", hide = true)]
    PaneHasPaused(HasPausedArgs),

    /// Compatibility command for detached worktree cleanup
    #[command(name = "clean-detached", hide = true)]
    CleanDetached(CleanDetachedArgs),

    /// Compatibility command for detached title generation
    #[command(name = "generate-title-detached", hide = true)]
    GenerateTitleDetached(GenerateTitleDetachedArgs),

    /// Compatibility command for detached Codex thread archiving
    #[command(name = "archive-detached", hide = true)]
    ArchiveDetached(ArchiveDetachedArgs),

    /// Compatibility command for detached tq session archiving
    #[command(name = "archive-tq-session-detached", hide = true)]
    ArchiveTqSessionDetached(ArchiveTqSessionDetachedArgs),

    /// Compatibility command for notifications sent to a delegate's parent
    #[command(
        name = "parent-notification",
        alias = "unreported-stop-notification",
        hide = true
    )]
    ParentNotification(ParentNotificationArgs),

    /// Compatibility command for the detached Codex subagent worker
    #[command(name = "codex-subagent-stop-worker", hide = true)]
    CodexSubagentStopWorker(CodexSubagentStopWorkerArgs),
}

impl CompatCommands {
    pub async fn run(&self) -> Result<()> {
        match self {
            Self::CodexSubagentStop(args) => {
                run_hook_compat(HookCommands::CodexSubagentStop(args.clone()))?
            }
            Self::CleanupStaleSessions => {
                namespaces::run_tmux(&TmuxCommands::CleanupStaleSessions)?
            }
            Self::Attribution(command) => {
                run_hook_compat(HookCommands::Attribution(command.clone()))?
            }
            Self::PermissionNotification(args) => {
                namespaces::run_internal(&InternalCommands::PermissionNotification(args.clone()))
                    .await?
            }
            Self::Usage(command) => run_hook_compat(HookCommands::Usage(command.clone()))?,
            Self::MarkRead(args) => namespaces::run_tmux(&TmuxCommands::MarkRead(args.clone()))?,
            Self::Resurrect(command) => {
                namespaces::run_tmux(&TmuxCommands::Resurrect(command.clone()))?
            }
            Self::AutoCompact(args) => {
                namespaces::run_internal(&InternalCommands::AutoCompact(args.clone())).await?
            }
            Self::WindowStatus(args) => {
                namespaces::run_tmux(&TmuxCommands::WindowStatus(args.clone()))?
            }
            Self::PaneHasPaused(args) => {
                namespaces::run_tmux(&TmuxCommands::PaneHasPaused(args.clone()))?
            }
            Self::CleanDetached(args) => {
                namespaces::run_internal(&InternalCommands::CleanDetached(args.clone())).await?
            }
            Self::GenerateTitleDetached(args) => {
                namespaces::run_internal(&InternalCommands::GenerateTitleDetached(args.clone()))
                    .await?
            }
            Self::ArchiveDetached(args) => {
                namespaces::run_internal(&InternalCommands::ArchiveDetached(args.clone())).await?
            }
            Self::ArchiveTqSessionDetached(args) => {
                namespaces::run_internal(&InternalCommands::ArchiveTqSessionDetached(args.clone()))
                    .await?
            }
            Self::ParentNotification(args) => {
                namespaces::run_internal(&InternalCommands::ParentNotification(args.clone()))
                    .await?
            }
            Self::CodexSubagentStopWorker(args) => {
                namespaces::run_internal(&InternalCommands::CodexSubagentStopWorker(args.clone()))
                    .await?
            }
        }
        Ok(())
    }
}

fn run_hook_compat(command: HookCommands) -> Result<()> {
    namespaces::run_hook(&HookNamespaceArgs {
        command: Some(command),
        legacy_event: None,
        legacy_engine: super::types::Engine::Claude,
    })
}
