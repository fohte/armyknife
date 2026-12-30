mod archive_detached;
mod archive_tq_session_detached;
mod attribution;
mod auto_compact;
pub(crate) mod auto_pause;
mod bg;
mod bg_storage;
pub(crate) mod bg_tasks;
mod browser;
mod card_ref;
pub(crate) mod claude_messaging;
pub(crate) mod claude_registry;
pub(crate) mod claude_sessions;
mod clean;
mod clean_detached;
mod cleanup_stale_sessions;
mod close;
mod codex;
pub(crate) mod codex_steer;
mod codex_subagent_stop;
mod compact_transcript_slim;
mod crit;
mod current;
mod delegated_request_notification;
mod display;
mod error;
pub use error::is_caller_target_error;
mod failed_stop_notification;
mod file;
mod file_attachment_support;
mod focus;
mod generate_title_detached;
mod graceful_quit;
mod hook;
mod list;
mod mark_read;
mod message_link;
mod namespaces;
pub(crate) mod new;
pub(crate) mod pane;
mod pane_options;
mod parent_notification;
pub(crate) mod peer;
mod peer_message;
mod process_stop;
mod profile;
mod proposal;
mod restart_codex_app_server;
mod resume;
mod resurrect;
pub(crate) mod review_queue;
mod session_init;
mod session_pr_context;
pub(crate) mod session_status;
mod session_store_event;
pub(crate) mod session_title;
mod signal;
mod status;
mod stop;
pub(crate) mod store;
mod sweep;
#[cfg(test)]
mod test_support;
mod title;
pub(crate) mod tmux_sync;
mod todo;
pub(crate) mod tq_session_tasks;
mod transcript;
pub(super) mod tui;
pub(crate) mod types;
mod unreported_stop_notification;
pub(crate) mod usage;
pub(crate) mod user_turn;
mod vibe;
mod wait;
mod watch;
mod watch_web;
mod watch_web_user_marker;
mod web_ui;
mod window_status;
pub(crate) mod work_type_cmd;
pub(crate) mod work_types;
mod worktree_usage;

#[cfg(test)]
fn session_fixture(
    session_id: &str,
    cwd: &std::path::Path,
    pane_id: Option<&str>,
) -> types::Session {
    serde_json::from_value(serde_json::json!({
        "session_id": session_id,
        "cwd": cwd,
        "status": "stopped",
        "tmux_info": pane_id.map(|pane_id| serde_json::json!({
            "session_name": "fixture-session",
            "window_name": "fixture-window",
            "window_index": 0,
            "pane_id": pane_id,
        })),
        "created_at": "2026-01-01T00:00:00Z",
        "updated_at": "2026-01-01T00:00:00Z",
    }))
    .unwrap()
}

use clap::{Command as ClapCommand, CommandFactory, Subcommand};

use crate::cli::Cli;

pub(crate) use display::{display_label, repo_name};
pub(crate) use hook::process_self_check;

pub use archive_detached::ArchiveDetachedArgs;
pub(crate) use archive_detached::spawn_after_parent_exit;
pub use archive_tq_session_detached::ArchiveTqSessionDetachedArgs;
pub use attribution::AttributionCommands;
pub use auto_compact::AutoCompactArgs;
pub use bg::BgCommands;
pub use clean::CleanArgs;
pub use clean_detached::CleanDetachedArgs;
pub use close::CloseArgs;
pub(crate) use close::close_worktree_path;
pub(crate) use close::{SessionLifecyclePersistenceError, close_from_watch_web};
pub use codex::CodexArgs;
pub use codex_subagent_stop::{CodexSubagentStopArgs, CodexSubagentStopWorkerArgs};
pub use crit::CritCommands;
pub use focus::FocusArgs;
pub use generate_title_detached::GenerateTitleDetachedArgs;
pub use hook::HookArgs;
pub use list::ListArgs;
pub use mark_read::MarkReadArgs;
pub use message_link::{MessageCommands, MessageLinkArgs};
pub use namespaces::{HookCommands, InternalCommands, TmuxCommands};
pub use new::NewArgs;
pub use pane::status::HasPausedArgs;
pub use parent_notification::ParentNotificationArgs;
pub use peer::PeerCommands;
pub use profile::{OverrideProfileArgs, ProfileCommands, UseProfileArgs};
pub use proposal::ProposalCommands;
pub use restart_codex_app_server::RestartCodexAppServerArgs;
pub use resume::ResumeArgs;
pub use resurrect::ResurrectCommands;
pub use status::StatusCommands;
pub use sweep::SweepArgs;
pub use title::TitleCommands;
pub use todo::TodoCommands;
pub use transcript::{SlimArgs, TranscriptCommands};
pub use usage::{RecordArgs, UsageCommands};
pub use vibe::{VibeCommands, is_vibe_enabled};
pub(crate) use vibe::{ensure_no_review_access, ensure_repo_vibe_access};
pub use watch::WatchArgs;
pub use watch_web::WatchWebArgs;
pub use web_ui::WebUiCommands;
pub use window_status::WindowStatusArgs;
pub use work_type_cmd::WorkTypeCommands;

