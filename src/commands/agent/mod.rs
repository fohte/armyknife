mod archive_detached;
mod archive_tq_session_detached;
mod attribution;
mod auto_compact;
pub(crate) mod auto_pause;
mod bg;
mod bg_storage;
pub(crate) mod bg_tasks;
mod browser;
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
mod compat;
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
mod profile;
mod proposal;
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
mod watch;
mod watch_web;
mod watch_web_user_marker;
mod web_ui;
mod window_status;
pub(crate) mod work_types;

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
pub use compat::CompatCommands;
pub use crit::CritCommands;
pub use focus::FocusArgs;
pub use generate_title_detached::GenerateTitleDetachedArgs;
pub use hook::HookArgs;
pub use hook::permission_notification::DelayedPermissionNotificationArgs;
pub use list::ListArgs;
pub use mark_read::MarkReadArgs;
pub use message_link::{MessageCommands, MessageLinkArgs};
pub use namespaces::{HookCommands, HookNamespaceArgs, InternalCommands, TmuxCommands};
pub use new::NewArgs;
pub use pane::status::HasPausedArgs;
pub use parent_notification::ParentNotificationArgs;
pub use peer::PeerCommands;
pub use profile::{OverrideProfileArgs, ProfileCommands, UseProfileArgs};
pub use proposal::ProposalCommands;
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

#[derive(Subcommand, Clone, PartialEq, Eq)]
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
    #[command(hide = true)]
    Hook(HookNamespaceArgs),

    /// Tmux integration commands
    #[command(hide = true, subcommand)]
    Tmux(TmuxCommands),

    /// Internal commands used by armyknife and provider integrations
    #[command(hide = true, subcommand)]
    Internal(InternalCommands),

    #[command(flatten)]
    Compatibility(CompatCommands),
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
            Self::Help(args) => return print_agent_help(args, &mut std::io::stdout().lock()),
            Self::More(command) => return command.run().await,
            Self::Hook(args) => namespaces::run_hook(args)?,
            Self::Tmux(command) => namespaces::run_tmux(command)?,
            Self::Internal(command) => namespaces::run_internal(command).await?,
            Self::Compatibility(command) => command.run().await?,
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
            Self::Status(command) => status::run(command)?,
            Self::Proposal(command) => {
                let stdout = std::io::stdout();
                proposal::run(command, &mut stdout.lock())?;
            }
            Self::Todo(command) => todo::run(command)?,
            Self::Message(command) => message_link::run(command)?,
            Self::Transcript(command) => transcript::run(command)?,
            Self::Title(command) => title::run(command)?,
            Self::Vibe(command) => vibe::run(command)?,
            Self::Peer(command) => peer::run(command)?,
            Self::Sweep(args) => sweep::run(args).await?,
            Self::Bg(command) => return bg::run(command),
        }
        Ok(None)
    }
}

fn print_agent_help(
    args: &AgentHelpArgs,
    output: &mut impl std::io::Write,
) -> anyhow::Result<Option<i32>> {
    if !args.commands.is_empty() {
        return print_requested_command_help(&args.commands);
    }

    let mut command = agent_help_command(args.all);
    let agent = command
        .find_subcommand_mut("agent")
        .ok_or_else(|| anyhow::anyhow!("agent command is not registered"))?;
    agent.write_help(output)?;
    Ok(Some(0))
}

fn print_requested_command_help(commands: &[String]) -> anyhow::Result<Option<i32>> {
    let mut command = Cli::command();
    let mut arguments = vec!["a".to_owned(), "agent".to_owned()];
    arguments.extend(commands.iter().cloned());
    arguments.push("--help".to_owned());

    let error = command
        .try_get_matches_from_mut(arguments)
        .err()
        .ok_or_else(|| anyhow::anyhow!("help request did not produce a clap error"))?;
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
                .after_help(None::<String>)
        });
    }
    command
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;
    use indoc::indoc;
    use rstest::rstest;

    use crate::cli::Cli;

    use super::{AgentCommands, AgentHelpArgs, agent_help_command, print_agent_help};

    #[test]
    fn agent_help_lists_common_commands() {
        assert_eq!(
            render_agent_help(false),
            indoc! {"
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
                  -h, --help
                          Print help (see a summary with '-h')

                Run 'a agent help --all' to list all public commands.
            "},
        );
    }

    #[test]
    fn agent_help_all_lists_all_public_commands() {
        assert_eq!(
            render_agent_help(true),
            indoc! {"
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
                  vibe        Enable, disable, or check vibe mode for the calling session tree
                  peer        Resolve SendMessage target names for related Claude Code sessions
                  sweep       Pause idle sessions and close those with merged pull requests
                  bg          Run a command in the background and notify this session when it finishes

                Options:
                  -h, --help
                          Print help (see a summary with '-h')
            "},
        );
    }

    #[rstest]
    #[case::codex("codex")]
    #[case::current("current")]
    #[case::crit("crit")]
    #[case::web_ui("web-ui")]
    #[case::status("status")]
    #[case::proposal("proposal")]
    #[case::todo("todo")]
    #[case::message("message")]
    #[case::transcript("transcript")]
    #[case::title("title")]
    #[case::vibe("vibe")]
    #[case::peer("peer")]
    #[case::sweep("sweep")]
    #[case::background("bg")]
    fn more_commands_are_hidden_by_default_and_visible_with_all(#[case] name: &str) {
        let visibility = |all| {
            agent_help_command(all)
                .find_subcommand("agent")
                .and_then(|agent| agent.find_subcommand(name))
                .map(|command| command.is_hide_set())
        };

        assert_eq!(
            (visibility(false), visibility(true)),
            (Some(true), Some(false))
        );
    }

    #[rstest]
    #[case::nested_command(vec!["peer".to_owned(), "notify".to_owned()], false, 0)]
    #[case::command_takes_precedence_over_all(
        vec!["peer".to_owned(), "notify".to_owned()],
        true,
        0,
    )]
    #[case::unknown_command(vec!["missing".to_owned()], false, 2)]
    #[tokio::test]
    async fn help_command_returns_the_requested_help_exit_code(
        #[case] commands: Vec<String>,
        #[case] all: bool,
        #[case] expected: i32,
    ) {
        let result = AgentCommands::Help(AgentHelpArgs { all, commands })
            .run()
            .await;

        assert_eq!(
            result.expect("help should return an exit code"),
            Some(expected)
        );
    }

    fn render_agent_help(all: bool) -> String {
        let mut output = Vec::new();
        print_agent_help(
            &AgentHelpArgs {
                all,
                commands: Vec::new(),
            },
            &mut output,
        )
        .expect("agent help should render");
        String::from_utf8(output).expect("agent help should be UTF-8")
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
