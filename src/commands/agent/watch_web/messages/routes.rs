use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use axum::Json;
use axum::Router;
use axum::extract::Query;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::commands::agent::store::{
    AgentFile, AgentProposal, AgentTodo, PermissionDeniedOperation, PermissionRequestData,
    SettledPermissionRequest, WatchWebPeerOutMessage, WatchWebQueuedPrompt,
    WatchWebUntilDoneResult,
};
use crate::commands::agent::types::{Engine, Session};

use super::cache::MessageCache;
use super::{BackgroundTask, SkillSuggestion, question_preview};

pub(super) type SessionLoader = Arc<dyn Fn(&str) -> Result<Option<Session>> + Send + Sync>;
pub(super) type SessionListLoader = Arc<dyn Fn() -> Result<Vec<Arc<Session>>> + Send + Sync>;
pub(super) type UserMarkerLoader = Arc<dyn Fn(&str) -> Result<Option<String>> + Send + Sync>;
pub(super) type MessagesRouteState = (SessionLoader, UserMarkerLoader, RouteLoaders);
pub(super) type QueuedPromptLoader =
    Arc<dyn Fn(&str) -> Result<Vec<WatchWebQueuedPrompt>> + Send + Sync>;
pub(super) type PeerOutMessageLoader =
    Arc<dyn Fn(&str) -> Result<Vec<WatchWebPeerOutMessage>> + Send + Sync>;
pub(super) type QueuedPromptUpdater = Arc<dyn Fn(&str, &[i64]) -> Result<()> + Send + Sync>;
pub(super) type UntilDoneResultLoader =
    Arc<dyn Fn(&str) -> Result<Vec<WatchWebUntilDoneResult>> + Send + Sync>;
pub(super) type CurrentPeerPidLoader = Arc<dyn Fn(&str) -> Option<u32> + Send + Sync>;
pub(super) type ProcessLivenessLoader = Arc<dyn Fn(u32) -> bool + Send + Sync>;
pub(super) type ProposalLoader = Arc<dyn Fn(&str) -> Result<Vec<AgentProposal>> + Send + Sync>;
pub(super) type TodoLoader = Arc<dyn Fn(&str) -> Result<Vec<AgentTodo>> + Send + Sync>;
type PendingDescendantCardsLoader =
    Arc<dyn Fn(&[String]) -> Result<HashMap<String, PendingSessionCards>> + Send + Sync>;
pub(super) type PermissionRequestDataLoader =
    Arc<dyn Fn(&str, &str) -> Result<Option<PermissionRequestData>> + Send + Sync>;
pub(super) type SettledPermissionRequestLoader =
    Arc<dyn Fn(&str) -> Result<Vec<SettledPermissionRequest>> + Send + Sync>;
pub(super) type PermissionDeniedLoader =
    Arc<dyn Fn(&str) -> Result<Vec<PermissionDeniedOperation>> + Send + Sync>;
pub(super) type AgentFileLoader = Arc<dyn Fn(&str) -> Result<Vec<AgentFile>> + Send + Sync>;
pub(super) type AgentFileStorageRootLoader = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;
pub(super) type BackgroundTaskLoader =
    Arc<dyn Fn(&str) -> Result<Vec<BackgroundTask>> + Send + Sync>;
type FileEventStreamFactory =
    Arc<dyn Fn(PathBuf) -> Result<super::file_events::FileEventStream> + Send + Sync>;
pub(super) type RepoIdentityLoader = Arc<dyn Fn(&Path) -> Option<(String, String)> + Send + Sync>;
pub(super) type VibeConfigLoader = Arc<dyn Fn() -> crate::shared::config::Config + Send + Sync>;
type SkillListingCache = Arc<Mutex<HashMap<String, CachedSkillListing>>>;

pub(in crate::commands::agent::watch_web) trait IntoSharedSession {
    fn into_shared_session(self) -> Arc<Session>;
}

impl IntoSharedSession for Session {
    fn into_shared_session(self) -> Arc<Session> {
        Arc::new(self)
    }
}

impl IntoSharedSession for Arc<Session> {
    fn into_shared_session(self) -> Arc<Session> {
        self
    }
}

struct CachedSkillListing {
    fingerprint: String,
    listing: Option<Vec<super::SkillSuggestion>>,
}

