use anyhow::Result;
use clap::Subcommand;

use super::{
    ArchiveDetachedArgs, ArchiveTqSessionDetachedArgs, AttributionCommands, AutoCompactArgs,
    CleanDetachedArgs, CodexSubagentStopArgs, CodexSubagentStopWorkerArgs,
    DelayedPermissionNotificationArgs, GenerateTitleDetachedArgs, HasPausedArgs, MarkReadArgs,
    ParentNotificationArgs, ResurrectCommands, WindowStatusArgs, usage::UsageCommands,
};
use super::{
    archive_detached, archive_tq_session_detached, attribution, auto_compact, clean_detached,
    cleanup_stale_sessions, codex_subagent_stop, generate_title_detached, hook, mark_read, pane,
    parent_notification, resurrect, usage, window_status,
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
            Self::CodexSubagentStop(args) => codex_subagent_stop::run(args)?,
            Self::CleanupStaleSessions => cleanup_stale_sessions::run()?,
            Self::Attribution(command) => attribution::run(command)?,
            Self::PermissionNotification(args) => hook::permission_notification::run(args)?,
            Self::Usage(command) => usage::run(command)?,
            Self::MarkRead(args) => mark_read::run(args)?,
            Self::Resurrect(command) => resurrect::run(command)?,
            Self::AutoCompact(args) => auto_compact::run(args).await?,
            Self::WindowStatus(args) => window_status::run(args)?,
            Self::PaneHasPaused(args) => pane::status::run(args)?,
            Self::CleanDetached(args) => clean_detached::run(args).await?,
            Self::GenerateTitleDetached(args) => generate_title_detached::run(args)?,
            Self::ArchiveDetached(args) => archive_detached::run(args)?,
            Self::ArchiveTqSessionDetached(args) => archive_tq_session_detached::run(args)?,
            Self::ParentNotification(args) => parent_notification::run(args)?,
            Self::CodexSubagentStopWorker(args) => codex_subagent_stop::run_worker(args)?,
        }
        Ok(())
    }
}
