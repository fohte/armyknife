use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use serde::Serialize;

use super::{SessionView, SessionsResponse};

#[derive(Debug, Serialize)]
#[serde(
    tag = "mode",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(super) enum SessionsFeedResponse {
    Full {
        token: String,
        revision: i64,
        sessions: Vec<SessionView>,
    },
    Delta {
        token: String,
        revision: i64,
        updated_sessions: Vec<SessionView>,
        removed_session_ids: Vec<String>,
        session_order: Vec<String>,
    },
}

const SESSION_SNAPSHOT_HISTORY: usize = 5;

#[derive(Default)]
pub(super) struct SessionSnapshotCache {
    snapshots: VecDeque<(String, Vec<Arc<SessionView>>)>,
}

impl SessionSnapshotCache {
    fn sessions_for_token(&self, token: &str) -> Option<&[Arc<SessionView>]> {
        self.snapshots
            .iter()
            .find(|(saved_token, _)| saved_token == token)
            .map(|(_, sessions)| sessions.as_slice())
    }
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SessionsQuery {
    pub(super) since: Option<String>,
}

pub(super) fn session_feed_response(
    cache: &Mutex<SessionSnapshotCache>,
    since: Option<&str>,
    mut response: SessionsResponse,
) -> Result<SessionsFeedResponse, StatusCode> {
    let mut cache = cache
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let token = uuid::Uuid::new_v4().to_string();
    let previous = since.and_then(|since| cache.sessions_for_token(since));
    let has_previous = previous.is_some();
    let previous_by_id = previous
        .unwrap_or_default()
        .iter()
        .map(|session| (session.id.as_str(), session))
        .collect::<HashMap<_, _>>();
    let current_ids = response
        .sessions
        .iter()
        .map(|session| session.id.clone())
        .collect::<HashSet<_>>();
    let removed_session_ids = previous
        .unwrap_or_default()
        .iter()
        .filter(|session| !current_ids.contains(&session.id))
        .map(|session| session.id.clone())
        .collect();
    let mut updated_sessions = Vec::new();
    let mut cached_sessions = Vec::with_capacity(response.sessions.len());
    for session in &mut response.sessions {
        let previous_session = previous_by_id.get(session.id.as_str()).copied();
        if let Some(previous_session) = previous_session
            && same_session_except_elapsed(previous_session, session)
        {
            cached_sessions.push(Arc::clone(previous_session));
            continue;
        }
        if has_previous {
            updated_sessions.push(session.clone());
        }
        cached_sessions.push(Arc::new(session.clone()));
    }
    let session_order = response
        .sessions
        .iter()
        .map(|session| session.id.clone())
        .collect();

    cache.snapshots.push_back((token.clone(), cached_sessions));
    while cache.snapshots.len() > SESSION_SNAPSHOT_HISTORY {
        cache.snapshots.pop_front();
    }

    if has_previous {
        Ok(SessionsFeedResponse::Delta {
            token,
            revision: response.revision,
            updated_sessions,
            removed_session_ids,
            session_order,
        })
    } else {
        Ok(SessionsFeedResponse::Full {
            token,
            revision: response.revision,
            sessions: response.sessions,
        })
    }
}

fn same_session_except_elapsed(left: &SessionView, right: &mut SessionView) -> bool {
    let elapsed_seconds = std::mem::replace(&mut right.elapsed_seconds, left.elapsed_seconds);
    let is_same = left == &*right;
    right.elapsed_seconds = elapsed_seconds;
    is_same
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    use crate::commands::agent::types::Engine;
    use crate::commands::agent::vibe::VibeState;

    fn session_view(id: &str, title: &str, elapsed_seconds: u64) -> SessionView {
        let category = super::super::SessionCategory::InProgress;
        SessionView {
            row: super::super::SessionRowView {
                id: id.to_owned(),
                engine: Engine::Claude,
                work_type: None,
                work_type_nav_label: None,
                work_type_display: None,
                category,
                kind: None,
                title: title.to_owned(),
                preview: None,
                read_at: None,
                elapsed_seconds,
                task: None,
                repo: "example-repo".to_owned(),
                vibe_mode: VibeState::RepoDisabled,
            },
            is_paused: false,
            is_ended: None,
            is_archived: false,
            is_closed: false,
            is_sweep_signaled: false,
            last_reply_line: None,
            activity_status: super::super::SessionActivityStatus::Working,
            waiting_reason: None,
            waiting_for_background_tasks: false,
            running_task_counts: None,
            category_when_not_later: category,
            updated_at: Utc.timestamp_opt(1_000, 0).unwrap(),
            unread: false,
            tasks: Vec::new(),
            branch: None,
            can_open_in_terminal: false,
            project: "example-repo".to_owned(),
            parent: None,
            has_session_tree: false,
            ancestor_session_ids: Vec::new(),
            launch_id: None,
            pull_request: None,
            pull_requests: Vec::new(),
            crit_url: None,
            is_waiting_for_crit_review: false,
            web_uis: Vec::new(),
            later_until: None,
            agent_wait: None,
            until_done_needs_action: false,
            until_done: super::super::SessionUntilDoneView::new(None, &HashMap::new(), None),
            blockers: Vec::new(),
            waiting_for_blocker_count: None,
            is_today: false,
            is_compacting: false,
            restart_when_idle: false,
            todo_later_count: 0,
            todo_later_title: None,
            pending_card_revision: None,
            review_document_ids: Vec::new(),
            waiting_items: Vec::new(),
            unlisted_waiting_items: Vec::new(),
            rev: 0,
        }
    }

    #[test]
    fn session_feed_reuses_unchanged_views_and_replaces_changed_ones() {
        let cache = Mutex::new(SessionSnapshotCache::default());
        let full = session_feed_response(
            &cache,
            None,
            SessionsResponse {
                revision: 1,
                sessions: vec![
                    session_view("session-a", "Stable session", 10),
                    session_view("session-b", "Original title", 10),
                ],
            },
        )
        .unwrap();
        let SessionsFeedResponse::Full {
            token: initial_token,
            ..
        } = full
        else {
            panic!("the initial request should return a full response");
        };
        let updated = session_feed_response(
            &cache,
            Some(&initial_token),
            SessionsResponse {
                revision: 2,
                sessions: vec![
                    session_view("session-a", "Stable session", 11),
                    session_view("session-b", "Updated title", 11),
                ],
            },
        )
        .unwrap();
        let SessionsFeedResponse::Delta {
            token: updated_token,
            ..
        } = updated
        else {
            panic!("a known token should return a delta response");
        };
        let elapsed_only = session_feed_response(
            &cache,
            Some(&updated_token),
            SessionsResponse {
                revision: 3,
                sessions: vec![
                    session_view("session-a", "Stable session", 12),
                    session_view("session-b", "Updated title", 12),
                ],
            },
        )
        .unwrap();
        let SessionsFeedResponse::Delta {
            token: elapsed_only_token,
            ..
        } = elapsed_only
        else {
            panic!("a known token should return a delta response");
        };

        let cache = cache.lock().unwrap();
        let initial = cache.sessions_for_token(&initial_token).unwrap();
        let updated = cache.sessions_for_token(&updated_token).unwrap();
        let elapsed_only = cache.sessions_for_token(&elapsed_only_token).unwrap();
        let initial_stable = initial
            .iter()
            .find(|session| session.id() == "session-a")
            .unwrap();
        let updated_stable = updated
            .iter()
            .find(|session| session.id() == "session-a")
            .unwrap();
        let initial_changed = initial
            .iter()
            .find(|session| session.id() == "session-b")
            .unwrap();
        let updated_changed = updated
            .iter()
            .find(|session| session.id() == "session-b")
            .unwrap();
        let elapsed_only_changed = elapsed_only
            .iter()
            .find(|session| session.id() == "session-b")
            .unwrap();

        assert_eq!(
            (
                Arc::ptr_eq(initial_stable, updated_stable),
                Arc::ptr_eq(initial_changed, updated_changed),
                Arc::ptr_eq(updated_changed, elapsed_only_changed),
            ),
            (true, false, true),
        );
    }

    #[test]
    fn newly_added_sessions_are_included_in_delta_responses() {
        let cache = Mutex::new(SessionSnapshotCache::default());
        let full = session_feed_response(
            &cache,
            None,
            SessionsResponse {
                revision: 1,
                sessions: vec![session_view("session-a", "Stable session", 10)],
            },
        )
        .unwrap();
        let SessionsFeedResponse::Full { token, .. } = full else {
            panic!("the initial request should return a full response");
        };
        let new_session = session_view("session-b", "New session", 11);
        let delta = session_feed_response(
            &cache,
            Some(&token),
            SessionsResponse {
                revision: 2,
                sessions: vec![
                    session_view("session-a", "Stable session", 11),
                    new_session.clone(),
                ],
            },
        )
        .unwrap();
        let mut actual = serde_json::to_value(delta).unwrap();
        actual.as_object_mut().unwrap().remove("token");

        assert_eq!(
            actual,
            serde_json::json!({
                "mode": "delta",
                "revision": 2,
                "updatedSessions": [serde_json::to_value(new_session).unwrap()],
                "removedSessionIds": [],
                "sessionOrder": ["session-a", "session-b"],
            }),
        );
    }
}
