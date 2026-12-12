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

    #[arg(
        long = "engine",
        value_enum,
        default_value_t = super::types::Engine::Claude,
        hide = true
    )]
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
    use clap::error::ErrorKind;
    use clap::{CommandFactory, Parser};
    use rstest::rstest;

    use crate::cli::{Cli, Commands};
    use crate::commands::agent::types::{Engine, HookEvent};
    use crate::commands::agent::{
        AgentCommands, CompatCommands, HookArgs, HookCommands, HookNamespaceArgs, InternalCommands,
        TmuxCommands,
    };

    #[derive(Debug, PartialEq, Eq)]
    enum HookInputOutcome {
        ClapError(ErrorKind),
        EventArgsError,
        Accepted,
        UnexpectedCommand,
    }

    fn hook_input_outcome(argv: &[&str]) -> HookInputOutcome {
        match Cli::try_parse_from(argv) {
            Err(error) => HookInputOutcome::ClapError(error.kind()),
            Ok(Cli {
                command: Commands::Agent(AgentCommands::Hook(args)),
            }) => match args.event_args() {
                Ok(_) => HookInputOutcome::Accepted,
                Err(_) => HookInputOutcome::EventArgsError,
            },
            Ok(_) => HookInputOutcome::UnexpectedCommand,
        }
    }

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
    #[case::empty(
        &["a", "agent", "hook"],
        HookInputOutcome::ClapError(ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand)
    )]
    #[case::engine_only(
        &["a", "agent", "hook", "--engine", "codex"],
        HookInputOutcome::EventArgsError
    )]
    fn hook_requires_an_event_or_a_subcommand(
        #[case] argv: &[&str],
        #[case] expected: HookInputOutcome,
    ) {
        assert_eq!(hook_input_outcome(argv), expected);
    }

    #[test]
    fn hook_event_names_do_not_conflict_with_namespace_commands() {
        let command = Cli::command();
        let hook_command = command
            .find_subcommand("agent")
            .and_then(|agent| agent.find_subcommand("hook"))
            .expect("agent hook namespace should be registered");
        let conflicts = hook_command
            .get_subcommands()
            .flat_map(|subcommand| {
                std::iter::once(subcommand.get_name()).chain(subcommand.get_all_aliases())
            })
            .filter(|name| HookEvent::from_str(name).is_ok())
            .map(str::to_owned)
            .collect::<Vec<_>>();

        assert_eq!(conflicts, Vec::<String>::new());
    }

    #[rstest]
    #[case::pre_tool_use(&["a", "agent", "hook", "attribution", "pre-tool-use", "codex"], &["a", "agent", "attribution", "pre-tool-use", "codex"])]
    #[case::commit_msg(&["a", "agent", "hook", "attribution", "commit-msg", "sample-message.txt"], &["a", "agent", "attribution", "commit-msg", "sample-message.txt"])]
    #[case::prepare_commit_msg(&["a", "agent", "hook", "attribution", "prepare-commit-msg", "sample-message.txt"], &["a", "agent", "attribution", "prepare-commit-msg", "sample-message.txt"])]
    #[case::reference_transaction(&["a", "agent", "hook", "attribution", "reference-transaction", "prepared"], &["a", "agent", "attribution", "reference-transaction", "prepared"])]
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
    #[case::archive_detached(
        &[
            "a",
            "agent",
            "internal",
            "archive-detached",
            "--thread-id",
            "sample-thread",
            "--parent-pid",
            "42",
        ],
        &[
            "a",
            "agent",
            "archive-detached",
            "--thread-id",
            "sample-thread",
            "--parent-pid",
            "42",
        ]
    )]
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

    fn moved_command_name(argv: &[&str]) -> &'static str {
        let Cli {
            command: Commands::Agent(command),
        } = Cli::try_parse_from(argv).expect("moved command should parse")
        else {
            panic!("command should resolve to agent");
        };

        match command {
            AgentCommands::Hook(args) => match args.command {
                Some(HookCommands::Event(_)) | None => "hook event",
                Some(HookCommands::Attribution(_)) => "hook attribution",
                Some(HookCommands::Usage(_)) => "hook usage",
                Some(HookCommands::CodexSubagentStop(_)) => "hook codex-subagent-stop",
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
            AgentCommands::Compatibility(command) => match command {
                CompatCommands::CodexSubagentStop(_) => "hook codex-subagent-stop",
                CompatCommands::CleanupStaleSessions => "tmux cleanup-stale-sessions",
                CompatCommands::Attribution(_) => "hook attribution",
                CompatCommands::PermissionNotification(_) => "internal permission-notification",
                CompatCommands::Usage(_) => "hook usage",
                CompatCommands::MarkRead(_) => "tmux mark-read",
                CompatCommands::Resurrect(_) => "tmux resurrect",
                CompatCommands::AutoCompact(_) => "internal auto-compact",
                CompatCommands::WindowStatus(_) => "tmux window-status",
                CompatCommands::PaneHasPaused(_) => "tmux pane-has-paused",
                CompatCommands::CleanDetached(_) => "internal clean-detached",
                CompatCommands::GenerateTitleDetached(_) => "internal generate-title-detached",
                CompatCommands::ArchiveDetached(_) => "internal archive-detached",
                CompatCommands::ArchiveTqSessionDetached(_) => {
                    "internal archive-tq-session-detached"
                }
                CompatCommands::ParentNotification(_) => "internal parent-notification",
                CompatCommands::CodexSubagentStopWorker(_) => "internal codex-subagent-stop-worker",
            },
            _ => panic!("command should resolve to a moved command"),
        }
    }

    #[rstest]
    #[case::hook_attribution_pre_tool_use(
        &["a", "agent", "hook", "attribution", "pre-tool-use", "codex"],
        &["a", "agent", "attribution", "pre-tool-use", "codex"],
        "hook attribution"
    )]
    #[case::hook_attribution_commit_msg(
        &["a", "agent", "hook", "attribution", "commit-msg", "sample-message.txt"],
        &["a", "agent", "attribution", "commit-msg", "sample-message.txt"],
        "hook attribution"
    )]
    #[case::hook_attribution_prepare_commit_msg(
        &["a", "agent", "hook", "attribution", "prepare-commit-msg", "sample-message.txt"],
        &["a", "agent", "attribution", "prepare-commit-msg", "sample-message.txt"],
        "hook attribution"
    )]
    #[case::hook_attribution_reference_transaction(
        &["a", "agent", "hook", "attribution", "reference-transaction", "prepared"],
        &["a", "agent", "attribution", "reference-transaction", "prepared"],
        "hook attribution"
    )]
    #[case::hook_usage(
        &["a", "agent", "hook", "usage", "record"],
        &["a", "agent", "usage", "record"],
        "hook usage"
    )]
    #[case::hook_codex_subagent_stop(
        &["a", "agent", "hook", "codex-subagent-stop"],
        &["a", "agent", "codex-subagent-stop"],
        "hook codex-subagent-stop"
    )]
    #[case::tmux_mark_read(
        &["a", "ag", "tmux", "mark-read", "--target", "%42"],
        &["a", "cc", "mark-read", "--target", "%42"],
        "tmux mark-read"
    )]
    #[case::tmux_resurrect_save(
        &["a", "agent", "tmux", "resurrect", "save"],
        &["a", "agent", "resurrect", "save"],
        "tmux resurrect"
    )]
    #[case::tmux_resurrect_restore(
        &["a", "agent", "tmux", "resurrect", "restore"],
        &["a", "agent", "resurrect", "restore"],
        "tmux resurrect"
    )]
    #[case::tmux_window_status(
        &["a", "agent", "tmux", "window-status", "@42"],
        &["a", "agent", "window-status", "@42"],
        "tmux window-status"
    )]
    #[case::tmux_pane_has_paused(
        &["a", "agent", "tmux", "pane-has-paused", "%42"],
        &["a", "agent", "pane-has-paused", "%42"],
        "tmux pane-has-paused"
    )]
    #[case::tmux_cleanup_stale_sessions(
        &["a", "agent", "tmux", "cleanup-stale-sessions"],
        &["a", "agent", "cleanup-stale-sessions"],
        "tmux cleanup-stale-sessions"
    )]
    #[case::internal_auto_compact(
        &["a", "agent", "internal", "auto-compact", "schedule", "--session", "sample-session"],
        &["a", "agent", "auto-compact", "schedule", "--session", "sample-session"],
        "internal auto-compact"
    )]
    #[case::internal_clean_detached(
        &["a", "agent", "internal", "clean-detached", "--run-id", "sample-run"],
        &["a", "agent", "clean-detached", "--run-id", "sample-run"],
        "internal clean-detached"
    )]
    #[case::internal_generate_title_detached(
        &["a", "agent", "internal", "generate-title-detached", "sample-session", "--prompt-file", "sample-prompt.txt", "--previous-label", "sample-title"],
        &["a", "agent", "generate-title-detached", "sample-session", "--prompt-file", "sample-prompt.txt", "--previous-label", "sample-title"],
        "internal generate-title-detached"
    )]
    #[case::internal_archive_detached(
        &["a", "agent", "internal", "archive-detached", "--thread-id", "sample-thread", "--parent-pid", "42"],
        &["a", "agent", "archive-detached", "--thread-id", "sample-thread", "--parent-pid", "42"],
        "internal archive-detached"
    )]
    #[case::internal_archive_tq_session_detached(
        &["a", "agent", "internal", "archive-tq-session-detached", "--session", "sample-session"],
        &["a", "agent", "archive-tq-session-detached", "--session", "sample-session"],
        "internal archive-tq-session-detached"
    )]
    #[case::internal_parent_notification(
        &["a", "agent", "internal", "parent-notification", "--session-id", "sample-session", "--recipient-session-id", "sample-recipient", "--message", "sample message"],
        &["a", "agent", "unreported-stop-notification", "--session-id", "sample-session", "--recipient-session-id", "sample-recipient", "--message", "sample message"],
        "internal parent-notification"
    )]
    #[case::internal_permission_notification(
        &["a", "agent", "internal", "permission-notification", "--session", "sample-session", "--agent-key", "sample-agent", "--request-id", "sample-request", "--message", "sample-message"],
        &["a", "agent", "permission-notification", "--session", "sample-session", "--agent-key", "sample-agent", "--request-id", "sample-request", "--message", "sample-message"],
        "internal permission-notification"
    )]
    #[case::internal_codex_subagent_stop_worker(
        &["a", "agent", "internal", "codex-subagent-stop-worker", "--session-id", "sample-session", "--child-thread-id", "sample-child", "--turn-id", "sample-turn"],
        &["a", "agent", "codex-subagent-stop-worker", "--session-id", "sample-session", "--child-thread-id", "sample-child", "--turn-id", "sample-turn"],
        "internal codex-subagent-stop-worker"
    )]
    fn legacy_and_namespaced_commands_resolve_to_the_same_route(
        #[case] namespaced_argv: &[&str],
        #[case] legacy_argv: &[&str],
        #[case] expected: &str,
    ) {
        assert_eq!(
            (
                moved_command_name(namespaced_argv),
                moved_command_name(legacy_argv),
            ),
            (expected, expected),
        );
    }
}
