use anyhow::Result;
use clap::Subcommand;

use super::{
    ArchiveDetachedArgs, ArchiveTqSessionDetachedArgs, AttributionCommands, AutoCompactArgs,
    CleanDetachedArgs, CodexSubagentStopArgs, CodexSubagentStopWorkerArgs,
    DelayedPermissionNotificationArgs, GenerateTitleDetachedArgs, HasPausedArgs, HookArgs,
    MarkReadArgs, ParentNotificationArgs, ResurrectCommands, WindowStatusArgs,
    usage::UsageCommands,
};
use super::{
    archive_detached, archive_tq_session_detached, clean_detached, generate_title_detached,
};
use super::{attribution, auto_compact, codex_subagent_stop, hook, parent_notification, usage};
use super::{cleanup_stale_sessions, mark_read, pane, resurrect, window_status};

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum HookCommands {
    /// Record a coding agent hook event
    Event(HookArgs),

    /// Attribute AI-created Git commits when explicitly wired into provider and Git hooks
    #[command(subcommand)]
    Attribution(AttributionCommands),

    /// Record Claude Code status-line usage for watch-web
    #[command(subcommand)]
    Usage(UsageCommands),

    /// Wake an idle Codex parent after a subagent turn completes
    #[command(name = "codex-subagent-stop")]
    CodexSubagentStop(CodexSubagentStopArgs),
}

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum TmuxCommands {
    /// Mark the pane's Claude Code session as read
    #[command(name = "mark-read")]
    MarkRead(MarkReadArgs),

    /// Save or restore session IDs for tmux-resurrect integration
    #[command(subcommand)]
    Resurrect(ResurrectCommands),

    /// Print status symbols for the Claude Code sessions in a tmux window
    #[command(name = "window-status")]
    WindowStatus(WindowStatusArgs),

    /// Print `1` when the tmux pane carries a Paused Claude Code session
    #[command(name = "pane-has-paused")]
    PaneHasPaused(HasPausedArgs),

    /// Archive sessions with missing tmux panes or working directories
    #[command(name = "cleanup-stale-sessions")]
    CleanupStaleSessions,
}

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum InternalCommands {
    /// Schedule a `/compact` for an idle session while the prompt cache is warm
    #[command(name = "auto-compact")]
    AutoCompact(AutoCompactArgs),

    /// Run non-interactive batch worktree cleanup for `agent watch`
    #[command(name = "clean-detached")]
    CleanDetached(CleanDetachedArgs),

    /// Generate a title without blocking `agent watch`
    #[command(name = "generate-title-detached")]
    GenerateTitleDetached(GenerateTitleDetachedArgs),

    /// Archive a Codex thread after worktree cleanup exits
    #[command(name = "archive-detached")]
    ArchiveDetached(ArchiveDetachedArgs),

    /// Archive a tq session after it is confirmed ended
    #[command(name = "archive-tq-session-detached")]
    ArchiveTqSessionDetached(ArchiveTqSessionDetachedArgs),

    /// Send a rendered notification to a delegate's parent
    #[command(name = "parent-notification")]
    ParentNotification(ParentNotificationArgs),

    /// Send a delayed permission notification after the grace period
    #[command(name = "permission-notification")]
    PermissionNotification(DelayedPermissionNotificationArgs),

    /// Queue a wake for a Codex subagent's idle parent
    #[command(name = "codex-subagent-stop-worker")]
    CodexSubagentStopWorker(CodexSubagentStopWorkerArgs),
}

pub fn run_hook(command: &HookCommands) -> Result<()> {
    match command {
        HookCommands::Event(args) => hook::run(args),
        HookCommands::Attribution(command) => attribution::run(command),
        HookCommands::Usage(command) => usage::run(command),
        HookCommands::CodexSubagentStop(args) => codex_subagent_stop::run(args),
    }
}

pub fn run_tmux(command: &TmuxCommands) -> Result<()> {
    match command {
        TmuxCommands::MarkRead(args) => mark_read::run(args),
        TmuxCommands::Resurrect(command) => resurrect::run(command),
        TmuxCommands::WindowStatus(args) => window_status::run(args),
        TmuxCommands::PaneHasPaused(args) => pane::status::run(args),
        TmuxCommands::CleanupStaleSessions => cleanup_stale_sessions::run(),
    }
}

