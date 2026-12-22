use std::collections::HashMap;
use std::path::Path;

const SHORT_OPTIONS_WITH_VALUES: &[&str] = &["-c", "-i", "-m", "-p", "-s", "-C", "-a"];
const LONG_OPTIONS_WITH_VALUES: &[&str] = &[
    "--config",
    "--enable",
    "--disable",
    "--remote",
    "--remote-auth-token-env",
    "--image",
    "--model",
    "--local-provider",
    "--profile",
    "--sandbox",
    "--cd",
    "--add-dir",
    "--ask-for-approval",
];
const CODEX_SUBCOMMANDS: &[&str] = &[
    "agents",
    "exec",
    "e",
    "review",
    "login",
    "logout",
    "mcp",
    "plugin",
    "app-server",
    "remote-control",
    "app",
    "completion",
    "update",
    "doctor",
    "sandbox",
    "debug",
    "apply",
    "a",
    "resume",
    "queue",
    "archive",
    "delete",
    "migrate-rollouts",
    "migrate-nfs-db",
    "unarchive",
    "fork",
    "cloud",
    "features",
    "help",
];

pub(super) fn is_codex_exec_command_line(command_line: &str) -> bool {
    let mut args = command_line.split_whitespace();
    let Some(executable) = args.next() else {
        return false;
    };
    if Path::new(executable)
        .file_name()
        .and_then(|name| name.to_str())
        != Some("codex")
    {
        return false;
    }

    // `ps` flattens argv, so config values containing spaces can span tokens.
    let mut config_value_may_continue = false;
    while let Some(argument) = args.next() {
        if argument == "--" {
            return false;
        }
        if !argument.starts_with('-') {
            if argument == "exec" || argument == "e" {
                return true;
            }
            if CODEX_SUBCOMMANDS.contains(&argument) || !config_value_may_continue {
                return false;
            }
            continue;
        }

        if argument.starts_with("--") {
            let option = argument
                .split_once('=')
                .map_or(argument, |(option, _)| option);
            if LONG_OPTIONS_WITH_VALUES.contains(&option) {
                config_value_may_continue |= option == "--config";
                if !argument.contains('=') {
                    let _ = args.next();
                }
            }
            continue;
        }

        if let Some(option) = SHORT_OPTIONS_WITH_VALUES
            .iter()
            .find(|option| argument == **option)
        {
            config_value_may_continue |= *option == "-c";
            let _ = args.next();
            continue;
        }
        if let Some(option) = SHORT_OPTIONS_WITH_VALUES
            .iter()
            .find(|option| argument.starts_with(**option))
        {
            config_value_may_continue |= *option == "-c";
        }
    }
    false
}

pub(super) fn parse_ps_args_output(text: &str) -> HashMap<u32, String> {
    text.lines()
        .filter_map(|line| {
            let mut columns = line.split_whitespace();
            let pid = columns.next()?.parse::<u32>().ok()?;
            let args = columns.collect::<Vec<_>>().join(" ");
            (!args.is_empty()).then_some((pid, args))
        })
        .collect()
}

pub(super) fn resume_process_key(command_line: &str) -> Option<((String, String), bool)> {
    let args = command_line.split_whitespace().collect::<Vec<_>>();
    let executable = *args.first()?;
    let process_name = Path::new(executable).file_name()?.to_str()?;
    let (resume_command, session_id, forked) = match process_name {
        "claude" => ("--resume", *args.get(2)?, args.contains(&"--fork-session")),
        "codex" => ("resume", *args.get(2)?, false),
        _ => return None,
    };
    (args.get(1).copied() == Some(resume_command))
        .then(|| ((process_name.to_string(), session_id.to_string()), forked))
}
