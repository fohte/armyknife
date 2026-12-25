//! Tells which session each running process belongs to.

use std::collections::{HashMap, HashSet};

use anyhow::Result;

use super::ProcessSnapshot;
use super::environ::session_id_env;
use crate::shared::redaction::redact_command_arguments;

impl ProcessSnapshot {
    /// Returns the session `owner_of` names for each process, given the session
    /// IDs in its environment.
    pub(crate) fn environment_owners(
        &self,
        mut owner_of: impl FnMut(Vec<String>) -> Result<Option<String>>,
    ) -> Result<HashMap<u32, String>> {
        let mut owners = HashMap::new();
        for &pid in self.comms.keys() {
            let ids = session_id_env(pid);
            if !ids.is_empty()
                && let Some(owner) = owner_of(ids)?
            {
                owners.insert(pid, owner);
            }
        }
        Ok(owners)
    }

    /// Returns every process of `session`: `agent`, those `owners` gives it, and
    /// their descendants, up to those of another session. `serving` and its
    /// descendants are left out, as is what armyknife runs, except an agent and
    /// what runs under that.
    pub(crate) fn processes_of_session(
        &self,
        session: &str,
        // Its environment does not name the session, which only the commands
        // it runs are given. `None` once it has exited.
        agent: Option<u32>,
        owners: &HashMap<u32, String>,
        serving: &HashSet<u32>,
    ) -> Vec<u32> {
        let mut pids: Vec<u32> = self
            .comms
            .keys()
            .copied()
            .filter(|&pid| {
                let ancestry = self.ancestors(pid);
                // `a agent resume` stays the parent of the Codex it resumes.
                let run_by_armyknife = self
                    .chain(pid)
                    .take_while(|&pid| {
                        Some(pid) != agent
                            && !matches!(self.comm_basename(pid), Some("claude" | "codex"))
                    })
                    .any(|pid| self.is_armyknife(pid));
                if run_by_armyknife || !serving.is_disjoint(&ancestry) {
                    return false;
                }
                // The shared app server passes no owner on to what it runs.
                self.below_app_server(pid)
                    .find_map(|pid| {
                        if Some(pid) == agent {
                            Some(session)
                        } else {
                            owners.get(&pid).map(String::as_str)
                        }
                    })
                    .is_some_and(|owner| owner == session)
            })
            .collect();
        pids.sort_unstable();
        pids
    }

    /// Returns the processes that others use and those of other sessions. Ending
    /// what `session` left behind must spare their lineages too, which
    /// `outside_lineages` does.
    pub(crate) fn spared_processes(
        &self,
        session: &str,
        owners: &HashMap<u32, String>,
        serving: &HashSet<u32>,
    ) -> HashSet<u32> {
        self.comms
            .keys()
            .copied()
            // The shared app server stays, but that does not spare what it runs.
            .filter(|&pid| !self.is_codex_app_server(pid))
            .filter(|pid| {
                matches!(
                    self.comm_basename(*pid),
                    Some("tmux" | "a" | "armyknife" | "crit" | "claude" | "codex")
                ) || serving.contains(pid)
                    || owners.get(pid).is_some_and(|owner| owner != session)
            })
            .collect()
    }

    /// Returns `pids` without the app server, `spared`, and the ancestors and
    /// descendants of `spared`, parents before their children.
    pub(crate) fn outside_lineages(&self, pids: &[u32], spared: &HashSet<u32>) -> Vec<u32> {
        let spared_with_ancestors = spared
            .iter()
            .flat_map(|&pid| self.below_app_server(pid))
            .collect::<HashSet<_>>();
        let mut rest = pids
            .iter()
            .copied()
            .filter(|&pid| {
                !self.is_codex_app_server(pid)
                    && !spared_with_ancestors.contains(&pid)
                    && !self.below_app_server(pid).any(|pid| spared.contains(&pid))
            })
            .collect::<Vec<_>>();
        rest.sort_by_key(|&pid| (self.ancestors(pid).len(), pid));
        rest
    }