#[derive(Default)]
pub(in crate::commands::agent::watch_web) struct PendingSessionCards {
    pub(in crate::commands::agent::watch_web) proposals: Vec<AgentProposal>,
    pub(in crate::commands::agent::watch_web) todos: Vec<AgentTodo>,
}

#[derive(Deserialize)]
struct SkillSuggestionsQuery {
    engine: Engine,
    directory: Option<PathBuf>,
}

#[derive(Serialize)]
struct SkillSuggestionsResponse {
    skills: Vec<SkillSuggestion>,
}

#[derive(Clone)]
pub(in crate::commands::agent::watch_web) struct RouteLoaders {
    pub(super) queued_prompts: QueuedPromptLoader,
    pub(super) until_done_results: UntilDoneResultLoader,
    pub(super) current_peer_pid: CurrentPeerPidLoader,
    pub(super) process_is_alive: ProcessLivenessLoader,
    pub(super) peer_out_messages: PeerOutMessageLoader,
    pub(super) mark_queued_prompts_resolved: QueuedPromptUpdater,
    pub(super) proposals: ProposalLoader,
    pub(super) todos: TodoLoader,
    pending_descendant_cards: Option<PendingDescendantCardsLoader>,
    pub(super) permission_request_data: PermissionRequestDataLoader,
    pub(super) settled_permission_requests: SettledPermissionRequestLoader,
    pub(super) permission_denials: PermissionDeniedLoader,
    pub(super) agent_files: AgentFileLoader,
    pub(super) agent_file_storage_root: AgentFileStorageRootLoader,
    pub(super) background_tasks: BackgroundTaskLoader,
    pub(super) background_task_output_event_stream: FileEventStreamFactory,
    pub(super) transcript_event_stream: FileEventStreamFactory,
    pub(super) shutdown_signal: Option<watch::Receiver<bool>>,
    session_list: SessionListLoader,
    skill_listing_cache: SkillListingCache,
    pub(super) vibe_config: Option<VibeConfigLoader>,
    pub(super) repo_identity: Option<RepoIdentityLoader>,
    pub(super) message_cache: MessageCache,
    pub(super) full_history_message_cache: MessageCache,
    pub(super) question_preview_cache: question_preview::QuestionPreviewCache,
}

impl RouteLoaders {
    pub(in crate::commands::agent::watch_web) fn new(
        load_queued_prompts: impl Fn(&str) -> Result<Vec<WatchWebQueuedPrompt>> + Send + Sync + 'static,
        load_peer_out_messages: impl Fn(&str) -> Result<Vec<WatchWebPeerOutMessage>>
        + Send
        + Sync
        + 'static,
        mark_queued_prompts_resolved: impl Fn(&str, &[i64]) -> Result<()> + Send + Sync + 'static,
        load_proposals: impl Fn(&str) -> Result<Vec<AgentProposal>> + Send + Sync + 'static,
    ) -> Self {
        Self::new_with_background_task_output_event_stream(
            load_queued_prompts,
            load_peer_out_messages,
            mark_queued_prompts_resolved,
            load_proposals,
            |path| Ok(Box::pin(super::file_events::watch_file_events(path)?)),
        )
    }

