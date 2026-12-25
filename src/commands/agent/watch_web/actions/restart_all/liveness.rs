use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::commands::agent::types::{Session, TMUX_SESSION_OPTION, TMUX_SESSION_OPTION_LEGACY};
use crate::infra::process::ProcessSnapshot;
use crate::infra::tmux::PaneProcessInfo;

const MAX_DESCENDANT_NODES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::commands::agent::watch_web::actions) enum AgentLiveness {
    Running,
    Exited,
    Unknown(String),
}

pub(in crate::commands::agent::watch_web::actions) type RestartLivenessInspector =
    Arc<dyn Fn(&[Session]) -> HashMap<String, AgentLiveness> + Send + Sync>;

pub(in crate::commands::agent::watch_web::actions) enum PaneBinding {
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
            liveness.insert(
                session.session_id.clone(),
                inspect_session(session, &pane_snapshot, process_snapshot.as_ref()),
            );
        }
    }
    liveness
}

fn inspect_session(
    session: &Session,
    pane_snapshot: &crate::infra::tmux::Result<HashMap<String, PaneProcessInfo>>,
    process_snapshot: Option<&ProcessSnapshot>,
) -> AgentLiveness {
    let Some(tmux_info) = &session.tmux_info else {
        return AgentLiveness::Unknown("session has no recorded tmux pane".to_string());
    };
    let (binding, pane_pid) = match pane_snapshot {
        Ok(panes) => match panes.get(&tmux_info.pane_id) {
            Some(pane) if pane.session_id.as_deref() == Some(session.session_id.as_str()) => {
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
    let process_liveness = pane_pid.map(|pane_pid| {
        // A pane without a process cannot be running the agent.
        let Some(pane_pid) = pane_pid else {
            return Ok(Vec::new());
        };
        process_snapshot
            .ok_or_else(|| "process state could not be read".to_string())?
            .find_self_and_descendants_by_command_excluding(
                pane_pid,
                session.engine.process_name(),
                MAX_DESCENDANT_NODES,
                &[],
            )
            .ok_or_else(|| "tmux pane process tree could not be fully inspected".to_string())
    });
    classify_agent_liveness(binding, process_liveness)
}

pub(in crate::commands::agent::watch_web::actions) fn classify_agent_liveness(
    binding: PaneBinding,
    process_liveness: Option<Result<Vec<u32>, String>>,
) -> AgentLiveness {
    match binding {
        PaneBinding::Matches => match process_liveness {
            Some(Ok(agent_pids)) if agent_pids.is_empty() => AgentLiveness::Exited,
            Some(Ok(_)) => AgentLiveness::Running,
            Some(Err(reason)) => AgentLiveness::Unknown(reason),
            None => AgentLiveness::Unknown("process state could not be read".to_string()),
        },
        PaneBinding::Missing => {
            AgentLiveness::Unknown("recorded tmux pane is unavailable".to_string())
        }
        PaneBinding::Mismatched => {
            AgentLiveness::Unknown("recorded tmux pane belongs to another session".to_string())
        }
        PaneBinding::Unknown(reason) => AgentLiveness::Unknown(reason),
    }
}

pub(in crate::commands::agent::watch_web::actions) fn default_inspector() -> RestartLivenessInspector
{
    Arc::new(inspect_live_agents)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::super::super::tests::session;
    use super::*;

    #[rstest]
    #[case::own_pane("fixture-session", AgentLiveness::Exited)]
    #[case::other_sessions_pane(
        "fixture-other",
        AgentLiveness::Unknown("recorded tmux pane belongs to another session".to_string())
    )]
    fn inspects_a_pane_without_process(
        #[case] pane_session_id: &str,
        #[case] expected: AgentLiveness,
    ) {
        // The helper records the session in pane `%4`.
        let panes = Ok(HashMap::from([(
            "%4".to_string(),
            PaneProcessInfo {
                pane_id: "%4".to_string(),
                pane_pid: None,
                session_id: Some(pane_session_id.to_string()),
            },
        )]));

        assert_eq!(
            inspect_session(&session("fixture-session"), &panes, None),
            expected
        );
    }
}
