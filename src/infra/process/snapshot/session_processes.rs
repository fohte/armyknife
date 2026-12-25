//! Finds the processes that sessions started and that still run.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::super::identity::process_started_at;
use super::ProcessSnapshot;
use super::environ::session_id_env;
use crate::shared::redaction::redact_command_arguments;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SessionProcess {
    pub(crate) pid: u32,
    pub(crate) started_at: DateTime<Utc>,
    pub(crate) command: String,
}

/// Returns the running processes of each session, only the topmost of each
/// process tree.
///
/// `owner_of` names the session to report a process under, given the session
/// IDs in its environment. `serving` holds, for a session, processes to leave
/// out together with their descendants.
pub(crate) fn running_session_processes(
    mut owner_of: impl FnMut(Vec<String>) -> Result<Option<String>>,
    serving: &HashMap<String, HashSet<u32>>,
) -> Result<HashMap<String, Vec<SessionProcess>>> {
    ProcessSnapshot::capture_with_command_lines()
        .context("failed to list processes")?
        .session_processes(
            |pid| {
                let ids = session_id_env(pid);
                if ids.is_empty() {
                    Ok(None)
                } else {
                    owner_of(ids)
                }
            },
            serving,
            process_started_at,
        )
}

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
        // it runs are given.
        agent: u32,
        owners: &HashMap<u32, String>,
        serving: &HashSet<u32>,
    ) -> Vec<u32> {
        let mut pids: Vec<u32> = self
            .comms
            .keys()
            .copied()
            .filter(|&pid| {
                let ancestry = self.ancestors(pid);
                let chain = || {
                    std::iter::successors(Some(pid), |&pid| self.parent_pid(pid))
                        .take(ancestry.len())
                };
                // `a agent resume` stays the parent of the Codex it resumes.
                let run_by_armyknife = chain()
                    .take_while(|&pid| {
                        pid != agent && !matches!(self.comm_basename(pid), Some("claude" | "codex"))
                    })
                    .any(|pid| self.is_armyknife(pid));
                if run_by_armyknife || !serving.is_disjoint(&ancestry) {
                    return false;
                }
                // The shared app server passes no owner on to what it runs.
                chain()
                    .take_while(|&pid| !self.is_codex_app_server(pid))
                    .find_map(|pid| {
                        if pid == agent {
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

    fn is_armyknife(&self, pid: u32) -> bool {
        matches!(self.comm_basename(pid), Some("a" | "armyknife"))
    }

    fn session_processes(
        &self,
        mut session_of: impl FnMut(u32) -> Result<Option<String>>,
        serving: &HashMap<String, HashSet<u32>>,
        mut started_at: impl FnMut(u32) -> Option<DateTime<Utc>>,
    ) -> Result<HashMap<String, Vec<SessionProcess>>> {
        let mut owned = HashMap::new();
        for &pid in self.comms.keys() {
            if self.is_codex_app_server(pid) {
                continue;
            }
            let ancestry = self.ancestors(pid);
            // What runs under armyknife is shown or cleaned up elsewhere.
            if ancestry.iter().any(|&pid| self.is_armyknife(pid)) {
                continue;
            }
            let Some(session) = session_of(pid)? else {
                continue;
            };
            if serving
                .get(&session)
                .is_some_and(|serving| !serving.is_disjoint(&ancestry))
            {
                continue;
            }
            owned.insert(pid, session);
        }

        let mut processes: HashMap<String, Vec<SessionProcess>> = HashMap::new();
        for (&pid, session) in &owned {
            // Any ancestor, as one in between can have an unreadable environment.
            if self
                .ancestors(pid)
                .iter()
                .any(|&ancestor| ancestor != pid && owned.get(&ancestor) == Some(session))
            {
                continue;
            }
            // A process that has exited has no start time.
            let (Some(command_line), Some(started_at)) = (self.command_line(pid), started_at(pid))
            else {
                continue;
            };
            processes
                .entry(session.clone())
                .or_default()
                .push(SessionProcess {
                    pid,
                    started_at,
                    command: reported_command(command_line),
                });
        }
        for of_session in processes.values_mut() {
            of_session.sort_by_key(|process| process.pid);
        }
        Ok(processes)
    }
}

/// Returns what to save and print of a command line. It can go on into the
/// environment, when a rewritten title left too few NULs after the arguments, so
/// it ends before the first word that could be a variable.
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

    #[rstest]
    fn reports_each_process_with_its_filtered_command() {
        let snapshot = ProcessSnapshot::from_ps_outputs_with_groups(
            "20 1 20 node\n",
            "20 node server.js SAMPLE_VALUE=sample\n",
        );

        let found = snapshot
            .session_processes(
                |_| Ok(Some("s".to_string())),
                &HashMap::new(),
                |_| Some(DateTime::UNIX_EPOCH),
            )
            .expect("processes");

        assert_eq!(
            found,
            HashMap::from([(
                "s".to_string(),
                vec![SessionProcess {
                    pid: 20,
                    started_at: DateTime::UNIX_EPOCH,
                    command: "node server.js".to_string(),
                }],
            )]),
        );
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
            agent,
            &owners,
            &serving.iter().copied().collect(),
        );

        assert_eq!(found, expected);
    }

    #[rstest]
    #[case::daemonized_server_without_its_workers(
        indoc! {"
            20 1 20 ruby
            21 20 20 ruby
            22 21 20 ruby
        "},
        &[(20, "s"), (21, "s"), (22, "s")],
        &[],
        &[("s", &[20][..])],
    )]
    #[case::unreadable_process_between_two_of_a_session(
        indoc! {"
            20 1 20 node
            21 20 20 sh
            22 21 20 node
        "},
        &[(20, "s"), (22, "s")],
        &[],
        &[("s", &[20][..])],
    )]
    #[case::child_of_another_session(
        indoc! {"
            20 1 20 tmux
            21 20 21 node
        "},
        &[(20, "s"), (21, "t")],
        &[],
        &[("s", &[20][..]), ("t", &[21][..])],
    )]
    #[case::armyknife_and_its_descendants(
        indoc! {"
            20 1 20 /opt/tools/a
            21 20 20 node
        "},
        &[(20, "s"), (21, "s")],
        &[],
        &[],
    )]
    #[case::shared_app_server_but_not_its_commands(
        indoc! {"
            20 1 20 codex
            21 20 21 node
        "},
        &[(20, "s"), (21, "s")],
        &[],
        &[("s", &[21][..])],
    )]
    #[case::daemon_serving_the_session(
        indoc! {"
            20 1 20 crit
            21 20 20 git
            30 1 30 node
        "},
        &[(20, "s"), (21, "s"), (30, "s")],
        &[("s", 20)],
        &[("s", &[30][..])],
    )]
    fn keeps_the_topmost_processes_of_each_session(
        #[case] processes: &str,
        #[case] owners: &[(u32, &str)],
        #[case] serving: &[(&str, u32)],
        #[case] expected: &[(&str, &[u32])],
    ) {
        let snapshot = snapshot(processes);
        let owners = owners.iter().copied().collect::<HashMap<_, _>>();
        let serving = serving
            .iter()
            .map(|&(session, pid)| (session.to_string(), HashSet::from([pid])))
            .collect();

        let found = snapshot
            .session_processes(
                |pid| Ok(owners.get(&pid).map(|session| session.to_string())),
                &serving,
                |_| Some(DateTime::UNIX_EPOCH),
            )
            .expect("processes");

        let found = found
            .into_iter()
            .map(|(session, processes)| {
                let pids = processes.iter().map(|process| process.pid).collect();
                (session, pids)
            })
            .collect::<HashMap<String, Vec<u32>>>();
        let expected = expected
            .iter()
            .map(|&(session, pids)| (session.to_string(), pids.to_vec()))
            .collect::<HashMap<_, _>>();
        assert_eq!(found, expected);
    }
}
