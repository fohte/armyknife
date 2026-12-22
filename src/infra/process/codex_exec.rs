use std::collections::HashSet;

use super::{ProcessInfo, get_process_info};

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

/// Returns whether the nearest `codex` ancestor of `pid` is running its exec command.
/// Reads only the ancestor chain instead of spawning `ps` for the whole process table.
pub(crate) fn has_codex_exec_ancestor(pid: u32) -> bool {
    has_codex_exec_ancestor_with(pid, get_process_info)
}

fn has_codex_exec_ancestor_with(
    pid: u32,
    mut get_process_info: impl FnMut(u32) -> Option<ProcessInfo>,
) -> bool {
    let mut visited = HashSet::from([pid]);
    let mut next = get_process_info(pid).map(|info| info.parent_pid);
    while let Some(parent) = next.filter(|&parent| visited.insert(parent)) {
        let Some(info) = get_process_info(parent) else {
            break;
        };
        if info.name() == Some("codex") {
            return is_codex_exec_args(info.argv.iter().skip(1).map(String::as_str));
        }
        next = Some(info.parent_pid);
    }
    false
}

/// Returns whether the arguments following `codex` select its exec command.
fn is_codex_exec_args<'a>(mut args: impl Iterator<Item = &'a str>) -> bool {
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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use rstest::rstest;

    use super::has_codex_exec_ancestor_with;
    use crate::infra::process::ProcessInfo;

    /// Builds `(pid, parent_pid, argv)` rows into a process lookup.
    fn process_table(rows: &[(u32, u32, &[&str])]) -> HashMap<u32, ProcessInfo> {
        rows.iter()
            .map(|&(pid, parent_pid, argv)| {
                let argv = argv.iter().map(ToString::to_string).collect();
                (pid, ProcessInfo { parent_pid, argv })
            })
            .collect()
    }

    #[rstest]
    #[case::exec(&["codex", "exec", "prompt"], true)]
    #[case::exec_alias(&["codex", "e", "prompt"], true)]
    #[case::config_before_exec(&["codex", "-c", "feature.flag=true", "exec", "prompt"], true)]
    #[case::config_value_with_spaces(
        &["codex", "-c", "feature.flag=true extra", "exec", "prompt"],
        true
    )]
    #[case::config_alias_before_exec(
        &["codex", "--config", "feature.flag=true", "e", "prompt"],
        true
    )]
    #[case::attached_option_value(&["codex", "--model=sample-model", "exec"], true)]
    #[case::executable_path_with_spaces(&["/opt/Sample Tool/codex", "exec"], true)]
    #[case::tui(&["codex"], false)]
    #[case::tui_with_options(&["codex", "--model", "sample-model", "--no-alt-screen"], false)]
    #[case::tui_prompt_mentions_exec(&["codex", "please explain exec"], false)]
    #[case::option_value_named_exec(&["codex", "--model", "exec", "resume", "session-id"], false)]
    #[case::resume(&["codex", "resume", "session-id"], false)]
    #[case::app_server(&["codex", "app-server"], false)]
    #[case::prompt_after_terminator(&["codex", "--", "exec", "prompt"], false)]
    #[case::not_codex(&["sample-tool", "exec"], false)]
    fn identifies_codex_exec_ancestor(#[case] argv: &[&str], #[case] expected: bool) {
        let processes =
            process_table(&[(10, 1, &["init"]), (20, 10, argv), (30, 20, &["armyknife"])]);

        assert_eq!(
            has_codex_exec_ancestor_with(30, |pid| processes.get(&pid).cloned()),
            expected,
        );
    }

    #[test]
    fn uses_the_nearest_codex_ancestor() {
        let processes = process_table(&[
            (10, 1, &["init"]),
            (20, 10, &["codex", "exec", "prompt"]),
            (25, 20, &["codex"]),
            (30, 25, &["armyknife"]),
        ]);

        assert!(!has_codex_exec_ancestor_with(30, |pid| {
            processes.get(&pid).cloned()
        }));
    }
}
