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
pub(crate) mod work_type_cmd;
pub(crate) mod work_types;

use clap::Subcommand;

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
pub use work_type_cmd::WorkTypeCommands;

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum AgentCommands {
    /// Start a Claude Code session in a new worktree
    New(NewArgs),

    /// Start Codex and bind its thread ID to the current tmux pane
    Codex(CodexArgs),

    /// Print the current agent engine as JSON
    Current(current::CurrentArgs),

    /// Delete merged or closed worktrees
    Clean(CleanArgs),

    /// Safely close an agent session and its tmux pane
    #[command(visible_alias = "c")]
    Close(CloseArgs),

    /// Associate crit reviews with agent sessions and open them in tmux floating panes
    #[command(subcommand)]
    Crit(CritCommands),

    /// Register named local web interfaces with agent sessions
    #[command(name = "web-ui", subcommand)]
    WebUi(WebUiCommands),

    /// Provider hook commands and hook event handling
    #[command(hide = true)]
    Hook(HookNamespaceArgs),

    /// List Claude Code sessions
    #[command(visible_alias = "ls")]
    List(ListArgs),

    /// Watch Claude Code sessions in real-time (TUI)
    Watch(WatchArgs),

    /// Start the local web UI for watching agent sessions
    #[command(name = "watch-web")]
    WatchWeb(WatchWebArgs),

    /// Focus on a Claude Code session's tmux pane
    Focus(FocusArgs),

    /// Set the calling session's reason for stopping
    #[command(subcommand)]
    Status(StatusCommands),

    /// Record structured proposals for watch-web
    #[command(subcommand)]
    Proposal(ProposalCommands),

    /// Record user tasks for watch-web
    #[command(subcommand)]
    Todo(TodoCommands),

    /// Print a link to a message in the calling session
    #[command(name = "message", subcommand)]
    Message(message_link::MessageCommands),

    /// Reduce the size of a Claude Code transcript
    #[command(subcommand)]
    Transcript(TranscriptCommands),

    /// Set the calling session's title
    #[command(subcommand)]
    Title(TitleCommands),
    /// Set, clear, or inspect a session's work type
    #[command(name = "work-type", subcommand)]
    WorkType(WorkTypeCommands),
    /// Select a launch profile and inspect its type settings
    #[command(subcommand)]
    Profile(ProfileCommands),

    /// Enable, disable, or check vibe mode for the calling session tree
    #[command(subcommand)]
    Vibe(VibeCommands),

    /// Resume a Claude Code session from tmux pane's user option
    #[command(visible_alias = "r")]
    Resume(ResumeArgs),

    /// Resolve SendMessage target names for related Claude Code sessions
    #[command(subcommand)]
    Peer(PeerCommands),

    /// Pause idle sessions and close those with merged pull requests
    Sweep(SweepArgs),

    /// Run a command in the background and notify this session when it finishes
    #[command(subcommand)]
    Bg(BgCommands),

    /// Tmux integration commands
    #[command(hide = true, subcommand)]
    Tmux(TmuxCommands),

    /// Internal commands used by armyknife and provider integrations
    #[command(hide = true, subcommand)]
    Internal(InternalCommands),

    #[command(flatten)]
    Compatibility(CompatCommands),
}

impl AgentCommands {
    pub async fn run(&self) -> anyhow::Result<Option<i32>> {
        match self {
            Self::New(args) => new::run(args)?,
            Self::Codex(args) => codex::run(args)?,
            Self::Current(_) => {
                let output = current::run(&current::ProcessContext);
                if let Some(stdout) = output.stdout {
                    println!("{stdout}");
                }
                return Ok(Some(output.exit_code));
            }
            Self::Clean(args) => clean::run(args).await?,
            Self::Close(args) => close::run(args).await?,
            Self::Crit(command) => crit::run(command)?,
            Self::WebUi(command) => web_ui::run(command)?,
            Self::Hook(args) => namespaces::run_hook(args)?,
            Self::List(args) => list::run(args)?,
            Self::Watch(args) => watch::run(args)?,
            Self::WatchWeb(args) => watch_web::run(args).await?,
            Self::Focus(args) => focus::run(args)?,
            Self::Status(command) => status::run(command)?,
            Self::Proposal(command) => {
                let stdout = std::io::stdout();
                proposal::run(command, &mut stdout.lock())?;
            }
            Self::Todo(command) => todo::run(command)?,
            Self::Message(command) => message_link::run(command)?,
            Self::Transcript(command) => transcript::run(command)?,
            Self::Title(command) => title::run(command)?,
            Self::WorkType(command) => work_type_cmd::run(command)?,
            Self::Profile(command) => profile::run(command)?,
            Self::Vibe(command) => vibe::run(command)?,
            Self::Resume(args) => resume::run(args)?,
            Self::Peer(cmd) => peer::run(cmd)?,
            Self::Sweep(args) => sweep::run(args).await?,
            Self::Bg(cmd) => return bg::run(cmd),
            Self::Tmux(command) => namespaces::run_tmux(command)?,
            Self::Internal(command) => namespaces::run_internal(command).await?,
            Self::Compatibility(command) => command.run().await?,
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use crate::cli::Cli;

    #[test]
    fn decision_subcommand_is_not_registered() {
        let mut command = Cli::command();
        let decision = command
            .find_subcommand_mut("agent")
            .and_then(|agent| agent.find_subcommand("decision"));

        assert_eq!(decision.map(|subcommand| subcommand.get_name()), None);
    }
}