    pub(in crate::commands::agent::watch_web) fn new_with_background_task_output_event_stream(
        load_queued_prompts: impl Fn(&str) -> Result<Vec<WatchWebQueuedPrompt>> + Send + Sync + 'static,
        load_peer_out_messages: impl Fn(&str) -> Result<Vec<WatchWebPeerOutMessage>>
        + Send
        + Sync
        + 'static,
        mark_queued_prompts_resolved: impl Fn(&str, &[i64]) -> Result<()> + Send + Sync + 'static,
        load_proposals: impl Fn(&str) -> Result<Vec<AgentProposal>> + Send + Sync + 'static,
        create_event_stream: impl Fn(PathBuf) -> Result<super::file_events::FileEventStream>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            queued_prompts: Arc::new(load_queued_prompts),
            until_done_results: Arc::new(|_| Ok(Vec::new())),
            current_peer_pid: Arc::new(|_| None),
            process_is_alive: Arc::new(|_| false),
            peer_out_messages: Arc::new(load_peer_out_messages),
            mark_queued_prompts_resolved: Arc::new(mark_queued_prompts_resolved),
            proposals: Arc::new(load_proposals),
            todos: Arc::new(|_| Ok(Vec::new())),
            pending_descendant_cards: None,
            permission_request_data: Arc::new(|_, _| Ok(None)),
            settled_permission_requests: Arc::new(|_| Ok(Vec::new())),
            permission_denials: Arc::new(|_| Ok(Vec::new())),
            agent_files: Arc::new(|_| Ok(Vec::new())),
            agent_file_storage_root: Arc::new(|| None),
            background_tasks: Arc::new(|_| Ok(Vec::new())),
            background_task_output_event_stream: Arc::new(create_event_stream),
            transcript_event_stream: Arc::new(|path| {
                Ok(Box::pin(super::file_events::watch_file_events(path)?))
            }),
            shutdown_signal: None,
            session_list: Arc::new(|| Ok(Vec::new())),
            skill_listing_cache: Arc::new(Mutex::new(HashMap::new())),
            vibe_config: None,
            repo_identity: None,
            message_cache: MessageCache::default(),
            full_history_message_cache: MessageCache::full_history(),
            question_preview_cache: question_preview::QuestionPreviewCache::default(),
        }
    }

    pub(in crate::commands::agent::watch_web) fn with_until_done_result_loader(
        mut self,
        load_results: impl Fn(&str) -> Result<Vec<WatchWebUntilDoneResult>> + Send + Sync + 'static,
    ) -> Self {
        self.until_done_results = Arc::new(load_results);
        self
    }

    pub(in crate::commands::agent::watch_web) fn with_shutdown_signal(
        mut self,
        shutdown_signal: watch::Receiver<bool>,
    ) -> Self {
        self.shutdown_signal = Some(shutdown_signal);
        self
    }

    pub(in crate::commands::agent::watch_web) fn with_todo_loader(
        mut self,
        load_todos: impl Fn(&str) -> Result<Vec<AgentTodo>> + Send + Sync + 'static,
    ) -> Self {
        self.todos = Arc::new(load_todos);
        self
    }

    pub(in crate::commands::agent::watch_web) fn with_pending_descendant_cards_loader(
        mut self,
        load_cards: impl Fn(&[String]) -> Result<HashMap<String, PendingSessionCards>>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.pending_descendant_cards = Some(Arc::new(load_cards));
        self
    }

    pub(in crate::commands::agent::watch_web) fn with_process_liveness_loaders(
        mut self,
        load_current_peer_pid: impl Fn(&str) -> Option<u32> + Send + Sync + 'static,
        is_process_alive: impl Fn(u32) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.current_peer_pid = Arc::new(load_current_peer_pid);
        self.process_is_alive = Arc::new(is_process_alive);
        self
    }

    pub(in crate::commands::agent::watch_web) fn with_permission_request_data_loader(
        mut self,
        load_permission_request_data: impl Fn(&str, &str) -> Result<Option<PermissionRequestData>>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.permission_request_data = Arc::new(load_permission_request_data);
        self
    }

    pub(in crate::commands::agent::watch_web) fn with_settled_permission_request_loader(
        mut self,
        load_requests: impl Fn(&str) -> Result<Vec<SettledPermissionRequest>> + Send + Sync + 'static,
    ) -> Self {
        self.settled_permission_requests = Arc::new(load_requests);
        self
    }

    pub(in crate::commands::agent::watch_web) fn with_permission_denied_loader(
        mut self,
        load_permission_denials: impl Fn(&str) -> Result<Vec<PermissionDeniedOperation>>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.permission_denials = Arc::new(load_permission_denials);
        self
    }

    pub(in crate::commands::agent::watch_web) fn with_agent_file_loader(
        mut self,
        load_agent_files: impl Fn(&str) -> Result<Vec<AgentFile>> + Send + Sync + 'static,
    ) -> Self {
        self.agent_files = Arc::new(load_agent_files);
        self
    }

    pub(in crate::commands::agent::watch_web) fn with_agent_file_storage_root_loader(
        mut self,
        load_storage_root: impl Fn() -> Option<PathBuf> + Send + Sync + 'static,
    ) -> Self {
        self.agent_file_storage_root = Arc::new(load_storage_root);
        self
    }

    pub(in crate::commands::agent::watch_web) fn with_background_task_loader(
        mut self,
        load_background_tasks: impl Fn(&str) -> Result<Vec<BackgroundTask>> + Send + Sync + 'static,
    ) -> Self {
        self.background_tasks = Arc::new(load_background_tasks);
        self
    }

    #[cfg(test)]
    pub(in crate::commands::agent::watch_web) fn with_transcript_event_stream(
        mut self,
        create_event_stream: impl Fn(PathBuf) -> Result<super::file_events::FileEventStream>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.transcript_event_stream = Arc::new(create_event_stream);
        self
    }

    pub(in crate::commands::agent::watch_web) fn with_session_list_loader<S: IntoSharedSession>(
        mut self,
        load_sessions: impl Fn() -> Result<Vec<S>> + Send + Sync + 'static,
    ) -> Self {
        self.session_list = Arc::new(move || {
            load_sessions().map(|sessions| {
                sessions
                    .into_iter()
                    .map(IntoSharedSession::into_shared_session)
                    .collect()
            })
        });
        self
    }

    pub(in crate::commands::agent::watch_web) fn with_vibe_context(
        mut self,
        config: impl Fn() -> crate::shared::config::Config + Send + Sync + 'static,
        repo_identity: impl Fn(&Path) -> Option<(String, String)> + Send + Sync + 'static,
    ) -> Self {
        self.vibe_config = Some(Arc::new(config));
        self.repo_identity = Some(Arc::new(repo_identity));
        self
    }

    pub(super) fn background_tasks(&self, session_id: &str) -> Result<Vec<BackgroundTask>> {
        (self.background_tasks)(session_id)
    }

    pub(super) fn sessions(&self) -> Result<Vec<Arc<Session>>> {
        (self.session_list)()
    }

    pub(super) fn load_pending_descendant_cards(
        &self,
        session_ids: &[String],
    ) -> Result<Option<HashMap<String, PendingSessionCards>>> {
        self.pending_descendant_cards
            .as_ref()
            .map(|loader| loader(session_ids))
            .transpose()
    }

    pub(super) fn cached_skill_listing(
        &self,
        session: &Session,
        transcript_fingerprint: &str,
        load_listing: impl FnOnce() -> Result<Option<Vec<super::SkillSuggestion>>>,
    ) -> Result<Option<Vec<super::SkillSuggestion>>> {
        let fingerprint = serde_json::to_string(&(
            session.engine,
            &session.cwd,
            &session.transcript_path,
            session.created_at,
            session.updated_at,
            transcript_fingerprint,
        ))?;
        let mut cache = self
            .skill_listing_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cached) = cache.get(&session.session_id)
            && cached.fingerprint == fingerprint
        {
            return Ok(cached.listing.clone());
        }
        drop(cache);

        let listing = load_listing()?;
        cache = self
            .skill_listing_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.insert(
            session.session_id.clone(),
            CachedSkillListing {
                fingerprint,
                listing: listing.clone(),
            },
        );
        Ok(listing)
    }
}

