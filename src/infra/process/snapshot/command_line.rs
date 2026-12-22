use std::collections::HashMap;
use std::path::Path;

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
