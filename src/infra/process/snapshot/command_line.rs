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
/// Returns whether the arguments following `codex` select its exec command.
pub(super) fn is_codex_exec_args<'a>(mut args: impl Iterator<Item = &'a str>) -> bool {
    while let Some(argument) = args.next() {
        if argument == "--" {
            return false;
        }
        if !argument.starts_with('-') {
            return argument == "exec" || argument == "e";
        }
        // `--option=value` and `-ovalue` carry their value, so only the bare option takes the next argument.
        if LONG_OPTIONS_WITH_VALUES.contains(&argument)
            || SHORT_OPTIONS_WITH_VALUES.contains(&argument)
        {
            let _ = args.next();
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
