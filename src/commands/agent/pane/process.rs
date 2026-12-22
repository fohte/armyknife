//! Detects whether a tmux pane's process tree already has a live agent
//! (Claude Code or Codex) process running.

use std::collections::{HashSet, VecDeque};

use crate::commands::agent::types::Engine;
use crate::infra::process::{ProcessInfo, ProcessSnapshot};

/// Bound for the descendant walk that resolves whether an agent process
/// is already running in a pane. Same value `auto_compact::schedule` and
/// `sweep` use; a shell hosting an agent has at most a handful of children.
const MAX_DESCENDANT_NODES: usize = 64;

/// Returns whether `pane_pid`'s process tree -- the pane's own process or
/// any descendant -- currently has a running process for `engine`.
///
/// Fails closed: an unavailable `snapshot` (e.g. `ps` failed) is treated as
/// "has a live process" so callers do not mistake an unknown process tree for
/// an idle pane. Callers that need positive confirmation must handle snapshot
/// failure before calling this function.
pub fn pane_has_live_agent_process(
    pane_pid: u32,
    engine: Engine,
    snapshot: Option<&ProcessSnapshot>,
) -> bool {
    let Some(snapshot) = snapshot else {
        return true;
    };
    snapshot
        .find_self_or_descendant_by_command(pane_pid, engine.process_name(), MAX_DESCENDANT_NODES)
        .is_some()
}

/// Returns whether `pane_pid` or any of its descendants is running `engine`,
/// without spawning `ps`. Unlike [`pane_has_live_agent_process`], does not fail
/// closed: a process that cannot be inspected or listed counts as no agent.
pub(crate) fn pane_tree_has_agent_process(pane_pid: u32, engine: Engine) -> bool {
    pane_tree_has_agent_process_with(
        pane_pid,
        engine,
        crate::infra::process::get_process_info,
        crate::infra::process::child_pid_lookup(),
    )
}

fn pane_tree_has_agent_process_with(
    pane_pid: u32,
    engine: Engine,
    mut get_process_info: impl FnMut(u32) -> Option<ProcessInfo>,
    mut get_child_pids: impl FnMut(u32) -> Vec<u32>,
) -> bool {
    let mut queue = VecDeque::from([pane_pid]);
    for _ in 0..MAX_DESCENDANT_NODES {
        let Some(pid) = queue.pop_front() else {
            break;
        };
        // The agent can run below a process that cannot be inspected, such as a root-owned `login`.
        if get_process_info(pid).is_some_and(|info| info.name() == Some(engine.process_name())) {
            return true;
        }
        queue.extend(get_child_pids(pid));
    }
    false
}

/// Returns whether another agent process is between the hook and its pane process.
/// Stops at the pane because argv access can be restricted for its ancestors.
pub(crate) fn has_parent_agent_process(pid: u32, pane_pid: u32) -> Option<bool> {
    has_parent_agent_process_with(pid, pane_pid, crate::infra::process::get_process_info)
}

fn has_parent_agent_process_with(
    pid: u32,
    pane_pid: u32,
    mut get_process_info: impl FnMut(u32) -> Option<ProcessInfo>,
) -> Option<bool> {
    let mut current_pid = pid;
    let mut visited = HashSet::new();
    let mut agent_ancestor_count = 0;

    loop {
        if !visited.insert(current_pid) {
            break;
        }
        let Some(info) = get_process_info(current_pid) else {
            tracing::debug!(
                event = "agent.hook.pane_binding.ancestry_unavailable",
                pid,
                ancestor_pid = current_pid,
                "Could not inspect hook process ancestry"
            );
            return None;
        };
        if current_pid != pid && is_agent_process(&info) {
            agent_ancestor_count += 1;
        }
        if current_pid == pane_pid || info.parent_pid <= 1 || info.parent_pid == current_pid {
            break;
        }
        current_pid = info.parent_pid;
    }

    Some(agent_ancestor_count > 1)
}

fn is_agent_process(info: &ProcessInfo) -> bool {
    [Engine::Claude, Engine::Codex]
        .into_iter()
        .any(|engine| info.name() == Some(engine.process_name()))
}