#[derive(Subcommand, Clone, PartialEq, Eq)]
#[command(disable_help_subcommand = true)]
pub enum AgentCommands {
    /// Start a Claude Code session in a new worktree
    New(NewArgs),

    /// Resume a Claude Code session from tmux pane's user option
    #[command(visible_alias = "r")]
    Resume(ResumeArgs),

    /// Safely close an agent session and its tmux pane
    #[command(visible_alias = "c")]
    Close(CloseArgs),

    /// List Claude Code sessions
    #[command(visible_alias = "ls")]
    List(ListArgs),

    /// Focus on a Claude Code session's tmux pane
    Focus(FocusArgs),

    /// Watch Claude Code sessions in real-time (TUI)
    Watch(WatchArgs),

    /// Start the local web UI for watching agent sessions
    #[command(name = "watch-web")]
    WatchWeb(WatchWebArgs),

    /// Delete merged or closed worktrees
    Clean(CleanArgs),

    /// Select a launch profile and inspect its type settings
    #[command(subcommand)]
    Profile(ProfileCommands),

    /// Print this message or the help of the given subcommand(s)
    #[command(name = "help")]
    Help(AgentHelpArgs),

    #[command(flatten)]
    More(MoreCommands),

    /// Provider hook commands and hook event handling
    #[command(hide = true, subcommand)]
    Hook(HookCommands),

    /// Tmux integration commands
    #[command(hide = true, subcommand)]
    Tmux(TmuxCommands),

    /// Internal commands used by armyknife and provider integrations
    #[command(hide = true, subcommand)]
    Internal(InternalCommands),
}

#[derive(clap::Args, Clone, PartialEq, Eq)]
pub struct AgentHelpArgs {
    /// List all public commands
    #[arg(short, long)]
    pub all: bool,

    /// Command whose help to print
    #[arg(value_name = "COMMAND")]
    pub commands: Vec<String>,
}

#[derive(Subcommand, Clone, PartialEq, Eq)]
// Each flattened variant must be hidden individually; hiding this enum hides `agent`.
pub enum MoreCommands {
    /// Start Codex and bind its thread ID to the current tmux pane
    #[command(hide = true)]
    Codex(CodexArgs),

    /// Print the current agent engine as JSON
    #[command(hide = true)]
    Current(current::CurrentArgs),

    /// Associate crit reviews with agent sessions and open them in tmux floating panes
    #[command(hide = true, subcommand)]
    Crit(CritCommands),

    /// Register named local web interfaces with agent sessions
    #[command(hide = true, name = "web-ui", subcommand)]
    WebUi(WebUiCommands),

    /// Set the calling session's reason for stopping
    #[command(hide = true, subcommand)]
    Status(StatusCommands),

    /// Record structured proposals for watch-web
    #[command(hide = true, subcommand)]
    Proposal(ProposalCommands),

    /// Record user tasks for watch-web
    #[command(hide = true, subcommand)]
    Todo(TodoCommands),

    /// Print a link to a message in the calling session
    #[command(hide = true, name = "message", subcommand)]
    Message(message_link::MessageCommands),

    /// Reduce the size of a Claude Code transcript
    #[command(hide = true, subcommand)]
    Transcript(TranscriptCommands),

    /// Set the calling session's title
    #[command(hide = true, subcommand)]
    Title(TitleCommands),

    /// Set, clear, or inspect a session's work type
    #[command(hide = true, name = "work-type", subcommand)]
    WorkType(WorkTypeCommands),

    /// Enable, disable, or check vibe mode for the calling session tree
    #[command(hide = true, subcommand)]
    Vibe(VibeCommands),

    /// Resolve SendMessage target names for related Claude Code sessions
    #[command(hide = true, subcommand)]
    Peer(PeerCommands),

