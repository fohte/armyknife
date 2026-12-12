use clap::{Parser, Subcommand};
use clap_complete::Shell;

use crate::commands::agent::AgentCommands;
use crate::commands::ai::AiCommands;
use crate::commands::config::ConfigCommands;
use crate::commands::doctor::DoctorArgs;
use crate::commands::gh::GhCommands;
use crate::commands::name_branch::NameBranchArgs;

#[derive(Parser)]
#[command(
    name = "armyknife",
    bin_name = "a",
    version,
    about,
    subcommand_required = true,
    arg_required_else_help = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(clap::Args, Clone, PartialEq, Eq)]
pub struct UpdateArgs {
    /// Switch to a kept or published version instead of the latest release.
    #[arg(long)]
    pub to: Option<String>,

    /// Skip the self-check for an explicit `--to` target.
    #[arg(long)]
    pub force: bool,
}

#[derive(Subcommand, Clone, PartialEq, Eq)]
pub enum Commands {
    /// AI-related tools
    #[command(subcommand)]
    Ai(AiCommands),

    /// Manage AI agent sessions
    // `cc` is kept as a hidden alias: dotfiles' hook/tmux configs invoke
    // `a cc ...` directly and are updated independently of armyknife.
    #[command(
        subcommand,
        alias = "cc",
        visible_alias = "ag",
        disable_help_subcommand = true,
        subcommand_help_heading = "Common commands",
        after_help = "Run 'a agent help --all' to list all public commands."
    )]
    Agent(AgentCommands),

    /// GitHub-related tools
    #[command(subcommand)]
    Gh(GhCommands),

    /// Configuration management
    #[command(subcommand)]
    Config(ConfigCommands),

    /// Generate a branch name from a description using AI
    NameBranch(NameBranchArgs),

    /// Check availability and versions of external tools armyknife depends on
    Doctor(DoctorArgs),

    /// Update to the latest version
    Update(UpdateArgs),

    /// Run the detached update guard from the previous kept version.
    #[command(name = "update-guard", hide = true)]
    UpdateGuard,

    /// Generate shell completion scripts
    Completions {
        /// Target shell
        #[arg(value_enum)]
        shell: Shell,
    },
}