#[cfg(test)]
mod tests {
    use super::{has_parent_agent_process_with, pane_tree_has_agent_process_with};
    use crate::commands::agent::types::Engine;
    use crate::infra::process::ProcessInfo;
    use indoc::indoc;
    use rstest::rstest;
    use std::collections::HashMap;

    #[rstest]
    #[case::nested_under_claude(
        indoc! {"
            1 0 init
            100 1 init
            200 100 claude
            300 200 claude
            400 300 hook
        "},
        400,
        Some(true),
    )]
    #[case::nested_under_codex(
        indoc! {"
            1 0 init
            100 1 init
            200 100 claude
            300 200 codex
            400 300 hook
        "},
        400,
        Some(true),
    )]
    #[case::nested_under_claude_argv0_path(
        indoc! {"
            1 0 init
            100 1 init
            200 100 claude
            300 200 /agent/bin/claude
            400 300 hook
        "},
        400,
        Some(true),
    )]
    #[case::nested_under_codex_argv0_path(
        indoc! {"
            1 0 init
            100 1 init
            200 100 claude
            300 200 /agent/bin/codex
            400 300 hook
        "},
        400,
        Some(true),
    )]
    #[case::direct_agent_process(
        indoc! {"
            1 0 init
            100 1 init
            200 100 claude
            300 200 hook
        "},
        300,
        Some(false),
    )]
    #[case::ordinary_shell_ancestor(
        indoc! {"
            1 0 init
            100 1 init
            200 100 zsh
            300 200 hook
        "},
        300,
        Some(false),
    )]
    #[case::unavailable_ancestor(
        indoc! {"
            300 200 hook
        "},
        300,
        None,
    )]
    #[case::pid_one_is_not_required(
        indoc! {"
            100 1 zsh
            200 100 claude
            300 200 hook
        "},
        300,
        Some(false),
    )]
    fn has_parent_agent_process_cases(
        #[case] process_table: &str,
        #[case] pid: u32,
        #[case] expected: Option<bool>,
    ) {
        let processes = parse_process_table(process_table);
        assert_eq!(
            has_parent_agent_process_with(pid, 100, |pid| processes.get(&pid).cloned()),
            expected,
        );
    }

    #[test]
    fn has_parent_agent_process_stops_at_pane_pid() {
        let processes = parse_process_table(indoc! {"
            200 100 zsh
            300 200 codex
            400 300 hook
        "});

        assert_eq!(
            has_parent_agent_process_with(400, 200, |pid| processes.get(&pid).cloned()),
            Some(false),
        );
    }

    #[rstest]
    #[case::pane_process_is_the_agent("200 100 codex", true)]
    #[case::agent_below_a_shell(
        indoc! {"
            200 100 zsh
            300 200 /agent/bin/codex
        "},
        true,
    )]
    #[case::agent_below_an_uninspectable_pane_process(
        indoc! {"
            300 200 zsh
            400 300 codex
        "},
        true,
    )]
    #[case::only_the_other_engine(
        indoc! {"
            200 100 zsh
            300 200 claude
        "},
        false,
    )]
    #[case::agent_outside_the_pane(
        indoc! {"
            200 100 zsh
            300 100 codex
        "},
        false,
    )]
    fn pane_tree_has_agent_process_cases(#[case] process_table: &str, #[case] expected: bool) {
        let processes = parse_process_table(process_table);
        let children = |parent: u32| -> Vec<u32> {
            processes
                .iter()
                .filter(|(_, info)| info.parent_pid == parent)
                .map(|(&pid, _)| pid)
                .collect()
        };

        assert_eq!(
            pane_tree_has_agent_process_with(
                200,
                Engine::Codex,
                |pid| processes.get(&pid).cloned(),
                children,
            ),
            expected,
        );
    }

    fn parse_process_table(text: &str) -> HashMap<u32, ProcessInfo> {
        text.lines()
            .filter_map(|line| {
                let mut columns = line.split_whitespace();
                let pid = columns.next()?.parse::<u32>().ok()?;
                let parent_pid = columns.next()?.parse::<u32>().ok()?;
                let argv = vec![columns.next()?.to_string()];
                Some((pid, ProcessInfo { parent_pid, argv }))
            })
            .collect()
    }
}
