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
pub use crit::CritCommands;
pub use focus::FocusArgs;
pub use generate_title_detached::GenerateTitleDetachedArgs;
pub use hook::HookArgs;
pub use hook::permission_notification::DelayedPermissionNotificationArgs;
pub use list::ListArgs;
pub use mark_read::MarkReadArgs;
pub use message_link::{MessageCommands, MessageLinkArgs};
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

    /// Wake an idle Codex parent after a subagent turn completes
    #[command(name = "codex-subagent-stop")]
    CodexSubagentStop(CodexSubagentStopArgs),

    /// Internal: wait for a Codex subagent turn and queue a wake for its idle parent.
    #[command(name = "codex-subagent-stop-worker", hide = true)]
    CodexSubagentStopWorker(CodexSubagentStopWorkerArgs),

    /// Delete merged or closed worktrees
    Clean(CleanArgs),

    /// Archive sessions with missing tmux panes or working directories and withdraw unanswered to-dos and proposals
    #[command(name = "cleanup-stale-sessions")]
    CleanupStaleSessions,

    /// Safely close an agent session and its tmux pane
    #[command(visible_alias = "c")]
    Close(CloseArgs),

    /// Associate crit reviews with agent sessions and open them in tmux floating panes
    #[command(subcommand)]
    Crit(CritCommands),

    /// Register named local web interfaces with agent sessions
    #[command(name = "web-ui", subcommand)]
    WebUi(WebUiCommands),

    /// Record Claude Code session events (called from hooks)
    Hook(HookArgs),

    /// Attribute AI-created Git commits when explicitly wired into provider and Git hooks
    #[command(subcommand)]
    Attribution(AttributionCommands),

    /// Internal: send a delayed permission notification after the
    /// request remains unresolved through the grace period.
    #[command(name = "permission-notification", hide = true)]
    PermissionNotification(DelayedPermissionNotificationArgs),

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

    /// Mark the pane's Claude Code session as read (wire from tmux pane-focus-in)
    #[command(name = "mark-read")]
    MarkRead(MarkReadArgs),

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

    /// Record Claude Code status-line usage for watch-web
    #[command(subcommand)]
    Usage(usage::UsageCommands),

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

    /// Save/restore session IDs for tmux-resurrect integration
    #[command(subcommand)]
    Resurrect(ResurrectCommands),

    /// Resolve SendMessage target names for related Claude Code sessions
    #[command(subcommand)]
    Peer(PeerCommands),

    /// Pause idle sessions and close those with merged pull requests
    Sweep(SweepArgs),

    /// Run a command in the background and notify this session when it finishes
    #[command(subcommand)]
    Bg(BgCommands),

    /// Schedule a `/compact` for an idle session while the prompt cache is warm.
    #[command(name = "auto-compact")]
    AutoCompact(AutoCompactArgs),

    /// Print status symbols for the Claude Code sessions in a tmux window
    #[command(name = "window-status")]
    WindowStatus(WindowStatusArgs),

    /// Print `1` when the tmux pane carries a Paused Claude Code session,
    /// the empty string otherwise.
    #[command(name = "pane-has-paused")]
    PaneHasPaused(HasPausedArgs),

    /// Internal: non-interactive batch worktree cleanup for `agent watch`.
    #[command(name = "clean-detached", hide = true)]
    CleanDetached(CleanDetachedArgs),

    /// Internal: non-interactive title generation for `agent watch`'s Ctrl+g.
    #[command(name = "generate-title-detached", hide = true)]
    GenerateTitleDetached(GenerateTitleDetachedArgs),

    /// Internal: archive a Codex thread after worktree cleanup exits.
    #[command(name = "archive-detached", hide = true)]
    ArchiveDetached(ArchiveDetachedArgs),

    /// Internal: best-effort tq session archiving, spawned detached when a
    /// session is confirmed Ended so a slow/unreachable tq never blocks an
    /// agent process exit.
    #[command(name = "archive-tq-session-detached", hide = true)]
    ArchiveTqSessionDetached(ArchiveTqSessionDetachedArgs),

    /// Internal: send a rendered notification to a delegate's parent.
    #[command(
        name = "parent-notification",
        alias = "unreported-stop-notification",
        hide = true
    )]
    ParentNotification(ParentNotificationArgs),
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
            Self::CodexSubagentStop(args) => codex_subagent_stop::run(args)?,
            Self::CodexSubagentStopWorker(args) => codex_subagent_stop::run_worker(args)?,
            Self::Clean(args) => clean::run(args).await?,
            Self::CleanupStaleSessions => cleanup_stale_sessions::run()?,
            Self::Close(args) => close::run(args).await?,
            Self::Crit(command) => crit::run(command)?,
            Self::WebUi(command) => web_ui::run(command)?,
            Self::Hook(args) => hook::run(args)?,
            Self::Attribution(command) => attribution::run(command)?,
            Self::PermissionNotification(args) => hook::permission_notification::run(args)?,
            Self::List(args) => list::run(args)?,
            Self::Watch(args) => watch::run(args)?,
            Self::WatchWeb(args) => watch_web::run(args).await?,
            Self::Focus(args) => focus::run(args)?,
            Self::MarkRead(args) => mark_read::run(args)?,
            Self::Status(command) => status::run(command)?,
            Self::Proposal(command) => {
                let stdout = std::io::stdout();
                proposal::run(command, &mut stdout.lock())?;
            }
            Self::Todo(command) => todo::run(command)?,
            Self::Message(command) => message_link::run(command)?,
            Self::Transcript(command) => transcript::run(command)?,
            Self::Usage(command) => usage::run(command)?,
            Self::Title(command) => title::run(command)?,
            Self::WorkType(command) => work_type_cmd::run(command)?,
            Self::Profile(command) => profile::run(command)?,
            Self::Vibe(command) => vibe::run(command)?,
            Self::Resume(args) => resume::run(args)?,
            Self::Resurrect(cmd) => resurrect::run(cmd)?,
            Self::Peer(cmd) => peer::run(cmd)?,
            Self::Sweep(args) => sweep::run(args).await?,
            Self::Bg(cmd) => return bg::run(cmd),
            Self::AutoCompact(args) => auto_compact::run(args).await?,
            Self::WindowStatus(args) => window_status::run(args)?,
            Self::PaneHasPaused(args) => pane::status::run(args)?,
            Self::CleanDetached(args) => clean_detached::run(args).await?,
            Self::GenerateTitleDetached(args) => generate_title_detached::run(args)?,
            Self::ArchiveDetached(args) => archive_detached::run(args)?,
            Self::ArchiveTqSessionDetached(args) => archive_tq_session_detached::run(args)?,
            Self::ParentNotification(args) => parent_notification::run(args)?,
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
