use anyhow::Result;
use armyknife::cli::{Cli, Commands};
use armyknife::commands::agent::{AgentCommands, BgCommands};
use armyknife::shared;
use armyknife::shared::update;
use clap::{ArgMatches, Command, CommandFactory, FromArgMatches};
use clap_complete::aot::generate;
use futures_util::FutureExt;
use std::any::Any;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};

static PROCESS_FAILURE_RECORDED: AtomicBool = AtomicBool::new(false);

#[tokio::main]
async fn main() {
    if let Err(payload) = catch_unwind(main_inner()).await {
        let message = panic_payload_message(&*payload);
        shared::run_journal::finish_panic(message);
        if should_record_process_failure(&PROCESS_FAILURE_RECORDED) {
            shared::update::record_process_exit(env!("CARGO_PKG_VERSION"));
        }
        shared::run_journal::restore_default_signal_handlers();
        std::panic::resume_unwind(payload);
    }
}

async fn main_inner() {
    shared::log::init();
    shared::update::record_active_install_location();
    let (command, command_kind) = match parse_command() {
        Ok(parsed) => parsed,
        Err(error) => {
            shared::run_journal::install_signal_handlers(false);
            shared::run_journal::start("cli-parse");
            if matches!(
                error.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) {
                shared::run_journal::finish_success();
            } else {
                shared::run_journal::finish_usage(error.exit_code());
            }
            shared::update::record_process_exit(env!("CARGO_PKG_VERSION"));
            error.exit();
        }
    };
    let watch_web = matches!(&command, Commands::Agent(AgentCommands::WatchWeb(_)));
    shared::run_journal::install_signal_handlers(watch_web);
    shared::run_journal::start(&command_kind);
    match run(command).await {
        Ok((mode, track_exit)) => match mode {
            ExitMode::Immediate => {
                shared::run_journal::finish_exit_code(0);
                if track_exit {
                    record_successful_exit();
                }
                std::process::exit(0)
            }
            ExitMode::ImmediateWithCode(code) => {
                shared::run_journal::finish_exit_code(code);
                if track_exit {
                    shared::update::record_process_exit(env!("CARGO_PKG_VERSION"));
                }
                std::process::exit(code)
            }
            ExitMode::RuntimeShutdown => {
                shared::run_journal::finish_success();
                if track_exit {
                    record_successful_exit();
                }
                shared::run_journal::restore_default_signal_handlers();
            }
        },
        Err(e) => {
            eprintln!("Error: {e:?}");
            shared::run_journal::finish_error(&e);
            if should_record_process_failure(&PROCESS_FAILURE_RECORDED) {
                shared::update::record_process_exit(env!("CARGO_PKG_VERSION"));
            }
            std::process::exit(1);
        }
    }
}

fn panic_payload_message(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("non-string panic payload")
}

async fn catch_unwind<F>(future: F) -> std::thread::Result<F::Output>
where
    F: Future,
{
    std::panic::AssertUnwindSafe(future).catch_unwind().await
}

fn should_record_process_failure(recorded: &AtomicBool) -> bool {
    !recorded.swap(true, Ordering::Relaxed)
}

fn record_successful_exit() {
    shared::update::record_process_exit(env!("CARGO_PKG_VERSION"));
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

fn parse_command() -> std::result::Result<(Commands, String), clap::Error> {
    parse_command_from(Cli::command(), std::env::args_os())
}

fn parse_command_from<I, T>(
    command: Command,
    arguments: I,
) -> std::result::Result<(Commands, String), clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let matches = command.clone().try_get_matches_from(arguments)?;
    let mut command_names = Vec::new();
    collect_command_names(&command, &matches, &mut command_names);
    let cli = Cli::from_arg_matches(&matches)?;
    Ok((cli.command, command_names.join(" ")))
}

fn collect_command_names(command: &Command, matches: &ArgMatches, names: &mut Vec<String>) {
    if let Some((name, subcommand_matches)) = matches.subcommand()
        && let Some(subcommand) = command.find_subcommand(name)
    {
        names.push(subcommand.get_name().to_owned());
        collect_command_names(subcommand, subcommand_matches, names);
    }
}

async fn run(command: Commands) -> Result<(ExitMode, bool)> {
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
        Cli, Commands, ExitMode, catch_unwind, exit_mode, panic_payload_message,
        parse_command_from, should_auto_update_for_build, should_record_process_failure,
    };
    use armyknife::commands::agent::{AgentCommands, WatchArgs};
    use clap::{CommandFactory, Parser};
    use rstest::rstest;
    use std::sync::atomic::AtomicBool;

    #[tokio::test]
    async fn catches_main_future_panics_before_runtime_shutdown() {
        let result = catch_unwind(async {
            std::panic::panic_any(String::from("sample panic"));
        })
        .await;

        assert_eq!(
            result
                .err()
                .map(|payload| panic_payload_message(&*payload).to_owned()),
            Some("sample panic".to_owned()),
        );
    }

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

    #[test]
    fn records_only_the_first_failure_in_a_process() {
        let recorded = AtomicBool::new(false);

        assert_eq!(
            (
                should_record_process_failure(&recorded),
                should_record_process_failure(&recorded),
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

    #[rstest]
    #[case::canonical_agent_name(&["a", "agent", "peer", "list"], "agent peer list")]
    #[case::agent_alias(&["a", "cc", "peer", "list"], "agent peer list")]
    fn resolves_canonical_nested_command_names(#[case] argv: &[&str], #[case] expected: &str) {
        let arguments = argv
            .iter()
            .map(std::ffi::OsString::from)
            .collect::<Vec<_>>();
        let command_kind = parse_command_from(Cli::command(), arguments)
            .map(|(_, command_kind)| command_kind)
            .expect("nested command should parse");

        assert_eq!(command_kind, expected);
    }
}