    /// Pause idle sessions and close those with merged pull requests
    #[command(hide = true)]
    Sweep(SweepArgs),

    /// Run a command in the background and notify this session when it finishes
    #[command(hide = true, subcommand)]
    Bg(BgCommands),
}

impl AgentCommands {
    pub async fn run(&self) -> anyhow::Result<Option<i32>> {
        match self {
            Self::New(args) => new::run(args)?,
            Self::Resume(args) => resume::run(args)?,
            Self::Close(args) => close::run(args).await?,
            Self::List(args) => list::run(args)?,
            Self::Focus(args) => focus::run(args)?,
            Self::Watch(args) => watch::run(args)?,
            Self::WatchWeb(args) => watch_web::run(args).await?,
            Self::Clean(args) => clean::run(args).await?,
            Self::Profile(command) => profile::run(command)?,
            Self::Help(args) => return print_agent_help(args),
            Self::More(command) => return command.run().await,
            Self::Hook(command) => namespaces::run_hook(command)?,
            Self::Tmux(command) => namespaces::run_tmux(command)?,
            Self::Internal(command) => namespaces::run_internal(command).await?,
        }
        Ok(None)
    }
}

impl MoreCommands {
    async fn run(&self) -> anyhow::Result<Option<i32>> {
        match self {
            Self::Codex(args) => codex::run(args)?,
            Self::Current(_) => {
                let output = current::run(&current::ProcessContext);
                if let Some(stdout) = output.stdout {
                    println!("{stdout}");
                }
                return Ok(Some(output.exit_code));
            }
            Self::Crit(command) => crit::run(command)?,
            Self::WebUi(command) => web_ui::run(command)?,
            Self::Status(command) => status::run(command).await?,
            Self::Proposal(command) => {
                let stdout = std::io::stdout();
                proposal::run(command, &mut stdout.lock())?;
            }
            Self::Todo(command) => todo::run(command)?,
            Self::Message(command) => message_link::run(command)?,
            Self::Transcript(command) => transcript::run(command)?,
            Self::Title(command) => title::run(command)?,
            Self::WorkType(command) => work_type_cmd::run(command)?,
            Self::Vibe(command) => vibe::run(command)?,
            Self::Peer(command) => peer::run(command)?,
            Self::Sweep(args) => sweep::run(args).await?,
            Self::Bg(command) => return bg::run(command),
        }
        Ok(None)
    }
}

fn agent_help_error(args: &AgentHelpArgs) -> anyhow::Result<clap::Error> {
    let mut command = agent_help_command(args.all && args.commands.is_empty());
    let mut arguments = vec!["a".to_owned(), "agent".to_owned()];
    arguments.extend(args.commands.iter().cloned());
    arguments.push("--help".to_owned());

    command
        .try_get_matches_from_mut(arguments)
        .err()
        .ok_or_else(|| anyhow::anyhow!("help request did not produce a clap error"))
}

fn print_agent_help(args: &AgentHelpArgs) -> anyhow::Result<Option<i32>> {
    let error = agent_help_error(args)?;
    let exit_code = error.exit_code();
    error.print()?;
    Ok(Some(exit_code))
}