pub(in crate::commands::agent::watch_web) fn routes_with_proposals_and_peer_out_messages(
    load_session: impl Fn(&str) -> Result<Option<Session>> + Send + Sync + 'static,
    load_user_marker: impl Fn(&str) -> Result<Option<String>> + Send + Sync + 'static,
    loaders: RouteLoaders,
) -> Router {
    let load_session = Arc::new(load_session) as SessionLoader;
    Router::new()
        .route(
            "/sessions/{id}/background-tasks/{task_id}/output/events",
            get(super::background_task_outputs::get_background_task_output_events),
        )
        .route(
            "/sessions/{id}/messages",
            get(super::messages_api::get_messages),
        )
        .route(
            "/sessions/{id}/own-messages",
            get(super::own_message::get_own_messages),
        )
        .route(
            "/sessions/{id}/messages/events",
            get(super::transcript_events::get_transcript_events),
        )
        .route("/skill-suggestions", get(get_skill_suggestions))
        .with_state((
            load_session,
            Arc::new(load_user_marker) as UserMarkerLoader,
            loaders,
        ))
}

async fn get_skill_suggestions(
    State((_, _, loaders)): State<MessagesRouteState>,
    Query(query): Query<SkillSuggestionsQuery>,
) -> Response {
    let result = tokio::task::spawn_blocking(move || {
        super::skill_suggestions::find_from_recent_sessions(
            query.engine,
            query.directory.as_deref(),
            None,
            &loaders,
        )
    })
    .await;
    match result {
        Ok(Ok(skills)) => Json(SkillSuggestionsResponse { skills }).into_response(),
        Ok(Err(error)) => {
            tracing::warn!(%error, "failed to find skill suggestions");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
        Err(error) => {
            tracing::warn!(%error, "skill suggestions task failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
