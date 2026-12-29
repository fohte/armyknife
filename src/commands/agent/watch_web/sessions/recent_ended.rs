use std::borrow::Borrow;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};

use crate::commands::agent::types::{Session, SessionStatus};

const RECENT_ENDED_SESSION_LIMIT: usize = 10;

pub(super) fn recent_ended_session_ids<S: Borrow<Session>>(
    sessions: &[S],
    closed_session_ids: &HashSet<String>,
) -> HashSet<String> {
    let mut recent_ended_sessions = BinaryHeap::with_capacity(RECENT_ENDED_SESSION_LIMIT);
    for session in sessions {
        let session = session.borrow();
        if session.status != SessionStatus::Ended
            || closed_session_ids.contains(&session.session_id)
        {
            continue;
        }
        let Some(last_prompted_at) = session.last_prompted_at else {
            continue;
        };
        let candidate = (Reverse(last_prompted_at), session.session_id.clone());

        if recent_ended_sessions.len() < RECENT_ENDED_SESSION_LIMIT {
            recent_ended_sessions.push(candidate);
        } else if recent_ended_sessions
            .peek()
            .is_some_and(|oldest| candidate < *oldest)
        {
            recent_ended_sessions.pop();
            recent_ended_sessions.push(candidate);
        }
    }

    recent_ended_sessions
        .into_iter()
        .map(|(_, session_id)| session_id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::agent::types::{Engine, TmuxInfo};
    use chrono::{TimeZone, Utc};
    use std::path::PathBuf;

    fn session(status: SessionStatus) -> Session {
        Session {
            launch_id: None,
            session_id: String::new(),
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: Default::default(),
            cwd: PathBuf::from("/workspace/example"),
            transcript_path: None,
            tty: None,
            tmux_info: None::<TmuxInfo>,
            status,
            agent_status: None,
            agent_status_clear_pending: false,
            created_at: Utc.timestamp_opt(1_000, 0).unwrap(),
            updated_at: Utc.timestamp_opt(1_000, 0).unwrap(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: None,
            vibe_enabled: false,
            launched_with_vibe: false,
            work_type_pinned: false,
            child_launch: Default::default(),
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: Default::default(),
            pending_agent_task_ids: Default::default(),
            pending_permission_agent_ids: Default::default(),
            status_after_permission: None,
            pending_permission_request_ids: Default::default(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    #[test]
    fn selects_the_ten_most_recent_unclosed_ended_sessions() {
        let mut sessions = (0..12)
            .map(|index| {
                let mut session = session(SessionStatus::Ended);
                session.session_id = format!("ended-{index}");
                session.last_prompted_at = Some(Utc.timestamp_opt(1_000 + index, 0).unwrap());
                session
            })
            .collect::<Vec<_>>();
        let mut stopped = session(SessionStatus::Stopped);
        stopped.session_id = "stopped-session".to_string();
        stopped.last_prompted_at = Some(Utc.timestamp_opt(2_000, 0).unwrap());
        sessions.push(stopped);
        let closed_session_ids = HashSet::from(["ended-11".to_string()]);

        assert_eq!(
            recent_ended_session_ids(&sessions, &closed_session_ids),
            (1..=10).map(|index| format!("ended-{index}")).collect(),
        );
    }
}