fn agent_help_command(all: bool) -> ClapCommand {
    let mut command = Cli::command();
    if all {
        let more_commands = MoreCommands::augment_subcommands(ClapCommand::new("x"))
            .get_subcommands()
            .map(|subcommand| subcommand.get_name().to_owned())
            .collect::<Vec<_>>();
        command = command.mut_subcommand("agent", |mut agent| {
            for name in more_commands {
                agent = agent.mut_subcommand(name, |subcommand| subcommand.hide(false));
            }
            agent
                .subcommand_help_heading("Commands")
                .after_help(None::<&'static str>)
        });
    }
    command
}

#[cfg(test)]
mod tests {
    use clap::{CommandFactory, Parser};
    use indoc::indoc;
    use rstest::rstest;

    use crate::cli::Cli;

    use super::{AgentCommands, agent_help_error};

    const COMMON_HELP: &str = indoc! {"
        Manage AI agent sessions

        Usage: a agent <COMMAND>

        Common commands:
          new        Start a Claude Code session in a new worktree
          resume     Resume a Claude Code session from tmux pane's user option [alias: r]
          close      Safely close an agent session and its tmux pane [alias: c]
          list       List Claude Code sessions [alias: ls]
          focus      Focus on a Claude Code session's tmux pane
          watch      Watch Claude Code sessions in real-time (TUI)
          watch-web  Start the local web UI for watching agent sessions
          clean      Delete merged or closed worktrees
          profile    Select a launch profile and inspect its type settings
          help       Print this message or the help of the given subcommand(s)

        Options:
          -h, --help  Print help

        Run 'a agent help --all' to list all public commands.
    "};

    const ALL_HELP: &str = indoc! {"
        Manage AI agent sessions

        Usage: a agent <COMMAND>

        Commands:
          new         Start a Claude Code session in a new worktree
          resume      Resume a Claude Code session from tmux pane's user option [alias: r]
          close       Safely close an agent session and its tmux pane [alias: c]
          list        List Claude Code sessions [alias: ls]
          focus       Focus on a Claude Code session's tmux pane
          watch       Watch Claude Code sessions in real-time (TUI)
          watch-web   Start the local web UI for watching agent sessions
          clean       Delete merged or closed worktrees
          profile     Select a launch profile and inspect its type settings
          help        Print this message or the help of the given subcommand(s)
          codex       Start Codex and bind its thread ID to the current tmux pane
          current     Print the current agent engine as JSON
          crit        Associate crit reviews with agent sessions and open them in tmux floating panes
          web-ui      Register named local web interfaces with agent sessions
          status      Set the calling session's reason for stopping
          proposal    Record structured proposals for watch-web
          todo        Record user tasks for watch-web
          message     Print a link to a message in the calling session
          transcript  Reduce the size of a Claude Code transcript
          title       Set the calling session's title
          work-type   Set, clear, or inspect a session's work type
          vibe        Enable, disable, or check vibe mode for the calling session tree
          peer        Resolve SendMessage target names for related Claude Code sessions
          sweep       Pause idle sessions and close those with merged pull requests
          bg          Run a command in the background and notify this session when it finishes

        Options:
          -h, --help  Print help
    "};

    const UNKNOWN_COMMAND: &str = indoc! {"
        error: unrecognized subcommand 'zzzzzz'

        Usage: a agent <COMMAND>

        For more information, try '--help'.
    "};

    #[rstest]
    #[case::direct_agent_help(
        &["a", "agent", "--help"],
        COMMON_HELP,
        0,
    )]
    #[case::help_without_arguments(
        &["a", "agent", "help"],
        COMMON_HELP,
        0,
    )]
    #[case::help_all_long_flag(
        &["a", "agent", "help", "--all"],
        ALL_HELP,
        0,
    )]
    #[case::help_all_short_flag(
        &["a", "agent", "help", "-a"],
        ALL_HELP,
        0,
    )]
    #[case::unknown_command(
        &["a", "agent", "help", "zzzzzz"],
        UNKNOWN_COMMAND,
        2,
    )]
    fn agent_help_renders_expected_output(
        #[case] arguments: &'static [&'static str],
        #[case] expected_output: &'static str,
        #[case] expected_exit_code: i32,
    ) {
        let error = parse_help_error(arguments);
        assert_eq!(
            (error.exit_code(), error.render().to_string()),
            (expected_exit_code, expected_output.to_owned())
        );
    }

    #[rstest]
    #[case::nested_command(&["a", "agent", "help", "peer", "notify"])]
    #[case::command_takes_precedence_over_all(&[
        "a", "agent", "help", "--all", "peer", "notify"
    ])]
    fn help_command_renders_the_requested_subcommand(#[case] arguments: &'static [&'static str]) {
        let actual = parse_help_error(arguments);
        let direct = parse_help_error(&["a", "agent", "peer", "notify", "--help"]);

        assert_eq!(
            (actual.exit_code(), actual.render().to_string()),
            (0, direct.render().to_string())
        );
    }

    fn parse_help_error(arguments: &[&str]) -> clap::Error {
        match Cli::try_parse_from(arguments) {
            Err(error) => error,
            Ok(cli) => match cli.command {
                crate::cli::Commands::Agent(AgentCommands::Help(args)) => {
                    agent_help_error(&args).expect("help should return a clap error")
                }
                _ => panic!("the requested arguments should select agent help"),
            },
        }
    }

    #[test]
    fn decision_subcommand_is_not_registered() {
        let mut command = Cli::command();
        let decision = command
            .find_subcommand_mut("agent")
            .and_then(|agent| agent.find_subcommand("decision"));

        assert_eq!(decision.map(|subcommand| subcommand.get_name()), None);
    }
}
