use anyhow::Result;
use armyknife::cli::{Cli, Commands};
use armyknife::commands::agent::{
    AgentCommands, BgCommands, CompatCommands, HookCommands, InternalCommands, MoreCommands,
    is_caller_target_error,
};
use armyknife::shared;
use armyknife::shared::update;
use clap::{ArgMatches, Command, CommandFactory, FromArgMatches};
use clap_complete::aot::generate;
use futures_util::FutureExt;
use std::any::Any;
use std::future::Future;

#[tokio::main]
async fn main() {
    if let Err(payload) = catch_unwind(main_inner()).await {
        let message = panic_payload_message(&*payload);
        shared::run_journal::finish_panic(message);
        shared::run_journal::restore_default_signal_handlers();
        std::panic::resume_unwind(payload);
    }
}

async fn main_inner() {
    shared::log::init();
    shared::update::record_active_install_location();
    shared::update::ensure_guard_for_current_version();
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
            error.exit();
        }
    };
    let watch_web = matches!(&command, Commands::Agent(AgentCommands::WatchWeb(_)));
    shared::run_journal::install_signal_handlers(watch_web);
    shared::run_journal::start(&command_kind);
    match run(command).await {
        Ok(mode) => match mode {
            ExitMode::Immediate => {
                shared::run_journal::finish_exit_code(0);
                std::process::exit(0)
            }
            ExitMode::ImmediateWithCode(code) => {
                shared::run_journal::finish_exit_code(code);
                std::process::exit(code)
            }
            ExitMode::RuntimeShutdown => {
                shared::run_journal::finish_success();
                shared::run_journal::restore_default_signal_handlers();
            }
        },
        Err(e) => {
            eprintln!("Error: {e:?}");
            if is_caller_target_error(&e) {
                shared::run_journal::finish_caller_error(&e);
            } else {
                shared::run_journal::finish_error(&e);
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
    let skip_for_agent_command = match command {
        Commands::Agent(AgentCommands::Hook(args)) => {
            args.legacy_event.is_some()
                || args.command.is_none()
                || matches!(
                    &args.command,
                    Some(HookCommands::Event(_) | HookCommands::Attribution(_))
                )
        }
        Commands::Agent(AgentCommands::Compatibility(CompatCommands::Attribution(_)))
        | Commands::Agent(AgentCommands::Compatibility(CompatCommands::ArchiveDetached(_)))
        | Commands::Agent(AgentCommands::Internal(InternalCommands::ArchiveDetached(_))) => true,
        _ => false,
    };

    release_build
        && !skip_for_agent_command
        && !matches!(
            command,
            Commands::Update(_)
                | Commands::UpdateGuard
                | Commands::Completions { .. }
                | Commands::Doctor(_)
                | Commands::Agent(AgentCommands::Help(_))
                | Commands::Agent(AgentCommands::More(MoreCommands::Current(_)))
                | Commands::Agent(AgentCommands::More(MoreCommands::Bg(
                    BgCommands::ReminderHook(_),
                )))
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

async fn run(command: Commands) -> Result<ExitMode> {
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
        Commands::UpdateGuard => update::run_update_guard(),
        Commands::Completions { shell } => {
            let mut cmd = Cli::command();
            add_agent_help_completion_candidates(&mut cmd);
            generate(shell, &mut cmd, "a", &mut std::io::stdout());
        }
    }

    Ok(exit_mode)
}

fn add_agent_help_completion_candidates(command: &mut Command) {
    let Some(agent) = command.find_subcommand("agent") else {
        return;
    };
    if agent.find_subcommand("help").is_none() {
        return;
    }

    // AOT completion includes hidden subcommands, so mirror the candidates offered by `agent`.
    let candidates = agent
        .get_subcommands()
        .flat_map(|subcommand| subcommand.get_name_and_visible_aliases())
        .map(|name| clap::builder::PossibleValue::new(name.to_owned()))
        .collect::<Vec<_>>();

    *command = command.clone().mut_subcommand("agent", |agent| {
        agent.mut_subcommand("help", |help| {
            help.mut_arg("commands", |arg| {
                arg.value_parser(clap::builder::PossibleValuesParser::new(candidates))
            })
        })
    });
}

#[cfg(test)]
mod tests {
    use super::{
        Cli, Commands, ExitMode, add_agent_help_completion_candidates, catch_unwind, exit_mode,
        panic_payload_message, parse_command_from, should_auto_update_for_build,
    };
    use armyknife::commands::agent::{AgentCommands, WatchArgs};
    use clap::{Command, CommandFactory, Parser};
    use rstest::rstest;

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

    #[rstest]
    #[case::release_config_command(&["a", "config", "get", "sample"], true, true)]
    #[case::development_config_command(&["a", "config", "get", "sample"], false, false)]
    #[case::release_legacy_agent_hook(&["a", "agent", "hook", "stop"], true, false)]
    #[case::release_legacy_agent_hook_engine_first(&["a", "agent", "hook", "--engine", "codex", "stop"], true, false)]
    #[case::release_namespaced_agent_hook(&["a", "agent", "hook", "event", "stop"], true, false)]
    #[case::release_legacy_attribution(&["a", "agent", "attribution", "pre-tool-use", "claude-code"], true, false)]
    #[case::release_namespaced_attribution(&["a", "agent", "hook", "attribution", "pre-tool-use", "claude-code"], true, false)]
    #[case::release_legacy_archive(&["a", "agent", "archive-detached", "--thread-id", "sample-thread", "--parent-pid", "42"], true, false)]
    #[case::release_namespaced_archive(&["a", "agent", "internal", "archive-detached", "--thread-id", "sample-thread", "--parent-pid", "42"], true, false)]
    #[case::release_update_command(&["a", "update"], true, false)]
    #[case::release_update_guard(&["a", "update-guard"], true, false)]
    #[case::agent_help(&["a", "agent", "help"], true, false)]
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
    #[case::namespaced_hook_name(&["a", "agent", "hook", "event", "stop"], "agent hook event")]
    #[case::legacy_hook_name(&["a", "agent", "hook", "stop"], "agent hook")]
    #[case::legacy_attribution_name(&["a", "agent", "attribution", "pre-tool-use", "codex"], "agent attribution pre-tool-use")]
    #[case::namespaced_attribution_name(&["a", "agent", "hook", "attribution", "pre-tool-use", "codex"], "agent hook attribution pre-tool-use")]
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

    #[rstest]
    #[case::agent_help_candidates(
        Cli::command(),
        Some(vec![
            "new",
            "resume",
            "r",
            "close",
            "c",
            "list",
            "ls",
            "focus",
            "watch",
            "watch-web",
            "clean",
            "profile",
            "help",
            "codex",
            "current",
            "crit",
            "web-ui",
            "status",
            "proposal",
            "todo",
            "message",
            "transcript",
            "title",
            "work-type",
            "vibe",
            "peer",
            "sweep",
            "bg",
            "hook",
            "tmux",
            "internal",
            "codex-subagent-stop",
            "cleanup-stale-sessions",
            "attribution",
            "permission-notification",
            "usage",
            "mark-read",
            "resurrect",
            "auto-compact",
            "window-status",
            "pane-has-paused",
            "clean-detached",
            "generate-title-detached",
            "archive-detached",
            "archive-tq-session-detached",
            "parent-notification",
            "codex-subagent-stop-worker",
        ])
    )]
    #[case::no_agent_command(Command::new("a"), None)]
    #[case::agent_without_help_command(
        Command::new("a").subcommand(Command::new("agent")),
        None
    )]
    fn help_command_completion_candidates_match_agent_subcommands(
        #[case] mut command: Command,
        #[case] expected: Option<Vec<&str>>,
    ) {
        add_agent_help_completion_candidates(&mut command);

        let actual = command
            .find_subcommand("agent")
            .and_then(|agent| agent.find_subcommand("help"))
            .and_then(|help| {
                help.get_arguments()
                    .find(|argument| argument.get_id().as_str() == "commands")
            })
            .and_then(|argument| argument.get_value_parser().possible_values())
            .map(|values| {
                values
                    .map(|value| value.get_name().to_owned())
                    .collect::<Vec<_>>()
            });
        let expected =
            expected.map(|names| names.into_iter().map(str::to_owned).collect::<Vec<_>>());

        assert_eq!(actual, expected);
    }
}
