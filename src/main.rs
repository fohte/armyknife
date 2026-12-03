use anyhow::Result;
use armyknife::cli::{Cli, Commands};
use armyknife::commands::agent::{AgentCommands, BgCommands};
use armyknife::shared;
use armyknife::shared::update;
use clap::{CommandFactory, Parser};
use clap_complete::aot::generate;

#[tokio::main]
async fn main() {
    shared::log::init();
    match run().await {
        Ok(ExitMode::Immediate) => std::process::exit(0),
        Ok(ExitMode::ImmediateWithCode(code)) => std::process::exit(code),
        Ok(ExitMode::RuntimeShutdown) => {}
        Err(e) => {
            eprintln!("Error: {e:?}");
            std::process::exit(1);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum ExitMode {
    RuntimeShutdown,
    Immediate,
    ImmediateWithCode(i32),
}

fn exit_mode(command: &Commands) -> ExitMode {
    match command {
        Commands::Agent(AgentCommands::Watch(_)) => ExitMode::Immediate,
        _ => ExitMode::RuntimeShutdown,
    }
}

fn should_auto_update(command: &Commands) -> bool {
    should_auto_update_for_build(command, shared::dirs::is_release_build())
}

fn should_auto_update_for_build(command: &Commands, release_build: bool) -> bool {
    release_build
        && !matches!(
            command,
            Commands::Update(_)
                | Commands::Completions { .. }
                | Commands::Doctor(_)
                | Commands::Agent(AgentCommands::Current(_))
                | Commands::Agent(AgentCommands::Attribution(_))
                | Commands::Agent(AgentCommands::ArchiveDetached(_))
                | Commands::Agent(AgentCommands::Bg(BgCommands::ReminderHook(_)))
                | Commands::Agent(AgentCommands::Hook(_))
        )
}

async fn run() -> Result<ExitMode> {
    let Cli { command } = Cli::parse();
    let exit_mode = exit_mode(&command);

    if should_auto_update(&command) {
        // Avoid running the updater twice when `a update` was requested,
        // and skip for completions to keep output clean.
        // Skip for `doctor` so the diagnostic snapshot reflects the current
        // binary rather than the post-update one.
        // Hooks run for every event, so they must not wait for a synchronous update.
        update::auto_update().await;
    }

    match command {
        Commands::Agent(agent_cmd) => {
            if let Some(code) = agent_cmd.run().await? {
                return Ok(ExitMode::ImmediateWithCode(code));
            }
        }
        Commands::Ai(ai_cmd) => ai_cmd.run().await?,
        Commands::Config(config_cmd) => config_cmd.run().await?,
        Commands::Doctor(args) => armyknife::commands::doctor::run(&args)?,
        Commands::Gh(gh_cmd) => gh_cmd.run().await?,
        Commands::NameBranch(args) => args.run()?,
        Commands::Update(args) => update::do_update(&args)?,
        Commands::Completions { shell } => {
            let mut cmd = Cli::command();
            generate(shell, &mut cmd, "a", &mut std::io::stdout());
        }
    }

    Ok(exit_mode)
}

#[cfg(test)]
mod tests {
    use super::{Cli, Commands, ExitMode, exit_mode, should_auto_update_for_build};
    use armyknife::commands::agent::{AgentCommands, WatchArgs};
    use clap::Parser;
    use rstest::rstest;

    #[rstest]
    #[case::agent_watch(
        Commands::Agent(AgentCommands::Watch(WatchArgs {})),
        ExitMode::Immediate
    )]
    #[case::other_command(
        Commands::Update(armyknife::cli::UpdateArgs {
            to: None,
            force: false,
        }),
        ExitMode::RuntimeShutdown
    )]
    fn test_exit_mode(#[case] command: Commands, #[case] expected: ExitMode) {
        assert_eq!(exit_mode(&command), expected);
    }

    #[rstest]
    #[case::release_config_command(&["a", "config", "get", "sample"], true, true)]
    #[case::development_config_command(&["a", "config", "get", "sample"], false, false)]
    #[case::release_agent_hook(&["a", "agent", "hook", "stop"], true, false)]
    #[case::release_update_command(&["a", "update"], true, false)]
    #[case::development_update_command(&["a", "update"], false, false)]
    fn test_should_auto_update(
        #[case] argv: &[&str],
        #[case] release_build: bool,
        #[case] expected: bool,
    ) {
        let command = Cli::try_parse_from(argv)
            .expect("command line should parse")
            .command;

        assert_eq!(
            should_auto_update_for_build(&command, release_build),
            expected
        );
    }

    #[test]
    fn update_parses_a_target_version_and_legacy_force_flag() {
        let command = Cli::try_parse_from(["a", "update", "--to", "0.0.0", "--force"])
            .expect("update options should parse")
            .command;

        assert!(
            command
                == Commands::Update(armyknife::cli::UpdateArgs {
                    to: Some("0.0.0".to_string()),
                    force: true,
                })
        );
    }
}