pub async fn run_internal(command: &InternalCommands) -> Result<()> {
    match command {
        InternalCommands::AutoCompact(args) => auto_compact::run(args).await,
        InternalCommands::CleanDetached(args) => clean_detached::run(args).await,
        InternalCommands::GenerateTitleDetached(args) => generate_title_detached::run(args),
        InternalCommands::ArchiveDetached(args) => archive_detached::run(args),
        InternalCommands::ArchiveTqSessionDetached(args) => archive_tq_session_detached::run(args),
        InternalCommands::ParentNotification(args) => parent_notification::run(args),
        InternalCommands::PermissionNotification(args) => {
            super::hook::permission_notification::run(args)
        }
        InternalCommands::CodexSubagentStopWorker(args) => codex_subagent_stop::run_worker(args),
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use clap::error::ErrorKind;
    use rstest::rstest;

    use crate::cli::{Cli, Commands};
    use crate::commands::agent::types::Engine;
    use crate::commands::agent::{
        AgentCommands, HookArgs, HookCommands, InternalCommands, TmuxCommands,
    };

    #[rstest]
    #[case::default_engine(&["a", "agent", "hook", "event", "stop"], Engine::Claude)]
    #[case::explicit_engine(&["a", "agent", "hook", "event", "stop", "--engine", "codex"], Engine::Codex)]
    fn hook_event_parses_the_event_and_engine(#[case] argv: &[&str], #[case] engine: Engine) {
        let Ok(Cli {
            command: Commands::Agent(AgentCommands::Hook(HookCommands::Event(args))),
        }) = Cli::try_parse_from(argv)
        else {
            panic!("command should resolve to hook event");
        };
        assert_eq!(
            args,
            HookArgs {
                event: "stop".to_owned(),
                engine,
            }
        );
    }

    #[rstest]
    #[case::bare_hook(&["a", "agent", "hook"], ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand)]
    #[case::hook_event_name(&["a", "agent", "hook", "stop"], ErrorKind::InvalidSubcommand)]
    #[case::hook_engine_option(&["a", "agent", "hook", "--engine", "codex", "stop"], ErrorKind::UnknownArgument)]
    #[case::codex_subagent_stop(&["a", "agent", "codex-subagent-stop"], ErrorKind::InvalidSubcommand)]
    #[case::cleanup_stale_sessions(&["a", "agent", "cleanup-stale-sessions"], ErrorKind::InvalidSubcommand)]
    #[case::attribution(&["a", "agent", "attribution"], ErrorKind::InvalidSubcommand)]
    #[case::permission_notification(&["a", "agent", "permission-notification"], ErrorKind::InvalidSubcommand)]
    #[case::usage(&["a", "agent", "usage"], ErrorKind::InvalidSubcommand)]
    #[case::mark_read(&["a", "cc", "mark-read"], ErrorKind::InvalidSubcommand)]
    #[case::resurrect(&["a", "agent", "resurrect"], ErrorKind::InvalidSubcommand)]
    #[case::auto_compact(&["a", "agent", "auto-compact"], ErrorKind::InvalidSubcommand)]
    #[case::window_status(&["a", "agent", "window-status"], ErrorKind::InvalidSubcommand)]
    #[case::pane_has_paused(&["a", "agent", "pane-has-paused"], ErrorKind::InvalidSubcommand)]
    #[case::clean_detached(&["a", "agent", "clean-detached"], ErrorKind::InvalidSubcommand)]
    #[case::generate_title_detached(&["a", "agent", "generate-title-detached"], ErrorKind::InvalidSubcommand)]
    #[case::archive_detached(&["a", "agent", "archive-detached"], ErrorKind::InvalidSubcommand)]
    #[case::archive_tq_session_detached(&["a", "agent", "archive-tq-session-detached"], ErrorKind::InvalidSubcommand)]
    #[case::parent_notification(&["a", "agent", "parent-notification"], ErrorKind::InvalidSubcommand)]
    #[case::unreported_stop_notification(&["a", "agent", "unreported-stop-notification"], ErrorKind::InvalidSubcommand)]
    #[case::codex_subagent_stop_worker(&["a", "agent", "codex-subagent-stop-worker"], ErrorKind::InvalidSubcommand)]
    fn rejects_commands_outside_their_namespace(
        #[case] argv: &[&str],
        #[case] expected: ErrorKind,
    ) {
        assert_eq!(
            Cli::try_parse_from(argv).err().map(|error| error.kind()),
            Some(expected)
        );
    }

    fn namespaced_route(argv: &[&str]) -> &'static str {
        let Cli {
            command: Commands::Agent(command),
        } = Cli::try_parse_from(argv).expect("namespaced command should parse")
        else {
            panic!("command should resolve to agent");
        };

        match command {
            AgentCommands::Hook(command) => match command {
                HookCommands::Event(_) => "hook event",
                HookCommands::Attribution(_) => "hook attribution",
                HookCommands::Usage(_) => "hook usage",
                HookCommands::CodexSubagentStop(_) => "hook codex-subagent-stop",
            },
            AgentCommands::Tmux(command) => match command {
                TmuxCommands::MarkRead(_) => "tmux mark-read",
                TmuxCommands::Resurrect(_) => "tmux resurrect",
                TmuxCommands::WindowStatus(_) => "tmux window-status",
                TmuxCommands::PaneHasPaused(_) => "tmux pane-has-paused",
                TmuxCommands::CleanupStaleSessions => "tmux cleanup-stale-sessions",
            },
            AgentCommands::Internal(command) => match command {
                InternalCommands::AutoCompact(_) => "internal auto-compact",
                InternalCommands::CleanDetached(_) => "internal clean-detached",
                InternalCommands::GenerateTitleDetached(_) => "internal generate-title-detached",
                InternalCommands::ArchiveDetached(_) => "internal archive-detached",
                InternalCommands::ArchiveTqSessionDetached(_) => {
                    "internal archive-tq-session-detached"
                }
                InternalCommands::ParentNotification(_) => "internal parent-notification",
                InternalCommands::PermissionNotification(_) => "internal permission-notification",
                InternalCommands::CodexSubagentStopWorker(_) => {
                    "internal codex-subagent-stop-worker"
                }
            },
            _ => panic!("command should resolve to a namespaced command"),
        }
    }

    #[rstest]
    #[case::hook_attribution_pre_tool_use(
        &["a", "agent", "hook", "attribution", "pre-tool-use", "codex"],
        "hook attribution"
    )]
    #[case::hook_attribution_commit_msg(
        &["a", "agent", "hook", "attribution", "commit-msg", "sample-message.txt"],
        "hook attribution"
    )]
    #[case::hook_attribution_prepare_commit_msg(
        &["a", "agent", "hook", "attribution", "prepare-commit-msg", "sample-message.txt"],
        "hook attribution"
    )]
    #[case::hook_attribution_reference_transaction(
        &["a", "agent", "hook", "attribution", "reference-transaction", "prepared"],
        "hook attribution"
    )]
    #[case::hook_usage(&["a", "agent", "hook", "usage", "record"], "hook usage")]
    #[case::hook_codex_subagent_stop(
        &["a", "agent", "hook", "codex-subagent-stop"],
        "hook codex-subagent-stop"
    )]
    #[case::tmux_mark_read(&["a", "ag", "tmux", "mark-read", "--target", "%42"], "tmux mark-read")]
    #[case::tmux_mark_read_default_pane(&["a", "cc", "tmux", "mark-read"], "tmux mark-read")]
    #[case::tmux_resurrect_save(&["a", "agent", "tmux", "resurrect", "save"], "tmux resurrect")]
    #[case::tmux_resurrect_restore(&["a", "agent", "tmux", "resurrect", "restore"], "tmux resurrect")]
    #[case::tmux_window_status(
        &["a", "agent", "tmux", "window-status", "@42"],
        "tmux window-status"
    )]
    #[case::tmux_pane_has_paused(
        &["a", "agent", "tmux", "pane-has-paused", "%42"],
        "tmux pane-has-paused"
    )]
    #[case::tmux_cleanup_stale_sessions(
        &["a", "agent", "tmux", "cleanup-stale-sessions"],
        "tmux cleanup-stale-sessions"
    )]
    #[case::internal_auto_compact(
        &["a", "agent", "internal", "auto-compact", "schedule", "--session", "sample-session"],
        "internal auto-compact"
    )]
    #[case::internal_clean_detached(
        &["a", "agent", "internal", "clean-detached", "--run-id", "sample-run"],
        "internal clean-detached"
    )]
    #[case::internal_generate_title_detached(
        &["a", "agent", "internal", "generate-title-detached", "sample-session", "--prompt-file", "sample-prompt.txt", "--previous-label", "sample-title"],
        "internal generate-title-detached"
    )]
    #[case::internal_archive_detached(
        &["a", "agent", "internal", "archive-detached", "--thread-id", "sample-thread", "--parent-pid", "42"],
        "internal archive-detached"
    )]
    #[case::internal_archive_tq_session_detached(
        &["a", "agent", "internal", "archive-tq-session-detached", "--session", "sample-session"],
        "internal archive-tq-session-detached"
    )]
    #[case::internal_parent_notification(
        &["a", "agent", "internal", "parent-notification", "--session-id", "sample-session", "--recipient-session-id", "sample-recipient", "--message", "sample message"],
        "internal parent-notification"
    )]
    #[case::internal_permission_notification(
        &["a", "agent", "internal", "permission-notification", "--session", "sample-session", "--agent-key", "sample-agent", "--request-id", "sample-request", "--message", "sample-message"],
        "internal permission-notification"
    )]
    #[case::internal_codex_subagent_stop_worker(
        &["a", "agent", "internal", "codex-subagent-stop-worker", "--session-id", "sample-session", "--child-thread-id", "sample-child", "--turn-id", "sample-turn"],
        "internal codex-subagent-stop-worker"
    )]
    fn namespaced_commands_resolve_to_their_route(#[case] argv: &[&str], #[case] expected: &str) {
        assert_eq!(namespaced_route(argv), expected);
    }
}
