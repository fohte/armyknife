use anyhow::{Result, bail};
use clap::{Args, Subcommand};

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

#[derive(Args, Clone, PartialEq, Eq)]
#[command(args_conflicts_with_subcommands = true, arg_required_else_help = true)]
pub struct HookNamespaceArgs {
    #[command(subcommand)]
    pub command: Option<HookCommands>,

    #[arg(value_name = "EVENT", hide = true)]
    pub legacy_event: Option<String>,

    #[arg(long, value_enum, default_value_t = super::types::Engine::Claude, hide = true)]
    pub legacy_engine: super::types::Engine,
}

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

impl HookNamespaceArgs {
    pub fn event_args(&self) -> Result<HookArgs> {
        match (&self.command, &self.legacy_event) {
            (Some(HookCommands::Event(args)), None) => Ok(args.clone()),
            (None, Some(event)) => Ok(HookArgs {
                event: event.clone(),
                engine: self.legacy_engine,
            }),
            _ => {
                bail!("expected `event <EVENT>`, a hook namespace command, or a legacy event name")
            }
        }
    }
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

pub fn run_hook(args: &HookNamespaceArgs) -> Result<()> {
    match &args.command {
        Some(HookCommands::Event(_)) | None => hook::run(&args.event_args()?),
        Some(HookCommands::Attribution(command)) => attribution::run(command),
        Some(HookCommands::Usage(command)) => usage::run(command),
        Some(HookCommands::CodexSubagentStop(args)) => codex_subagent_stop::run(args),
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
    use crate::commands::agent::types::{Engine, HookEvent};
    use crate::commands::agent::{
        AgentCommands, CompatCommands, HookArgs, HookCommands, HookNamespaceArgs, InternalCommands,
        TmuxCommands,
    };

    fn hook_namespace(argv: &[&str]) -> HookNamespaceArgs {
        let Cli {
            command: Commands::Agent(AgentCommands::Hook(args)),
        } = Cli::try_parse_from(argv).expect("hook command should parse")
        else {
            panic!("command should resolve to the hook namespace");
        };
        args
    }

    #[rstest]
    #[case::legacy_event(&["a", "agent", "hook", "stop"], HookArgs { event: "stop".to_owned(), engine: Engine::Claude })]
    #[case::legacy_engine_after_event(&["a", "agent", "hook", "stop", "--engine", "codex"], HookArgs { event: "stop".to_owned(), engine: Engine::Codex })]
    #[case::legacy_engine_before_event(&["a", "agent", "hook", "--engine", "codex", "stop"], HookArgs { event: "stop".to_owned(), engine: Engine::Codex })]
    #[case::namespaced_event(&["a", "agent", "hook", "event", "stop", "--engine", "codex"], HookArgs { event: "stop".to_owned(), engine: Engine::Codex })]
    fn legacy_and_namespaced_hook_events_share_the_same_args(
        #[case] argv: &[&str],
        #[case] expected: HookArgs,
    ) {
        assert_eq!(hook_namespace(argv).event_args().unwrap(), expected);
    }

    #[rstest]
    #[case::empty(&["a", "agent", "hook"])]
    #[case::engine_only(&["a", "agent", "hook", "--engine", "codex"])]
    fn hook_requires_an_event_or_a_subcommand(#[case] argv: &[&str]) {
        let rejected = Cli::try_parse_from(argv)
            .map(|cli| match cli.command {
                Commands::Agent(AgentCommands::Hook(args)) => args.event_args().is_err(),
                _ => false,
            })
            .unwrap_or_else(|error| error.kind() == ErrorKind::DisplayHelp);

        assert!(rejected);
    }

    #[rstest]
    #[case::session_start("session-start", true)]
    #[case::pre_compact("pre-compact", true)]
    #[case::user_prompt_submit("user-prompt-submit", true)]
    #[case::pre_tool_use("pre-tool-use", true)]
    #[case::post_tool_use("post-tool-use", true)]
    #[case::permission_request("permission-request", true)]
    #[case::permission_denied("permission-denied", true)]
    #[case::notification("notification", true)]
    #[case::stop("stop", true)]
    #[case::stop_failure("stop-failure", true)]
    #[case::post_model_switch("post-model-switch", true)]
    #[case::session_end("session-end", true)]
    #[case::event_subcommand("event", false)]
    #[case::attribution_subcommand("attribution", false)]
    #[case::usage_subcommand("usage", false)]
    #[case::codex_subagent_stop("codex-subagent-stop", false)]
    fn hook_event_names_do_not_conflict_with_namespace_commands(
        #[case] name: &str,
        #[case] is_event: bool,
    ) {
        assert_eq!(HookEvent::from_str(name).is_ok(), is_event);
    }

    #[rstest]
    #[case::pre_tool_use(&["a", "agent", "hook", "attribution", "pre-tool-use", "codex"], &["a", "agent", "attribution", "pre-tool-use", "codex"])]
    fn legacy_and_namespaced_attribution_share_the_same_command(
        #[case] current_argv: &[&str],
        #[case] legacy_argv: &[&str],
    ) {
        let current = Cli::try_parse_from(current_argv).expect("namespaced command should parse");
        let legacy = Cli::try_parse_from(legacy_argv).expect("legacy command should parse");
        let (
            Commands::Agent(AgentCommands::Hook(HookNamespaceArgs {
                command: Some(HookCommands::Attribution(current)),
                ..
            })),
            Commands::Agent(AgentCommands::Compatibility(CompatCommands::Attribution(legacy))),
        ) = (current.command, legacy.command)
        else {
            panic!("both forms should resolve to attribution");
        };
        assert_eq!(current, legacy);
    }

    #[rstest]
    #[case::record(&["a", "agent", "hook", "usage", "record"], &["a", "agent", "usage", "record"])]
    fn legacy_and_namespaced_usage_share_the_same_command(
        #[case] current_argv: &[&str],
        #[case] legacy_argv: &[&str],
    ) {
        let current = Cli::try_parse_from(current_argv).expect("namespaced command should parse");
        let legacy = Cli::try_parse_from(legacy_argv).expect("legacy command should parse");
        let (
            Commands::Agent(AgentCommands::Hook(HookNamespaceArgs {
                command: Some(HookCommands::Usage(current)),
                ..
            })),
            Commands::Agent(AgentCommands::Compatibility(CompatCommands::Usage(legacy))),
        ) = (current.command, legacy.command)
        else {
            panic!("both forms should resolve to usage recording");
        };
        assert_eq!(current, legacy);
    }

    #[rstest]
    #[case::subagent_stop(&["a", "agent", "hook", "codex-subagent-stop"], &["a", "agent", "codex-subagent-stop"])]
    fn legacy_and_namespaced_codex_hooks_share_the_same_command(
        #[case] current_argv: &[&str],
        #[case] legacy_argv: &[&str],
    ) {
        let current = Cli::try_parse_from(current_argv).expect("namespaced command should parse");
        let legacy = Cli::try_parse_from(legacy_argv).expect("legacy command should parse");
        let (
            Commands::Agent(AgentCommands::Hook(HookNamespaceArgs {
                command: Some(HookCommands::CodexSubagentStop(current)),
                ..
            })),
            Commands::Agent(AgentCommands::Compatibility(CompatCommands::CodexSubagentStop(
                legacy,
            ))),
        ) = (current.command, legacy.command)
        else {
            panic!("both forms should resolve to codex-subagent-stop");
        };
        assert_eq!(current, legacy);
    }

    #[rstest]
    #[case::default_pane(&["a", "agent", "tmux", "mark-read"], &["a", "agent", "mark-read"])]
    #[case::explicit_pane(&["a", "agent", "tmux", "mark-read", "--target", "%42"], &["a", "agent", "mark-read", "--target", "%42"])]
    #[case::agent_aliases(&["a", "ag", "tmux", "mark-read"], &["a", "cc", "mark-read"])]
    fn legacy_and_namespaced_tmux_commands_share_the_same_args(
        #[case] current_argv: &[&str],
        #[case] legacy_argv: &[&str],
    ) {
        let current = Cli::try_parse_from(current_argv).expect("namespaced command should parse");
        let legacy = Cli::try_parse_from(legacy_argv).expect("legacy command should parse");
        let (
            Commands::Agent(AgentCommands::Tmux(TmuxCommands::MarkRead(current))),
            Commands::Agent(AgentCommands::Compatibility(CompatCommands::MarkRead(legacy))),
        ) = (current.command, legacy.command)
        else {
            panic!("both forms should resolve to mark-read");
        };
        assert_eq!(current, legacy);
    }

    #[rstest]
    #[case::save(&["a", "agent", "tmux", "resurrect", "save"], &["a", "agent", "resurrect", "save"])]
    #[case::restore(&["a", "agent", "tmux", "resurrect", "restore"], &["a", "agent", "resurrect", "restore"])]
    fn legacy_and_namespaced_resurrect_commands_share_the_same_command(
        #[case] current_argv: &[&str],
        #[case] legacy_argv: &[&str],
    ) {
        let current = Cli::try_parse_from(current_argv).expect("namespaced command should parse");
        let legacy = Cli::try_parse_from(legacy_argv).expect("legacy command should parse");
        let (
            Commands::Agent(AgentCommands::Tmux(TmuxCommands::Resurrect(current))),
            Commands::Agent(AgentCommands::Compatibility(CompatCommands::Resurrect(legacy))),
        ) = (current.command, legacy.command)
        else {
            panic!("both forms should resolve to resurrect");
        };
        assert_eq!(current, legacy);
    }

    #[rstest]
    #[case::archive_detached(&["a", "agent", "internal", "archive-detached", "--session-id", "sample-session"], &["a", "agent", "archive-detached", "--session-id", "sample-session"])]
    fn legacy_and_namespaced_internal_commands_share_the_same_args(
        #[case] current_argv: &[&str],
        #[case] legacy_argv: &[&str],
    ) {
        let current = Cli::try_parse_from(current_argv).expect("namespaced command should parse");
        let legacy = Cli::try_parse_from(legacy_argv).expect("legacy command should parse");
        let (
            Commands::Agent(AgentCommands::Internal(InternalCommands::ArchiveDetached(current))),
            Commands::Agent(AgentCommands::Compatibility(CompatCommands::ArchiveDetached(legacy))),
        ) = (current.command, legacy.command)
        else {
            panic!("both forms should resolve to archive-detached");
        };
        assert_eq!(current, legacy);
    }
}
