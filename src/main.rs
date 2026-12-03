use anyhow::Result;
use armyknife::cli::{Cli, Commands};
use armyknife::commands::agent::{AgentCommands, BgCommands};
use armyknife::shared;
use armyknife::shared::update;
use clap::{CommandFactory, Parser};
use clap_complete::aot::generate;
use std::sync::atomic::{AtomicBool, Ordering};

static PANIC_RECORDED: AtomicBool = AtomicBool::new(false);

#[tokio::main]
async fn main() {
    shared::log::init();
    install_panic_hook();
    match run().await {
        Ok((mode, track_exit)) => {
            if track_exit {
                record_exit_mode(&mode);
            }
            match mode {
                ExitMode::Immediate => std::process::exit(0),
                ExitMode::ImmediateWithCode(code) => std::process::exit(code),
                ExitMode::RuntimeShutdown => {}
            }
        }
        Err(e) => {
            eprintln!("Error: {e:?}");
            let error = format!("{e:#}");
            shared::update::record_process_exit(env!("CARGO_PKG_VERSION"), Some(&error));
            std::process::exit(1);
        }
    }
}

fn install_panic_hook() {
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let message = panic_info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| {
                panic_info
                    .payload()
                    .downcast_ref::<String>()
                    .map(String::as_str)
            })
            .unwrap_or("non-string panic payload");
        let error = format!("panic: {message}");
        if should_record_panic(&PANIC_RECORDED) {
            shared::update::record_process_exit(env!("CARGO_PKG_VERSION"), Some(&error));
        }
        previous_hook(panic_info);
    }));
}

fn should_record_panic(recorded: &AtomicBool) -> bool {
    !recorded.swap(true, Ordering::Relaxed)
}

fn record_exit_mode(mode: &ExitMode) {
    let error = exit_error(mode);
    shared::update::record_process_exit(env!("CARGO_PKG_VERSION"), error.as_deref());
}

fn exit_error(mode: &ExitMode) -> Option<String> {
    match mode {
        ExitMode::ImmediateWithCode(_) => None,
        ExitMode::RuntimeShutdown | ExitMode::Immediate => None,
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
                | Commands::RollbackWorker
                | Commands::Completions { .. }
                | Commands::Doctor(_)
                | Commands::Agent(AgentCommands::Current(_))
                | Commands::Agent(AgentCommands::Attribution(_))
                | Commands::Agent(AgentCommands::ArchiveDetached(_))
                | Commands::Agent(AgentCommands::Bg(BgCommands::ReminderHook(_)))
                | Commands::Agent(AgentCommands::Hook(_))
        )
}

async fn run() -> Result<(ExitMode, bool)> {
    let Cli { command } = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            shared::update::record_process_exit(env!("CARGO_PKG_VERSION"), None);
            error.exit();
        }
    };
    let exit_mode = exit_mode(&command);
    let track_exit = !matches!(&command, Commands::RollbackWorker);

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
                return Ok((ExitMode::ImmediateWithCode(code), track_exit));
            }
        }
        Commands::Ai(ai_cmd) => ai_cmd.run().await?,
        Commands::Config(config_cmd) => config_cmd.run().await?,
        Commands::Doctor(args) => armyknife::commands::doctor::run(&args)?,
        Commands::Gh(gh_cmd) => gh_cmd.run().await?,
        Commands::NameBranch(args) => args.run()?,
        Commands::Update(args) => update::do_update(&args)?,
        Commands::RollbackWorker => update::run_rollback_worker(),
        Commands::Completions { shell } => {
            let mut cmd = Cli::command();
            generate(shell, &mut cmd, "a", &mut std::io::stdout());
        }
    }

    Ok((exit_mode, track_exit))
}

#[cfg(test)]
mod tests {
    use super::{
        Cli, Commands, ExitMode, exit_error, exit_mode, should_auto_update_for_build,
        should_record_panic,
    };
    use armyknife::commands::agent::{AgentCommands, WatchArgs};
    use clap::Parser;
    use rstest::rstest;
    use std::sync::atomic::AtomicBool;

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
    #[case::normal_shutdown(ExitMode::RuntimeShutdown, None)]
    #[case::immediate_success(ExitMode::Immediate, None)]
    #[case::immediate_zero_code(ExitMode::ImmediateWithCode(0), None)]
    #[case::immediate_failure_code(ExitMode::ImmediateWithCode(1), None)]
    #[case::immediate_special_code(ExitMode::ImmediateWithCode(2), None)]
    fn classifies_immediate_exit_codes_as_successes(
        #[case] mode: ExitMode,
        #[case] expected_error: Option<String>,
    ) {
        assert_eq!(exit_error(&mode), expected_error);
    }

    #[test]
    fn records_only_the_first_panic_in_a_process() {
        let recorded = AtomicBool::new(false);

        assert_eq!(
            (
                should_record_panic(&recorded),
                should_record_panic(&recorded),
            ),
            (true, false),
        );
    }

    #[rstest]
    #[case::release_config_command(&["a", "config", "get", "sample"], true, true)]
    #[case::development_config_command(&["a", "config", "get", "sample"], false, false)]
    #[case::release_agent_hook(&["a", "agent", "hook", "stop"], true, false)]
    #[case::release_update_command(&["a", "update"], true, false)]
    #[case::release_rollback_worker(&["a", "rollback-worker"], true, false)]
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
