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

    /// Chains armyknife (PID 10) to `init` through `ancestors`, listed
    /// outermost first.
    fn process_chain(ancestors: Vec<Vec<&str>>) -> HashMap<u32, ProcessInfo> {
        std::iter::once(vec!["armyknife"])
            .chain(ancestors.into_iter().rev())
            .chain([vec!["init"]])
            .zip(10..)
            .map(|(argv, pid)| {
                let argv = argv.into_iter().map(str::to_string).collect();
                let parent_pid = pid + 1;
                (pid, ProcessInfo { parent_pid, argv })
            })
            .collect()
    }

    #[rstest]
    #[case::exec(vec![vec!["codex", "exec", "prompt"]], true)]
    #[case::exec_alias(vec![vec!["codex", "e", "prompt"]], true)]
    #[case::config_before_exec(
        vec![vec!["codex", "-c", "feature.flag=true", "exec", "prompt"]],
        true
    )]
    #[case::config_value_with_spaces(
        vec![vec!["codex", "-c", "feature.flag=true extra", "exec", "prompt"]],
        true
    )]
    #[case::config_alias_before_exec(
        vec![vec!["codex", "--config", "feature.flag=true", "e", "prompt"]],
        true
    )]
    #[case::attached_option_value(vec![vec!["codex", "--model=sample-model", "exec"]], true)]
    #[case::executable_path_with_spaces(vec![vec!["/opt/Sample Tool/codex", "exec"]], true)]
    #[case::tui(vec![vec!["codex"]], false)]
    #[case::tui_with_options(
        vec![vec!["codex", "--model", "sample-model", "--no-alt-screen"]],
        false
    )]
    #[case::tui_prompt_mentions_exec(vec![vec!["codex", "please explain exec"]], false)]
    #[case::option_value_named_exec(
        vec![vec!["codex", "--model", "exec", "resume", "session-id"]],
        false
    )]
    #[case::resume(vec![vec!["codex", "resume", "session-id"]], false)]
    #[case::app_server(vec![vec!["codex", "app-server"]], false)]
    #[case::prompt_after_terminator(vec![vec!["codex", "--", "exec", "prompt"]], false)]
    #[case::not_codex(vec![vec!["sample-tool", "exec"]], false)]
    #[case::nearest_codex_decides(vec![vec!["codex", "exec", "prompt"], vec!["codex"]], false)]
    fn identifies_codex_exec_ancestor(#[case] ancestors: Vec<Vec<&str>>, #[case] expected: bool) {
        let processes = process_chain(ancestors);

        assert_eq!(
            has_codex_exec_ancestor_with(10, |pid| processes.get(&pid).cloned()),
            expected,
        );
    }
}
