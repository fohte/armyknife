//! The session kind of `POST /api/references`: sessions a conversation mentions, whether or
//! not the session list carries them.

use super::*;

#[derive(Clone)]
pub(in crate::commands::agent::watch_web) struct ReferencedSessions(LiveSessionSource);

impl ReferencedSessions {
    pub(in crate::commands::agent::watch_web) fn new(
        store: store::WatchWebReadStore,
        enrichment: SessionEnrichmentCache,
        message_loaders: super::super::messages::RouteLoaders,
    ) -> Self {
        Self(LiveSessionSource {
            store,
            enrichment,
            message_loaders,
        })
    }

    pub(in crate::commands::agent::watch_web) async fn lookup(
        &self,
        session_ids: &[String],
    ) -> Result<Vec<SessionView>, StatusCode> {
        lookup(&self.0, session_ids).await
    }
}

/// Returns a list-shaped view for each requested ID that has a session record.
pub(super) async fn lookup<S: SessionSource>(
    source: &S,
    session_ids: &[String],
) -> Result<Vec<SessionView>, StatusCode> {
    if session_ids.is_empty() {
        return Ok(Vec::new());
    }
    let snapshot = source.load_snapshot().await.map_err(|error| {
        tracing::warn!(%error, "failed to load referenced agent sessions");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let requested_ids = session_ids
        .iter()
        .map(|session_id| session_id.to_ascii_lowercase())
        .collect::<HashSet<_>>();
    let sessions = snapshot
        .all_sessions
        .iter()
        .filter(|session| requested_ids.contains(&session.session_id.to_ascii_lowercase()))
        .cloned()
        .collect::<Vec<_>>();
    if sessions.is_empty() {
        return Ok(Vec::new());
    }
    let repo_by_id = source
        .resolve_referenced_repos(&snapshot, &sessions)
        .await?;
    let until_done_state = until_done::load_state_or_default(source, &sessions).await;
    let interrupted_sessions = check_interrupts(&sessions);
    let (task_metadata, pull_requests) = source.fetch_referenced_enrichment(&sessions).await;
    let question_previews = source
        .question_previews(&sessions)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "failed to load session question previews");
            HashMap::new()
        });
    let interrupted_session_ids = interrupted_sessions
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    session_views(
        source,
        &snapshot,
        &sessions,
        &repo_by_id,
        SessionViewDetails {
            until_done_state,
            interrupted_session_ids,
            task_metadata,
            pull_requests,
            question_previews,
        },
    )
    .await
}
