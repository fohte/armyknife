use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::commands::agent::types::{Session, TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY};
use crate::infra::process::ProcessSnapshot;

const MAX_DESCENDANT_NODES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AgentLiveness {
    Running { agent_pid: u32 },
    Exited,
    Unknown(String),
}

pub(super) type RestartLivenessInspector =
    Arc<dyn Fn(&[Session]) -> HashMap<String, AgentLiveness> + Send + Sync>;

pub(super) enum PaneBinding {
    Matches,
    Missing,
    Mismatched,
    Unknown(String),
}

fn inspect_live_agents(sessions: &[Session]) -> HashMap<String, AgentLiveness> {
    let mut liveness = HashMap::new();
    let mut by_socket = BTreeMap::<Option<String>, Vec<&Session>>::new();
    for session in sessions {
        if let Some(tmux_info) = &session.tmux_info {
            by_socket
                .entry(tmux_info.socket_path.clone())
                .or_default()
                .push(session);
        } else {
            liveness.insert(
                session.session_id.clone(),
                AgentLiveness::Unknown("session has no recorded tmux pane".to_string()),
            );
        }
    }
    if by_socket.is_empty() {
        return liveness;
    }
    let process_snapshot = ProcessSnapshot::capture();
    for (socket_path, sessions) in by_socket {
        let pane_snapshot = crate::infra::tmux::list_all_pane_process_info_for_socket(
            socket_path.as_deref(),
            TMUX_SESSION_OPTION,
            TMUX_SESSION_OPTION_LEGACY,
        )
        .map(|panes| {
            panes
                .into_iter()
                .map(|pane| (pane.pane_id.clone(), pane))
                .collect::<HashMap<_, _>>()
        });
        for session in sessions {
            let Some(tmux_info) = &session.tmux_info else {
                continue;
            };
            let (binding, pane_pid) = match &pane_snapshot {
                Ok(panes) => match panes.get(&tmux_info.pane_id) {
                    Some(pane)
                        if pane.session_id.as_deref() == Some(session.session_id.as_str()) =>
                    {
                        (PaneBinding::Matches, Some(pane.pane_pid))
                    }
                    Some(_) => (PaneBinding::Mismatched, None),
                    None => (PaneBinding::Missing, None),
                },
                Err(error) => (
                    PaneBinding::Unknown(format!("tmux pane state could not be read: {error}")),
                    None,
                ),
            };
            let process_liveness = pane_pid.map(|pane_pid| match process_snapshot.as_ref() {
                None => AgentLiveness::Unknown("process state could not be read".to_string()),
                Some(process_snapshot) => {
                    match process_snapshot.find_self_and_descendants_by_command_excluding(
                        pane_pid,
                        session.engine.process_name(),
                        MAX_DESCENDANT_NODES,
                        &[],
                    ) {
                        None => AgentLiveness::Unknown(
                            "tmux pane process tree could not be fully inspected".to_string(),
                        ),
                        Some(agent_pids) => agent_pids
                            .first()
                            .copied()
                            .map(|agent_pid| AgentLiveness::Running { agent_pid })
                            .unwrap_or(AgentLiveness::Exited),
                    }
                }
            });
            liveness.insert(
                session.session_id.clone(),
                classify_agent_liveness(binding, process_liveness),
            );
        }
    }
    liveness
}

pub(super) fn classify_agent_liveness(
    binding: PaneBinding,
    process_liveness: Option<AgentLiveness>,
) -> AgentLiveness {
    match binding {
        PaneBinding::Matches => process_liveness.unwrap_or_else(|| {
            AgentLiveness::Unknown("process state could not be read".to_string())
        }),
        PaneBinding::Missing => {
            AgentLiveness::Unknown("recorded tmux pane is unavailable".to_string())
        }
        PaneBinding::Mismatched => {
            AgentLiveness::Unknown("recorded tmux pane belongs to another session".to_string())
        }
        PaneBinding::Unknown(reason) => AgentLiveness::Unknown(reason),
    }
}

pub(super) fn default_inspector() -> RestartLivenessInspector {
    Arc::new(inspect_live_agents)
}
