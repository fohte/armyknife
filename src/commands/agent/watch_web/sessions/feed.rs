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
    pub(super) fn sessions_for_token(&self, token: &str) -> Option<&[Arc<SessionView>]> {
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
    response: SessionsResponse,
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