    /// Returns what to print of the command line of `pid`.
    pub(crate) fn reported_command_of(&self, pid: u32) -> String {
        reported_command(self.command_line(pid).unwrap_or_default())
    }

    /// `pid` and its ancestors, nearest first.
    fn chain(&self, pid: u32) -> impl Iterator<Item = u32> + '_ {
        std::iter::successors(Some(pid), |&pid| self.parent_pid(pid))
            .take(self.ancestors(pid).len())
    }

    /// The `chain` of `pid` up to the Codex app server, which runs the commands
    /// of every session and so says nothing about one of them.
    fn below_app_server(&self, pid: u32) -> impl Iterator<Item = u32> + '_ {
        self.chain(pid)
            .take_while(|&pid| !self.is_codex_app_server(pid))
    }

    fn is_armyknife(&self, pid: u32) -> bool {
        matches!(self.comm_basename(pid), Some("a" | "armyknife"))
    }
}

/// Returns what to print of a command line. It can go on into the environment,
/// when a rewritten title left too few NULs after the arguments, so it ends
/// before the first word that could be a variable.
fn reported_command(command_line: &str) -> String {
    let words = command_line
        .split_whitespace()
        .take_while(|word| word.starts_with('-') || !word.contains('='))
        .map(str::to_string)
        .collect::<Vec<_>>();
    if words.is_empty() {
        return "(unknown)".to_string();
    }
    let mut redacted = redact_command_arguments(&words);
    // A credential with spaces, such as a header's value, goes on in later words.
    if let Some(end) = words.iter().zip(&redacted).position(|(a, b)| a != b) {
        redacted.truncate(end + 1);
    }
    redacted.join(" ")
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::options_with_values_are_kept(
        "node --inspect=9229 server.js",
        "node --inspect=9229 server.js"
    )]
    #[case::ends_before_a_word_that_can_be_a_variable(
        "ruby server.rb --flag SAMPLE_VALUE=sample HOME=/home/sample",
        "ruby server.rb --flag"
    )]
    #[case::nothing_but_variables("SAMPLE_VALUE=sample", "(unknown)")]
    #[case::empty("", "(unknown)")]
    #[case::credential_option(
        "node --api-key=fixture-secret server.js",
        "node --api-key=[REDACTED]"
    )]
    #[case::credential_header("curl -H Authorization: Bearer fixture-secret", "curl -H [REDACTED]")]
    fn reports_a_command_without_variables_or_credentials(
        #[case] command_line: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(reported_command(command_line), expected);
    }

    /// A snapshot in which every `codex` is the shared app server.
    fn snapshot(processes: &str) -> ProcessSnapshot {
        let args = processes
            .lines()
            .filter_map(|line| {
                let mut columns = line.split_whitespace();
                let pid = columns.next()?;
                Some(match columns.nth(2)? {
                    "codex" => format!("{pid} codex app-server --managed-daemon\n"),
                    command => format!("{pid} {command}\n"),
                })
            })
            .collect::<String>();
        ProcessSnapshot::from_ps_outputs_with_groups(processes, &args)
    }

    #[rstest]
    #[case::descendants_with_unreadable_environments(
        indoc! {"
            20 1 20 claude
            21 20 20 zsh
            22 21 20 node
        "},
        0,
        &[(20, "s")],
        &[],
        &[20, 21, 22],
    )]
    #[case::agent_without_a_session_id_and_its_descendants(
        indoc! {"
            20 1 20 claude
            21 20 20 node
            22 21 20 chrome
        "},
        20,
        &[],
        &[],
        &[20, 21, 22],
    )]
    #[case::another_session_and_its_descendants(
        indoc! {"
            20 1 20 claude
            21 20 20 claude
            22 21 20 node
        "},
        20,
        &[(21, "t")],
        &[],
        &[20],
    )]
    #[case::armyknife_and_serving_daemon(
        indoc! {"
            20 1 20 /opt/tools/a
            21 20 20 node
            30 1 30 crit
            31 30 30 git
        "},
        0,
        &[(20, "s"), (30, "s")],
        &[30],
        &[],
    )]
    #[case::agent_started_by_armyknife(
        indoc! {"
            20 1 20 /opt/tools/a
            21 20 20 claude
            22 21 20 node
        "},
        21,
        &[(20, "s")],
        &[],
        &[21, 22],
    )]
    #[case::agent_with_an_unexpected_name_started_by_armyknife(
        indoc! {"
            20 1 20 /opt/tools/a
            21 20 20 node
            22 21 20 node
        "},
        21,
        &[],
        &[],
        &[21, 22],
    )]
    #[case::agent_given_the_id_of_another_session(
        indoc! {"
            20 1 20 claude
            21 20 20 node
        "},
        20,
        &[(20, "t")],
        &[],
        &[20, 21],
    )]
    #[case::shared_app_server(
        indoc! {"
            20 1 20 codex
            21 20 21 node
            22 20 22 node
        "},
        0,
        &[(20, "s"), (21, "s")],
        &[],
        &[21],
    )]
    fn selects_every_process_of_a_session(
        #[case] processes: &str,
        #[case] agent: u32,
        #[case] owners: &[(u32, &str)],
        #[case] serving: &[u32],
        #[case] expected: &[u32],
    ) {
        let owners = owners
            .iter()
            .map(|&(pid, session)| (pid, session.to_string()))
            .collect();

        let found = snapshot(processes).processes_of_session(
            "s",
            Some(agent),
            &owners,
            &serving.iter().copied().collect(),
        );

        assert_eq!(found, expected);
    }

    #[rstest]
    #[case::parents_first(
        indoc! {"
            30 1 30 node
            20 30 30 zsh
            10 20 30 node
        "},
        &[],
        &[],
        &[30, 20, 10],
    )]
    #[case::programs_others_use_with_their_lineages(
        indoc! {"
            10 1 10 zsh
            11 10 10 /opt/tools/tmux
            12 11 12 node
            13 10 10 node
            20 1 20 node
            21 20 20 a
            30 1 30 node
            31 30 30 crit
            40 1 40 claude
            41 40 41 node
        "},
        &[],
        &[],
        &[13],
    )]
    #[case::other_session_and_serving_daemon(
        indoc! {"
            10 1 10 zsh
            11 10 10 node
            12 11 10 node
            13 10 10 node
            20 1 20 node
            30 1 30 node
        "},
        &[(11, "t"), (13, "s")],
        &[20],
        &[30, 13],
    )]
    #[case::app_server_stays_but_not_what_it_runs(
        indoc! {"
            10 1 10 node
            20 10 20 codex
            21 20 21 node
            30 20 30 zsh
            31 30 30 a
        "},
        &[(20, "t")],
        &[],
        &[10, 21],
    )]
    fn selects_what_can_be_ended(
        #[case] processes: &str,
        #[case] owners: &[(u32, &str)],
        #[case] serving: &[u32],
        #[case] expected: &[u32],
    ) {
        let snapshot = snapshot(processes);
        let owners = owners
            .iter()
            .map(|&(pid, session)| (pid, session.to_string()))
            .collect();
        let pids = snapshot.comms.keys().copied().collect::<Vec<_>>();

        let spared = snapshot.spared_processes("s", &owners, &serving.iter().copied().collect());

        assert_eq!(snapshot.outside_lineages(&pids, &spared), expected);
    }

    #[rstest]
    #[case::known_process(20, "node --inspect=9229 server.js")]
    #[case::unknown_process(99, "(unknown)")]
    fn reports_the_filtered_command_of_a_process(#[case] pid: u32, #[case] expected: &str) {
        let snapshot = ProcessSnapshot::from_ps_outputs_with_groups(
            "20 1 20 node\n",
            "20 node --inspect=9229 server.js SAMPLE_VALUE=sample\n",
        );

        assert_eq!(snapshot.reported_command_of(pid), expected);
    }
}
